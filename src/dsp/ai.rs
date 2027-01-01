//! Khâu giọng AI trong chuỗi DSP: gửi khung sang sidecar, nhận khung đã đổi giọng, và tự lùi về tiếng thường khi
//! sidecar chậm, treo hoặc chết. Mọi thứ ở đây chạy trong audio thread và không bao giờ chờ sidecar.
//!
//! Tiếng AI về trễ hơn tiếng vào một quãng cố định: [`LEAD`] khung chờ sidecar cộng độ trễ riêng của engine. Vì thế tiếng
//! gốc (A) và tiếng thường (đã khử noise, chưa đổi giọng) cũng được làm trễ đúng bấy nhiêu. Nhờ đó A/B khớp nhau, và
//! chuyển qua lại giữa giọng AI với tiếng thường không lặp hay nuốt chữ nào:
//!
//! 1. Engine sẵn sàng: độ trễ trượt êm từ 0 tới đủ, trong lúc người nghe vẫn nghe tiếng thường.
//! 2. Khung về đều được một lúc: crossfade 20 ms sang giọng AI.
//! 3. Tắt, hoặc engine hỏng: crossfade về tiếng thường. Tắt hẳn thì độ trễ trượt về 0 và mọi buffer bị xóa.
//! 4. Đổi model: crossfade về tiếng thường bằng tiếng của model cũ, giữ độ trễ, rồi crossfade sang model mới.
//!
//! Hụt vài khung thì tắt dần rồi nối lại; hụt quá [`HOLD`] khung liền, hoặc hụt lắt nhắt quá nhiều, thì về tiếng thường.

use std::sync::atomic::Ordering::Relaxed;

use super::psola::Reader;
use super::voice::Line;
use super::{FRAME, Frame};
use crate::ai::ipc::{AppEnd, LEAD};
use crate::ai::link::{AiLink, Phase};

/// Độ trễ riêng lớn nhất của engine mà NineVox nhận: 150 ms. Beatrice công bố khoảng 38 ms.
pub const MAX_LATENCY: usize = 7200;
/// Quãng chờ sidecar, mẫu.
pub const WAIT: usize = LEAD as usize * FRAME;
const LINE: usize = WAIT + MAX_LATENCY + FRAME + 2 * Reader::AHEAD;
/// Số mẫu trượt cho mỗi mẫu trễ: cao độ lệch tối đa khoảng 1,3 bán cung trong lúc trượt, như Voice changer DSP.
const SLIDE_PER_SAMPLE: usize = 20;
/// Crossfade giữa giọng AI và tiếng thường: 20 ms.
const FADE: f32 = 1.0 / (2 * FRAME) as f32;
/// Mép của một chỗ hụt: 5 ms.
const EDGE: f32 = 2.0 / FRAME as f32;
/// Số khung hụt liền nhau mà vẫn chờ giọng AI quay lại.
pub const HOLD: u32 = 4;
/// Khung về đều trước khi phát, cộng thêm phần engine cần để đẩy hết tiếng cũ trong bụng nó ra.
const WARM: u32 = 8;
/// Mỗi khung hụt cộng 1 điểm, mỗi khung tốt trừ `FORGIVE`. Quá `TROUBLE` điểm thì bỏ giọng AI tới khi về dưới 1.
const TROUBLE: f32 = 8.0;
const FORGIVE: f32 = 0.02;

pub struct AiStage {
    reader: Reader,
    wet: Line<LINE>,
    dry: Line<LINE>,
    now: State,
}

/// Phần trạng thái được xóa sạch mỗi khi khâu này nghỉ hẳn.
#[derive(Clone, Copy, Default)]
struct State {
    /// Độ trễ riêng của engine đang nối, mẫu. Chỉ đổi khi `slide` bằng 0.
    latency: usize,
    /// Vị trí trên quãng trượt độ trễ: 0 là không trễ, `span()` là đủ.
    slide: usize,
    /// Số thứ tự của khung kế tiếp, khi đang có lượt gửi.
    run: Option<u64>,
    /// Số khung đã gửi trong lượt này.
    sent: u64,
    /// Khung về đúng hẹn liên tiếp, và khung hụt liên tiếp.
    good: u32,
    missing: u32,
    penalty: f32,
    /// Người nghe đang được chuyển sang, hoặc đang nghe, giọng AI.
    playing: bool,
    /// 0 là tiếng thường, 1 là giọng AI.
    mix: f32,
    /// Mức của khung AI sau một chỗ hụt, và mẫu AI cuối cùng đã nhận.
    level: f32,
    last: f32,
}

