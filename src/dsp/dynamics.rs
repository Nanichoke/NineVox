//! Gate mềm, compressor và limiter có nhìn trước.

use super::one_pole;
use super::settings;
use crate::audio::stats::{SAMPLE_RATE, db_to_linear};

fn to_db(v: f32) -> f32 {
    20.0 * v.max(1e-7).log10()
}

/// Expander hướng xuống có hysteresis và hold. Khi đóng, tiếng dưới ngưỡng bao nhiêu dB thì giảm
/// thêm `SLOPE` lần bấy nhiêu, tối đa `range_db`, nên không có chỗ cắt đột ngột.
#[derive(Default)]
pub struct Gate {
    envelope: f32,
    hold: u32,
    open: bool,
    speech: bool,
    gain_db: f32,
}

impl Gate {
    const SLOPE: f32 = 2.0;
    const HYSTERESIS_DB: f32 = 4.0;
    const VAD_OPEN: f32 = 0.6;
    const VAD_CLOSE: f32 = 0.3;

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// `vad` là của khung sắp tới (RNNoise trả sớm 10 ms), nên gate mở trước khi giọng tới nơi.
    /// Trả về mức giảm lớn nhất trong block, dB dương.
    pub fn process(&mut self, block: &mut [f32], s: &settings::Gate, vad: f32) -> f32 {
        let limit = if self.speech {
            Self::VAD_CLOSE
        } else {
            Self::VAD_OPEN
        };
        self.speech = s.use_vad && vad > limit;
        let decay = one_pole(20.0);
        let (attack, release) = (one_pole(s.attack_ms), one_pole(s.release_ms));
        let hold = (s.hold_ms * 0.001 * SAMPLE_RATE as f32) as u32;
        let mut deepest = 0.0f32;
        for x in block {
            // Sàn -180 dB để envelope không trôi vào vùng denormal khi im lặng tuyệt đối.
            let level = x.abs().max(1e-9);
            self.envelope = level.max(self.envelope + (level - self.envelope) * decay);
            let db = to_db(self.envelope);
            let keep_above = if self.open {
                s.threshold_db - Self::HYSTERESIS_DB
            } else {
                s.threshold_db
            };
            if self.speech || db > keep_above {
                self.open = true;
                self.hold = hold;
            } else if self.hold > 0 {
                self.hold -= 1;
            } else {
                self.open = false;
            }
            let target = if self.open || !s.enabled {
                0.0
            } else {
                -((s.threshold_db - db) * Self::SLOPE).clamp(0.0, s.range_db)
            };
            let coeff = if target > self.gain_db {
                attack
            } else {
                release
            };
            self.gain_db += (target - self.gain_db) * coeff;
            if self.gain_db.abs() < 1e-4 && target == 0.0 {
                self.gain_db = 0.0;
            }
            deepest = deepest.min(self.gain_db);
            *x *= db_to_linear(self.gain_db);
        }
        -deepest
    }
}

/// Compressor feed-forward, knee mềm, attack/release tính trên mức giảm theo dB.
#[derive(Default)]
pub struct Compressor {
    /// Mức giảm đã giữ theo release, và sau khi qua attack; dB dương.
    held: f32,
    reduction: f32,
    makeup: f32,
}

impl Compressor {
    /// Mức giảm tĩnh cho tín hiệu có đỉnh `level_db`.
    pub fn curve(level_db: f32, s: &settings::Compressor) -> f32 {
        let slope = 1.0 - 1.0 / s.ratio;
        let over = level_db - s.threshold_db;
        let half = s.knee_db / 2.0;
        if over <= -half {
            0.0
        } else if over < half {
            slope * (over + half).powi(2) / (2.0 * s.knee_db)
        } else {
            slope * over
        }
    }

    pub fn process(&mut self, block: &mut [f32], s: &settings::Compressor) -> f32 {
        let (attack, release) = (one_pole(s.attack_ms), one_pole(s.release_ms));
        let smooth = one_pole(20.0);
        let makeup = if s.enabled { s.makeup_db } else { 0.0 };
        let mut deepest = 0.0f32;
        for x in block {
            let wanted = if s.enabled {
                Self::curve(to_db(x.abs()), s)
            } else {
                0.0
            };
            self.held = wanted.max(self.held + (wanted - self.held) * release);
            self.reduction += (self.held - self.reduction) * attack;
            self.makeup += (makeup - self.makeup) * smooth;
            if self.held < 1e-5 {
                self.held = 0.0;
                if self.reduction < 1e-4 {
                    self.reduction = 0.0;
                }
            }
            if self.makeup.abs() < 1e-4 && makeup == 0.0 {
                self.makeup = 0.0;
            }
            deepest = deepest.max(self.reduction);
            *x *= db_to_linear(self.makeup - self.reduction);
        }
        deepest
    }
}

/// Limiter nhìn trước 1 ms. Gain cần thiết được giữ mức thấp nhất trong cửa sổ rồi lấy trung bình
/// trượt cùng độ dài, nên gain đã xuống đủ đúng lúc đỉnh ra tới nơi: không bao giờ vượt trần.
pub struct Limiter {
    delay: [f32; Self::WINDOW],
    /// Hàng đợi đơn điệu (vị trí, gain) để lấy min của cửa sổ.
    queue: [(u32, f32); Self::WINDOW],
    queue_head: usize,
    queue_len: usize,
    /// f64: với f32, bước nhả nhỏ hơn sai số làm tròn nên gain sẽ kẹt ngay dưới 1.
    held: f64,
    history: [f64; Self::WINDOW],
    sum: f64,
    at: usize,
    count: u32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            delay: [0.0; Self::WINDOW],
            queue: [(0, 1.0); Self::WINDOW],
            queue_head: 0,
            queue_len: 0,
            held: 1.0,
            history: [1.0; Self::WINDOW],
            sum: Self::WINDOW as f64,
            at: 0,
            count: 0,
        }
    }
}

impl Limiter {
    /// Độ trễ, mẫu.
    pub const LOOKAHEAD: usize = 48;
    const WINDOW: usize = Self::LOOKAHEAD + 1;

    /// Trả về mức giảm lớn nhất trong block, dB dương.
    pub fn process(&mut self, block: &mut [f32], s: &settings::Limiter) -> f32 {
        let ceiling = db_to_linear(s.ceiling_db);
        let release = f64::from(one_pole(s.release_ms));
        let mut lowest = 1.0f32;
        for x in block {
            let needed = if x.abs() > ceiling {
                ceiling / x.abs()
            } else {
                1.0
            };
            let minimum = f64::from(self.window_min(needed));
            self.held = minimum.min(self.held + (minimum - self.held) * release);
            if minimum == 1.0 && self.held > 0.999_999 {
                self.held = 1.0;
            }
            self.sum += self.held - self.history[self.at];
            self.history[self.at] = self.held;
            self.delay[self.at] = *x;
            self.at = (self.at + 1) % Self::WINDOW;
            // Ô kế tiếp là mẫu cũ nhất, tức mẫu vào trước đây đúng LOOKAHEAD.
            let gain = (self.sum / Self::WINDOW as f64) as f32;
            lowest = lowest.min(gain);
            *x = self.delay[self.at] * gain;
        }
        -to_db(lowest)
    }