impl State {
    fn total(&self) -> usize {
        WAIT + self.latency
    }

    fn span(&self) -> usize {
        self.total() * SLIDE_PER_SAMPLE
    }

    /// Độ trễ ở vị trí hiện tại của quãng trượt: đi êm, dừng êm.
    fn delay(&self) -> f64 {
        let t = self.slide as f64 / self.span() as f64;
        self.total() as f64 * (0.5 - 0.5 * (std::f64::consts::PI * t).cos())
    }

    fn is_prepared(&self) -> bool {
        let warm = WARM + self.latency.div_ceil(FRAME) as u32;
        self.playing || (self.slide == self.span() && self.good > warm && self.penalty < 1.0)
    }

    fn end_run(&mut self) {
        (self.run, self.sent) = (None, 0);
        (self.good, self.missing, self.penalty) = (0, 0, 0.0);
    }

    /// Gửi khung mới nhất, nhận khung đã tới hẹn. Trả về `false` nếu khung đó chưa xong hoặc hỏng.
    fn exchange(
        &mut self,
        channel: &AppEnd,
        link: &AiLink,
        frame: &Frame,
        voice: &mut Frame,
    ) -> bool {
        let seq = self.run.unwrap_or_else(|| channel.begin_run());
        channel.send(seq, frame);
        self.run = Some(seq + 1);
        self.sent += 1;
        link.sent.fetch_add(1, Relaxed);
        if self.sent <= LEAD {
            return false;
        }
        let arrived = channel.receive(seq - LEAD, voice) && voice.iter().all(|v| v.is_finite());
        if arrived {
            for v in voice.iter_mut() {
                *v = v.clamp(-4.0, 4.0);
            }
            self.good = self.good.saturating_add(1);
            self.missing = 0;
            self.penalty = (self.penalty - FORGIVE).max(0.0);
        } else {
            link.late.fetch_add(1, Relaxed);
            if self.playing {
                link.gaps.fetch_add(1, Relaxed);
            } else {
                self.good = 0;
            }
            self.missing += 1;
            // Chặn trên để hồi phục trong vài giây kể cả sau một lần kẹt lâu.
            self.penalty = (self.penalty + 1.0).min(TROUBLE + 1.0);
        }
        arrived
    }

    fn decide(&mut self, wanted: bool, arrived: bool, may_play: bool) {
        if !self.playing {
            self.playing = wanted && arrived && may_play && self.is_prepared();
        } else if !wanted || !may_play || self.missing > HOLD || self.penalty > TROUBLE {
            self.playing = false;
            self.good = 0;
        }
    }

    /// Hụt khung thì tắt dần từ mẫu cuối cùng, có lại thì mở dần, nên không có bước nhảy nào.
    fn patch(&mut self, arrived: bool, voice: &mut Frame) {
        for v in voice.iter_mut() {
            if arrived {
                self.level = (self.level + EDGE).min(1.0);
                *v *= self.level;
            } else {
                self.level = (self.level - EDGE).max(0.0);
                *v = self.last * self.level;
            }
        }
        if arrived {
            self.last = voice[FRAME - 1];
        }
    }
}

impl Default for AiStage {
    fn default() -> Self {
        Self::new()
    }
}

impl AiStage {
    /// Cấp phát mọi thứ. Gọi trước khi mở stream.
    pub fn new() -> Self {
        Self {
            reader: Reader::default(),
            wet: Line::new(),
            dry: Line::new(),
            now: State::default(),
        }
    }

    /// Độ trễ đang cộng thêm vào cả hai đường, mẫu. 0 khi đã tắt.
    pub fn delay(&self) -> f32 {
        self.now.delay() as f32
    }

    /// Không còn chút giọng AI nào trong tiếng ra.
    pub fn is_silent(&self) -> bool {
        self.now.mix == 0.0
    }

    /// Đang phát giọng AI, hoặc đã sẵn sàng phát và chỉ còn chờ Voice changer DSP nhường chỗ.
    pub fn is_prepared(&self) -> bool {
        self.now.is_prepared()
    }