    fn window_min(&mut self, value: f32) -> f32 {
        let slot = |i: usize| i % Self::WINDOW;
        while self.queue_len > 0
            && self.queue[slot(self.queue_head + self.queue_len - 1)].1 >= value
        {
            self.queue_len -= 1;
        }
        if self.queue_len > 0
            && self.count.wrapping_sub(self.queue[self.queue_head].0) >= Self::WINDOW as u32
        {
            self.queue_head = slot(self.queue_head + 1);
            self.queue_len -= 1;
        }
        self.queue[slot(self.queue_head + self.queue_len)] = (self.count, value);
        self.queue_len += 1;
        self.count = self.count.wrapping_add(1);
        self.queue[self.queue_head].1
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{max_step, noise, peak, rms_db, sine, voice};
    use super::*;

    const MS: usize = 48;

    fn gate(use_vad: bool) -> settings::Gate {
        settings::Gate {
            threshold_db: -40.0,
            range_db: 20.0,
            attack_ms: 3.0,
            hold_ms: 100.0,
            release_ms: 100.0,
            use_vad,
            ..Default::default()
        }
    }

    /// Gain (dB) của gate theo từng mẫu, đo bằng tín hiệu một chiều rất nhỏ/lớn.
    fn gate_gain(levels: &[(f32, usize)], s: &settings::Gate) -> Vec<f32> {
        let mut g = Gate::default();
        let mut out = Vec::new();
        for (level, n) in levels {
            let mut x = vec![*level; *n];
            g.process(&mut x, s, 0.0);
            out.extend(x.iter().map(|v| to_db(v / level)));
        }
        out
    }

    #[test]
    fn gate_follows_attack_hold_release() {
        let (quiet, loud) = (0.0005, 0.1); // -66 và -20 dBFS
        let g = gate_gain(
            &[(quiet, 2000 * MS), (loud, 200 * MS), (quiet, 1500 * MS)],
            &gate(false),
        );
        let (on, off) = (2000 * MS, 2200 * MS);
        assert!(
            (g[on - 1] + 20.0).abs() < 0.5,
            "đóng tới range: {}",
            g[on - 1]
        );
        assert!(
            g[on + 3 * MS] > -20.0 * 0.4,
            "sau 1 attack: {}",
            g[on + 3 * MS]
        );
        assert!(g[on + 15 * MS] > -0.5, "sau 5 attack: {}", g[on + 15 * MS]);
        // Hold: vẫn mở hoàn toàn suốt 100 ms sau khi hết tiếng.
        assert!(g[off + 95 * MS] > -0.1, "trong hold: {}", g[off + 95 * MS]);
        // Rồi đóng từ từ theo release.
        let r = g[off + 300 * MS];
        assert!((-19.0..-5.0).contains(&r), "giữa release: {r}");
        assert!(g[off + 1200 * MS] < -19.0);
        // Không có bước gain nào quá 1 dB mỗi mẫu.
        assert!(max_step(&g) < 1.0, "bước {} dB", max_step(&g));
    }

    #[test]
    fn gate_reduction_grows_softly_below_threshold() {
        let s = gate(false);
        let settled = |db: f32| {
            *gate_gain(&[(db_to_linear(db), 3000 * MS)], &s)
                .last()
                .unwrap()
        };
        assert!(settled(-39.0) > -0.1);
        assert!((settled(-43.0) + 6.0).abs() < 0.3, "{}", settled(-43.0));
        assert!((settled(-70.0) + 20.0).abs() < 0.3);
    }

    #[test]
    fn gate_does_not_flutter_near_threshold() {
        let s = gate(false);
        let mut g = Gate::default();
        let mut x: Vec<f32> = (0..3000 * MS)
            .map(|i| {
                // Mức dao động ±3 dB quanh ngưỡng, 5 lần mỗi giây.
                let t = i as f32 / 48_000.0;
                db_to_linear(-40.0 + 3.0 * (t * 5.0 * std::f32::consts::TAU).sin())
            })
            .collect();
        let mut changes = 0;
        let mut last = false;
        for frame in x.chunks_mut(48) {
            g.process(frame, &s, 0.0);
            changes += u32::from(g.is_open() != last);
            last = g.is_open();
        }
        assert_eq!(changes, 1, "chỉ mở một lần rồi giữ");
    }

    #[test]
    fn quiet_speech_flagged_by_vad_is_never_cut() {
        let s = gate(true);
        let quiet = voice(0.005, 480 * 100); // đỉnh -46 dBFS, dưới ngưỡng
        let mut g = Gate::default();
        // 300 ms im lặng để gate đóng, rồi VAD báo trước một khung.
        g.process(&mut vec![0.0; 300 * MS], &s, 0.0);
        g.process(&mut [0.0; 480], &s, 0.9);
        let mut x = quiet.clone();
        for frame in x.chunks_mut(480) {
            // Xác suất rơi xuống 0.4 giữa từ: hysteresis phải giữ gate mở.
            g.process(frame, &s, 0.4);
        }
        let start = rms_db(&quiet[..2400]) - rms_db(&x[..2400]);
        assert!(start < 1.0, "đầu âm bị giảm {start:.1} dB");
        assert!(rms_db(&quiet) - rms_db(&x) < 0.2);
    }

    #[test]
    fn disabled_dynamics_are_transparent() {
        let input = voice(0.9, 9600);
        let mut x = input.clone();
        let off = settings::Gate {
            enabled: false,
            ..gate(false)
        };
        Gate::default().process(&mut x, &off, 0.0);
        let off = settings::Compressor {
            enabled: false,
            makeup_db: 12.0,
            ..Default::default()
        };
        Compressor::default().process(&mut x, &off);
        assert_eq!(x, input);
    }

    fn comp() -> settings::Compressor {
        settings::Compressor {
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            makeup_db: 0.0,
            ..Default::default()
        }
    }

    #[test]
    fn compressor_matches_threshold_ratio_and_knee() {
        let s = comp();
        for (level, expected) in [(-30.0, 0.0), (-20.0, 0.0), (-12.0, 6.0), (-4.0, 12.0)] {
            let mut x = sine(1000.0, db_to_linear(level), 48_000);
            let before = rms_db(&x[24_000..]);
            Compressor::default().process(&mut x, &s);
            let reduction = before - rms_db(&x[24_000..]);
            assert!((reduction - expected).abs() < 0.4, "{level}: {reduction}");
        }
        let soft = settings::Compressor { knee_db: 12.0, ..s };
        assert_eq!(Compressor::curve(-27.0, &soft), 0.0);
        assert!((Compressor::curve(-20.0, &soft) - 0.75 * 36.0 / 24.0).abs() < 1e-4);
        assert!((Compressor::curve(-10.0, &soft) - 7.5).abs() < 1e-4);
    }

    #[test]
    fn compressor_attack_release_and_makeup() {
        let s = comp();
        let mut c = Compressor::default();
        let mut run = |level: f32, ms: usize| {
            let mut x = vec![db_to_linear(level); ms * MS];
            c.process(&mut x, &s);
            to_db(*x.last().unwrap()) - level
        };
        // Vượt 16 dB, ratio 4 -> giảm 12 dB; sau một attack đạt 63%.
        let one = run(-4.0, 10);
        assert!((one + 7.6).abs() < 0.3, "sau attack: {one}");
        assert!((run(-4.0, 100) + 12.0).abs() < 0.1);
        let release = run(-40.0, 100);
        assert!((-6.0..-4.0).contains(&release), "sau release: {release}");
        assert!(run(-40.0, 1500) > -0.05);

        let makeup = settings::Compressor {
            makeup_db: 6.0,
            ..s
        };
        let mut x = vec![0.01; 500 * MS];
        Compressor::default().process(&mut x, &makeup);
        assert!((to_db(x[x.len() - 1]) + 34.0).abs() < 0.05);
    }

    #[test]
    fn limiter_never_exceeds_ceiling() {
        let s = settings::Limiter::default();
        let ceiling = db_to_linear(s.ceiling_db);
        let mut impulses = vec![0.0; 9600];
        impulses[100] = 4.0;
        impulses[130] = -8.0;
        impulses[131] = 6.0;
        impulses[5000] = 1.5;
        let mut step = vec![0.05; 4800];
        step.extend([10.0; 4800]);
        for (name, input) in [
            ("xung", impulses),
            ("bậc", step),
            ("nhiễu x4", noise(4.0, 48_000)),
            ("sine x4", sine(60.0, 4.0, 48_000)),
            ("giọng x4", voice(4.0, 48_000)),
        ] {
            let mut x = input;
            // Block lẻ như render thật.
            let mut l = Limiter::default();
            for part in x.chunks_mut(137) {
                l.process(part, &s);
            }
            assert!(peak(&x) <= ceiling * 1.0001, "{name}: {}", peak(&x));
            assert!(peak(&x) > ceiling * 0.9, "{name} bị ép quá: {}", peak(&x));
        }
    }

    #[test]
    fn limiter_is_a_pure_delay_below_ceiling_and_recovers() {
        let s = settings::Limiter::default();
        let input = noise(0.8, 9600);
        let mut x = input.clone();
        let reduction = Limiter::default().process(&mut x, &s);
        assert_eq!(reduction, 0.0);
        assert_eq!(x[Limiter::LOOKAHEAD..], input[..9600 - Limiter::LOOKAHEAD]);

        let mut l = Limiter::default();
        l.process(&mut vec![4.0; 4800], &s);
        let mut after = vec![0.5; 48_000];
        l.process(&mut after, &s);
        assert!((after[47_999] - 0.5).abs() < 1e-5, "phải trả lại đúng mức");
    }

    #[test]
    fn limiter_does_not_distort_loud_speech_range() {
        // Sine 150 Hz vượt trần 6 dB: phần không phải 150 Hz là méo.
        let mut x = sine(150.0, 2.0 * db_to_linear(-1.0), 96_000);
        Limiter::default().process(&mut x, &settings::Limiter::default());
        let x = &x[48_000..];
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, v) in x.iter().enumerate() {
            let w = std::f64::consts::TAU * 150.0 * i as f64 / 48_000.0;
            re += f64::from(*v) * w.cos();
            im += f64::from(*v) * w.sin();
        }
        let n = x.len() as f64;
        let fundamental = 2.0 * (re * re + im * im) / (n * n);
        let total = x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / n;
        let thd = ((total - fundamental).max(0.0) / total).sqrt();
        assert!(thd < 0.03, "méo {:.1}%", thd * 100.0);
    }
}