    /// Đổi giọng `wet` tại chỗ và làm trễ `dry` đúng bằng `wet`. Trả về `false` khi không làm gì.
    ///
    /// `on`: người dùng đang bật giọng AI. `may_play`: Voice changer DSP đã trả hết độ trễ của nó.
    pub fn process(
        &mut self,
        link: &AiLink,
        on: bool,
        may_play: bool,
        wet: &mut Frame,
        dry: &mut Frame,
    ) -> bool {
        let phase = link.phase();
        if self.now.slide == 0 {
            match phase {
                Phase::Ready(latency) if on && latency as usize <= MAX_LATENCY => {
                    self.now.latency = latency as usize;
                }
                _ => return false,
            }
        }
        // Engine khác với engine lúc bắt đầu trượt thì trượt về 0 rồi mới nhận nó.
        let connected = phase == Phase::Ready(self.now.latency as u32);
        let swapping = phase == Phase::Swapping(self.now.latency as u32);
        let keep = on && (connected || swapping || phase == Phase::Returning);
        self.wet.push(wet);
        self.dry.push(dry);

        // Vừa tắt hoặc vừa đổi model thì vẫn gửi tới khi crossfade xong.
        let wanted = (connected && on) || ((connected || swapping) && self.now.mix > 0.0);
        let channel = link.channel().filter(|_| wanted);
        let mut voice = [0.0; FRAME];
        let arrived = match channel {
            Some(channel) => self.now.exchange(channel, link, wet, &mut voice),
            None => {
                self.now.end_run();
                false
            }
        };
        let was_playing = self.now.playing;
        let play = keep && !swapping && channel.is_some();
        self.now.decide(play, arrived, may_play);
        // Người dùng tự tắt hay tự đổi model thì không phải là lỗi.
        if was_playing && !self.now.playing && on && !swapping {
            link.fallbacks.fetch_add(1, Relaxed);
        }
        self.now.patch(arrived, &mut voice);
        self.blend(keep, &voice, wet, dry);
        link.heard.store(self.now.playing, Relaxed);
        if self.now.slide == 0 {
            // Lần bật sau không được nghe lại tiếng của lần này.
            self.wet.clear();
            self.dry.clear();
            self.now = State::default();
        }
        true
    }

    fn blend(&mut self, keep: bool, voice: &Frame, wet: &mut Frame, dry: &mut Frame) {
        let now = &mut self.now;
        let step = if now.playing { FADE } else { -FADE };
        let (total, span) = (now.total(), now.span());
        let settled = keep && now.slide == span;
        let plain = self.wet.delayed(total);
        for n in 0..FRAME {
            let plain = if settled {
                plain[n]
            } else {
                if keep {
                    now.slide = (now.slide + 1).min(span);
                } else if now.mix == 0.0 {
                    now.slide = now.slide.saturating_sub(1);
                }
                let delay = now.delay();
                dry[n] = self.dry.read(&self.reader, n, delay);
                self.wet.read(&self.reader, n, delay)
            };
            now.mix = (now.mix + step).clamp(0.0, 1.0);
            wet[n] = plain + (voice[n] - plain) * now.mix;
        }
        if settled {
            dry.copy_from_slice(self.dry.delayed(total));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::signals::{max_step, noise, peak, sine, voice};
    use super::*;
    use crate::ai::ipc::EngineEnd;

    /// Sidecar giả chạy ngay trong test, xong việc trước khung kế tiếp trừ khi được bảo là nghỉ.
    struct Fake {
        link: AiLink,
        end: EngineEnd,
        /// Tiếng còn trong bụng engine, dài đúng bằng độ trễ của nó.
        line: std::collections::VecDeque<f32>,
        gain: f32,
    }

    impl Fake {
        fn new(latency: usize, gain: f32) -> Self {
            let link = AiLink::default();
            let end = EngineEnd::open(link.open().unwrap().name()).unwrap();
            link.set_phase(Phase::Ready(latency as u32));
            Self {
                link,
                end,
                line: vec![0.0; latency].into(),
                gain,
            }
        }

        /// `give` là `false`: làm xong mà quá hẹn, nên NineVox không bao giờ thấy.
        fn work(&mut self, give: bool) {
            let mut x = [0.0; FRAME];
            while let Some(work) = self.end.take(Duration::ZERO, &mut x) {
                self.line.extend(x);
                for v in &mut x {
                    *v = self.line.pop_front().unwrap() * self.gain;
                }
                if give {
                    self.end.give(work, &x, Duration::ZERO);
                }
            }
        }
    }

    struct Out {
        wet: Vec<f32>,
        dry: Vec<f32>,
        delays: Vec<f32>,
        heard: Vec<bool>,
    }

    /// `on(i)`: công tắc AI ở khung `i`. `works(i, fake)`: `false` là khung đó về quá hẹn.
    fn run(
        x: &[f32],
        fake: &mut Fake,
        on: impl Fn(usize) -> bool,
        mut works: impl FnMut(usize, &mut Fake) -> bool,
    ) -> Out {
        let mut stage = AiStage::new();
        let mut out = Out {
            wet: Vec::new(),
            dry: Vec::new(),
            delays: Vec::new(),
            heard: Vec::new(),
        };
        for (i, frame) in x.as_chunks::<FRAME>().0.iter().enumerate() {
            let (mut w, mut d) = (*frame, *frame);
            let does = works(i, fake);
            stage.process(&fake.link, on(i), true, &mut w, &mut d);
            fake.work(does);
            out.wet.extend(w);
            out.dry.extend(d);
            out.delays.push(stage.delay());
            out.heard.push(!stage.is_silent());
        }
        out
    }

    const LATENCY: usize = 1800;
    /// Đủ để trượt hết độ trễ và làm nóng.
    const SETTLED: usize = (WAIT + LATENCY) * SLIDE_PER_SAMPLE / FRAME + 20;

    #[test]
    fn off_changes_no_bit_and_adds_no_delay() {
        let mut x = noise(0.8, 48_000);
        (x[5], x[6], x[7]) = (f32::NAN, 1e-42, -0.0);
        let mut fake = Fake::new(LATENCY, -1.0);
        let bits = |x: &[f32]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        // Tắt dù engine sẵn sàng; rồi bật nhưng không có engine.
        let off = run(&x, &mut fake, |_| false, |_, _| true);
        fake.link.set_phase(Phase::Off);
        let alone = run(&x, &mut fake, |_| true, |_, _| true);
        for out in [off, alone] {
            assert_eq!(bits(&out.wet), bits(&x));
            assert_eq!(bits(&out.dry), bits(&x));
            assert!(out.delays.iter().all(|d| *d == 0.0));
        }
        assert_eq!(fake.link.counters(), [0; 4], "tắt thì không gửi gì");
    }

    /// Engine trả đúng tiếng vào (trễ đi): A, B và tiếng thường khớp nhau ở mọi lúc, kể cả khi bật, tắt, hỏng và hồi
    /// phục. Nhiễu trắng làm lộ mọi độ lệch.
    #[test]
    fn original_and_voice_stay_aligned_through_every_switch() {
        let frames = SETTLED * 4;
        let on = |i: usize| (10..SETTLED * 2).contains(&i) || i > SETTLED * 3 + 40;
        for x in [noise(0.3, FRAME * frames), voice(0.3, FRAME * frames)] {
            let mut fake = Fake::new(LATENCY, 1.0);
            let out = run(&x, &mut fake, on, |_, _| true);
            for (i, (a, b)) in out.wet.iter().zip(&out.dry).enumerate() {
                assert!((a - b).abs() < 1e-4, "khung {}: {a} và {b}", i / FRAME);
            }
            let total = WAIT + LATENCY;
            let at = SETTLED + 20;
            assert!(out.heard[at], "đã chuyển sang giọng AI");
            assert_eq!(out.delays[at], total as f32);
            let steady = at * FRAME..(at + 50) * FRAME;
            let source = steady.start - total..steady.end - total;
            assert_eq!(out.dry[steady], x[source]);
            for d in out.delays.windows(2) {
                assert!((d[1] - d[0]).abs() < 0.082 * FRAME as f32, "{d:?}");
            }
            // Tắt: về đúng từng mẫu, không còn trễ.
            let rest = (SETTLED * 3 + 20) * FRAME..(SETTLED * 3 + 40) * FRAME;
            assert_eq!(out.delays[SETTLED * 3 + 20], 0.0);
            assert_eq!(out.wet[rest.clone()], x[rest]);
            assert_eq!(fake.link.counters()[1..], [0; 3]);
        }
    }

    /// Giọng AI là tiếng khác hẳn (đảo pha): mọi lần chuyển đều êm, và chỉ có một chỗ chuyển.
    #[test]
    fn switching_on_and_off_never_clicks() {
        let x = sine(200.0, 0.3, FRAME * SETTLED * 3);
        let mut fake = Fake::new(LATENCY, -1.0);
        let out = run(&x, &mut fake, |i| i < SETTLED * 2, |_, _| true);
        assert!(
            max_step(&out.wet) < 1.3 * max_step(&x),
            "{}",
            max_step(&out.wet)
        );
        assert!(max_step(&out.dry) < 1.15 * max_step(&x));
        let switches = out.heard.windows(2).filter(|w| w[0] != w[1]).count();
        assert_eq!(switches, 2);
        // Trong lúc phát giọng AI thì tiếng ra đúng là tiếng engine trả.
        let at = (SETTLED + 20) * FRAME;
        for (wet, dry) in out.wet[at..at + 4800].iter().zip(&out.dry[at..]) {
            assert!((wet + dry).abs() < 1e-5);
        }
    }

    /// Sidecar chết hẳn: về tiếng thường trong dưới 0,1 giây, không câm, không click; quay lại thì phát lại.
    #[test]
    fn a_dead_engine_falls_back_fast_and_comes_back() {
        let x = sine(200.0, 0.3, FRAME * (SETTLED * 2 + 600));
        let dead = SETTLED + 50..SETTLED + 150;
        let mut fake = Fake::new(LATENCY, -1.0);
        let out = run(&x, &mut fake, |_| true, |i, _| !dead.contains(&i));
        assert!(out.heard[dead.start]);
        let silent = out.heard[dead.start..].iter().position(|h| !h).unwrap();
        assert!(silent <= 10, "{silent} khung mới về tiếng thường");
        // Từ lúc đó tiếng ra đúng bằng tiếng thường, tức là tiếng gốc trễ đi.
        let from = (dead.start + silent + 1) * FRAME..dead.end * FRAME;
        for (wet, dry) in out.wet[from.clone()].iter().zip(&out.dry[from]) {
            assert!((wet - dry).abs() < 1e-6);
        }
        assert!(
            max_step(&out.wet) < 1.3 * max_step(&x),
            "{}",
            max_step(&out.wet)
        );
        let back = out.heard[dead.end..].iter().position(|h| *h).unwrap();
        assert!((10..500).contains(&back), "phát lại sau {back} khung");
        let [_, late, gaps, fallbacks] = fake.link.counters();
        assert_eq!((late, gaps, fallbacks), (100, u64::from(HOLD) + 1, 1));
        // Độ trễ giữ nguyên suốt nên không đoạn nào bị lặp hay nuốt.
        let settled = &out.delays[SETTLED..];
        assert!(settled.iter().all(|d| *d == (WAIT + LATENCY) as f32));
    }

    /// Hụt một khung: 10 ms tắt dần rồi nối lại ngay, không bỏ giọng AI và không phát lại tiếng cũ.
    #[test]
    fn a_single_missed_frame_is_only_a_short_dip() {
        let x = sine(200.0, 0.3, FRAME * (SETTLED + 100));
        let mut fake = Fake::new(LATENCY, -1.0);
        let missed = SETTLED + 40;
        let out = run(&x, &mut fake, |_| true, |i, _| i != missed);
        assert!(out.heard[SETTLED..].iter().all(|h| *h));
        assert_eq!(fake.link.counters()[2..], [1, 0]);
        assert!(
            max_step(&out.wet) < 1.6 * max_step(&x),
            "{}",
            max_step(&out.wet)
        );
        // Ngay sau chỗ hụt là tiếng đúng lúc.
        let after = (missed + 5) * FRAME;
        for (wet, dry) in out.wet[after..].iter().zip(&out.dry[after..]) {
            assert!((wet + dry).abs() < 1e-5);
        }
    }

    /// Engine chậm đều, cứ vài khung lại hụt một: bỏ giọng AI thay vì để tiếng vỡ vụn mãi.
    #[test]
    fn constant_stutter_gives_up_on_the_ai_voice() {
        let x = voice(0.3, FRAME * (SETTLED + 800));
        let mut fake = Fake::new(LATENCY, -1.0);
        let out = run(
            &x,
            &mut fake,
            |_| true,
            |i, _| i < SETTLED + 50 || i % 4 != 0,
        );
        let gave_up = out.heard[SETTLED + 50..].iter().position(|h| !h).unwrap();
        assert!(gave_up < 100, "{gave_up}");
        assert!(out.heard[SETTLED + 50 + gave_up..].iter().all(|h| !h));
    }

    /// Mất engine hẳn (`Off`) khi người dùng vẫn để bật: trả lại độ trễ. Đang mở lại (`Returning`): giữ độ trễ.
    #[test]
    fn delay_is_kept_only_while_the_engine_is_coming_back() {
        let x = voice(0.3, FRAME * SETTLED * 4);
        let mut fake = Fake::new(LATENCY, 1.0);
        let out = run(
            &x,
            &mut fake,
            |_| true,
            |i, fake| {
                if i == SETTLED + 50 {
                    fake.link.set_phase(Phase::Returning);
                } else if i == SETTLED * 2 {
                    fake.link.set_phase(Phase::Off);
                }
                true
            },
        );
        assert_eq!(out.delays[SETTLED * 2 - 1], (WAIT + LATENCY) as f32);
        assert_eq!(*out.delays.last().unwrap(), 0.0);
        let tail = x.len() - FRAME * 20;
        assert_eq!(out.wet[tail..], x[tail..]);
        assert_eq!(fake.link.counters()[3], 1);
    }

    /// Đổi model lúc đang nói: tiếng của model cũ có mặt tới hết crossfade, không click, không nuốt chữ, không tính là lỗi.
    #[test]
    fn swapping_the_model_is_smooth_and_not_a_failure() {
        let x = sine(200.0, 0.3, FRAME * SETTLED * 3);
        let swap = SETTLED + 50;
        let mut fake = Fake::new(LATENCY, -1.0);
        let out = run(
            &x,
            &mut fake,
            |_| true,
            |i, fake| {
                if i == swap {
                    fake.link.set_phase(Phase::Swapping(LATENCY as u32));
                } else if i == swap + 15 {
                    fake.link.set_phase(Phase::Returning);
                } else if i == swap + 100 {
                    // Model mới: tiếng khác hẳn, chưa có gì trong bụng.
                    fake.gain = 0.5;
                    fake.line = vec![0.0; LATENCY].into();
                    fake.link.set_phase(Phase::Ready(LATENCY as u32));
                }
                true
            },
        );
        assert!(out.heard[swap - 1] && out.heard[swap], "còn đang crossfade");
        assert!(!out.heard[swap + 2], "xong sau 20 ms");
        assert!(
            max_step(&out.wet) < 1.3 * max_step(&x),
            "{}",
            max_step(&out.wet)
        );
        // Trong lúc chờ: đúng tiếng thường, trễ như cũ, nên không đoạn nào bị lặp hay nuốt.
        let waiting = (swap + 3) * FRAME..(swap + 100) * FRAME;
        for (wet, dry) in out.wet[waiting.clone()].iter().zip(&out.dry[waiting]) {
            assert!((wet - dry).abs() < 1e-6);
        }
        assert!(
            out.delays[swap..]
                .iter()
                .all(|d| *d == (WAIT + LATENCY) as f32)
        );
        let last = x.len() - FRAME * 10;
        for (wet, dry) in out.wet[last..].iter().zip(&out.dry[last..]) {
            assert!((wet - 0.5 * dry).abs() < 1e-4, "đang nghe model mới");
        }
        assert_eq!(fake.link.counters()[1..], [0; 3]);
    }

    /// Engine mới có độ trễ khác: trượt về 0 rồi trượt lại, không nhảy.
    #[test]
    fn a_different_engine_latency_is_reached_smoothly() {
        let x = sine(200.0, 0.3, FRAME * SETTLED * 5);
        let mut fake = Fake::new(LATENCY, 1.0);
        let out = run(
            &x,
            &mut fake,
            |_| true,
            |i, fake| {
                if i == SETTLED + 50 {
                    fake.line = vec![0.0; 480].into();
                    fake.link.set_phase(Phase::Ready(480));
                }
                true
            },
        );
        assert_eq!(*out.delays.last().unwrap(), (WAIT + 480) as f32);
        assert!(*out.heard.last().unwrap());
        assert!(
            max_step(&out.wet) < 1.3 * max_step(&x),
            "{}",
            max_step(&out.wet)
        );
    }

    /// Số vô lý từ tiến trình kia không lọt ra ngoài.
    #[test]
    fn garbage_from_the_engine_never_gets_out() {
        let x = voice(0.3, FRAME * (SETTLED + 100));
        for bad in [f32::NAN, f32::INFINITY, 1e30] {
            let mut fake = Fake::new(0, 1.0);
            let out = run(
                &x,
                &mut fake,
                |_| true,
                |i, fake| {
                    if i == SETTLED + 50 {
                        fake.gain = bad;
                    }
                    true
                },
            );
            assert!(out.wet.iter().all(|v| v.is_finite()));
            assert!(peak(&out.wet) <= 4.0);
        }
    }
}
