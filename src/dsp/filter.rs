//! Biquad (công thức RBJ) và một band EQ đổi tham số được khi đang chạy.

use std::f64::consts::PI;

use super::FRAME;
use super::settings::{Band, BandKind};
use crate::audio::stats::SAMPLE_RATE;

/// Hệ số đã chuẩn hóa a0 = 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coeffs {
    pub fn design(kind: BandKind, freq: f64, gain_db: f64, q: f64) -> Self {
        let rate = f64::from(SAMPLE_RATE);
        let w = 2.0 * PI * freq.clamp(10.0, rate * 0.45) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q.max(0.05));
        let a = 10f64.powf(gain_db / 40.0);
        let shelf = 2.0 * a.sqrt() * alpha;
        let (b0, b1, b2, a0, a1, a2) = match kind {
            BandKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            ),
            BandKind::LowShelf => (
                a * ((a + 1.0) - (a - 1.0) * cos + shelf),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                a * ((a + 1.0) - (a - 1.0) * cos - shelf),
                (a + 1.0) + (a - 1.0) * cos + shelf,
                -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                (a + 1.0) + (a - 1.0) * cos - shelf,
            ),
            BandKind::HighShelf => (
                a * ((a + 1.0) + (a - 1.0) * cos + shelf),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                a * ((a + 1.0) + (a - 1.0) * cos - shelf),
                (a + 1.0) - (a - 1.0) * cos + shelf,
                2.0 * ((a - 1.0) - (a + 1.0) * cos),
                (a + 1.0) - (a - 1.0) * cos - shelf,
            ),
            BandKind::HighPass => (
                (1.0 + cos) / 2.0,
                -(1.0 + cos),
                (1.0 + cos) / 2.0,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
            BandKind::LowPass => (
                (1.0 - cos) / 2.0,
                1.0 - cos,
                (1.0 - cos) / 2.0,
                1.0 + alpha,
                -2.0 * cos,
                1.0 - alpha,
            ),
        };
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    pub fn of(band: &Band) -> Self {
        Self::design(
            band.kind,
            f64::from(band.freq),
            f64::from(band.gain_db),
            f64::from(band.q),
        )
    }

    /// Đáp tuyến biên độ tại `freq`, dB.
    pub fn response_db(&self, freq: f64) -> f64 {
        let w = 2.0 * PI * freq / f64::from(SAMPLE_RATE);
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let power = |x0: f64, x1: f64, x2: f64| {
            (x0 + x1 * c1 + x2 * c2).powi(2) + (x1 * s1 + x2 * s2).powi(2)
        };
        10.0 * (power(self.b0, self.b1, self.b2) / power(1.0, self.a1, self.a2))
            .max(1e-15)
            .log10()
    }

    #[cfg(test)]
    fn is_stable(&self) -> bool {
        self.a2.abs() < 1.0 && self.a1.abs() < 1.0 + self.a2
    }

    fn step_to(&self, to: &Self, n: usize) -> Self {
        let k = 1.0 / n as f64;
        Self {
            b0: (to.b0 - self.b0) * k,
            b1: (to.b1 - self.b1) * k,
            b2: (to.b2 - self.b2) * k,
            a1: (to.a1 - self.a1) * k,
            a2: (to.a2 - self.a2) * k,
        }
    }

    fn add(&mut self, d: &Self) {
        self.b0 += d.b0;
        self.b1 += d.b1;
        self.b2 += d.b2;
        self.a1 += d.a1;
        self.a2 += d.a2;
    }
}

/// Tổng đáp tuyến của các band đang bật.
pub fn total_response_db(bands: &[Band], freq: f64) -> f64 {
    bands
        .iter()
        .filter(|b| b.enabled)
        .map(|b| Coeffs::of(b).response_db(freq))
        .sum()
}

/// Một band chạy realtime. Tham số được làm mượt theo khung và hệ số được nội suy từng mẫu:
/// miền ổn định của (a1, a2) là tam giác lồi nên mọi điểm giữa hai bộ hệ số ổn định đều ổn định.
/// Bật/tắt và đổi loại filter đi qua crossfade với tín hiệu chưa lọc.
pub struct BandFilter {
    kind: BandKind,
    log_freq: f64,
    gain_db: f64,
    q: f64,
    coeffs: Coeffs,
    z1: f64,
    z2: f64,
    /// 0 = bỏ qua filter, 1 = chỉ nghe tiếng đã lọc.
    mix: f64,
}

impl BandFilter {
    pub fn new(band: &Band) -> Self {
        let mut f = Self {
            kind: band.kind,
            log_freq: 0.0,
            gain_db: 0.0,
            q: 1.0,
            coeffs: Coeffs::of(band),
            z1: 0.0,
            z2: 0.0,
            mix: f64::from(u8::from(band.enabled)),
        };
        f.snap(band);
        f
    }

    fn snap(&mut self, band: &Band) {
        self.kind = band.kind;
        self.log_freq = f64::from(band.freq).ln();
        self.gain_db = f64::from(band.gain_db);
        self.q = f64::from(band.q);
        self.coeffs = Coeffs::of(band);
        (self.z1, self.z2) = (0.0, 0.0);
    }

    pub fn process(&mut self, block: &mut [f32], band: &Band) {
        if self.mix == 0.0 {
            if !band.enabled {
                return;
            }
            self.snap(band);
        }
        // Đổi loại filter: tắt dần loại cũ trước, khung sau mới bật loại mới.
        let keep = band.enabled && band.kind == self.kind;
        let max_step = 1.0 / FRAME as f64;

        let mut moving = false;
        for (value, target) in [
            (&mut self.log_freq, f64::from(band.freq).ln()),
            (&mut self.gain_db, f64::from(band.gain_db)),
            (&mut self.q, f64::from(band.q)),
        ] {
            if !keep || *value == target {
                continue;
            }
            moving = true;
            *value += (target - *value) * 0.4;
            if (*value - target).abs() < 1e-3 {
                *value = target;
            }
        }
        let mut goal = self.coeffs;
        let mut step = Coeffs::step_to(&goal, &goal, 1);
        if moving {
            goal = Coeffs::design(self.kind, self.log_freq.exp(), self.gain_db, self.q);
            step = self.coeffs.step_to(&goal, block.len().max(1));
        }

        let mix_target = f64::from(u8::from(keep));
        for s in block.iter_mut() {
            if moving {
                self.coeffs.add(&step);
            }
            let c = &self.coeffs;
            let x = f64::from(*s);
            let y = c.b0 * x + self.z1;
            self.z1 = c.b1 * x - c.a1 * y + self.z2;
            self.z2 = c.b2 * x - c.a2 * y;
            self.mix += (mix_target - self.mix).clamp(-max_step, max_step);
            *s = (x + self.mix * (y - x)) as f32;
        }
        self.coeffs = goal;
        if !(self.z1.is_finite() && self.z2.is_finite()) {
            (self.z1, self.z2) = (0.0, 0.0);
        }
        // Đuôi tắt dần của filter không được trôi vào vùng denormal.
        if self.z1.abs() + self.z2.abs() < 1e-30 {
            (self.z1, self.z2) = (0.0, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::settings::{EqPreset, FLAT_BANDS, range};
    use super::super::signals::{max_step, noise, peak, rms_db, sine};
    use super::*;

    fn band(kind: BandKind, freq: f32, gain_db: f32, q: f32) -> Band {
        Band {
            enabled: true,
            kind,
            freq,
            gain_db,
            q,
        }
    }

    /// Gain thật của filter đo bằng sine, dB.
    fn measured(b: &Band, freq: f32) -> f32 {
        let mut x = sine(freq, 0.25, 48_000);
        let before = rms_db(&x[24_000..]);
        let mut f = BandFilter::new(b);
        for frame in x.chunks_mut(480) {
            f.process(frame, b);
        }
        rms_db(&x[24_000..]) - before
    }

    #[test]
    fn response_is_exact_at_centre_and_on_shelves() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 0.1, "{a} so với {b}");
        for gain in [-12.0, 6.0, 12.0] {
            let p = band(BandKind::Peaking, 1000.0, gain, 1.4);
            near(measured(&p, 1000.0), gain);
            near(measured(&p, 50.0), 0.0);
            let low = band(BandKind::LowShelf, 200.0, gain, 0.7);
            near(measured(&low, 25.0), gain);
            near(measured(&low, 200.0), gain / 2.0);
            near(measured(&low, 5000.0), 0.0);
            let high = band(BandKind::HighShelf, 4000.0, gain, 0.7);
            near(measured(&high, 19_000.0), gain);
            near(measured(&high, 100.0), 0.0);
        }
        let hp = band(
            BandKind::HighPass,
            100.0,
            0.0,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        near(measured(&hp, 100.0), -3.01);
        assert!(measured(&hp, 25.0) < -23.0, "12 dB/octave");
        near(measured(&hp, 1000.0), 0.0);
        // Đường vẽ trên UI phải trùng với tiếng thật.
        let p = band(BandKind::Peaking, 3000.0, 9.0, 2.0);
        for f in [500.0, 2200.0, 3000.0, 4100.0] {
            near(
                measured(&p, f),
                Coeffs::of(&p).response_db(f64::from(f)) as f32,
            );
        }
    }

    #[test]
    fn filters_are_stable_at_every_corner_of_the_range() {
        for kind in BandKind::ALL {
            for freq in [*range::FREQ.start(), 1000.0, *range::FREQ.end()] {
                for gain in [*range::GAIN.start(), 0.0, *range::GAIN.end()] {
                    for q in [*range::Q.start(), 1.0, *range::Q.end()] {
                        let b = band(kind, freq, gain, q);
                        assert!(Coeffs::of(&b).is_stable(), "{b:?}");
                        let mut x = noise(0.5, 9600);
                        // Band 20 Hz, Q 10, +18 dB ngân khoảng nửa giây cho mỗi lần giảm e lần.
                        x.extend(vec![0.0; 480_000]);
                        let mut f = BandFilter::new(&b);
                        for frame in x.chunks_mut(480) {
                            f.process(frame, &b);
                        }
                        assert!(x.iter().all(|v| v.is_finite() && v.abs() < 100.0), "{b:?}");
                        assert!(peak(&x[x.len() - 480..]) < 1e-4, "không tắt: {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn disabled_band_is_bit_exact() {
        let mut b = band(BandKind::Peaking, 1000.0, 12.0, 1.0);
        b.enabled = false;
        let input = noise(0.5, 960);
        let mut x = input.clone();
        BandFilter::new(&b).process(&mut x, &b);
        assert_eq!(x, input);
    }

    /// Kéo tham số, đổi loại và bật/tắt trong khi phát sine: không có bước nhảy lạ.
    #[test]
    fn live_changes_do_not_click() {
        let mut x = sine(300.0, 0.25, 480 * 60);
        // Bước lớn nhất tự nhiên khi đã được nâng 12 dB.
        let natural = max_step(&x) * 4.0;
        let mut f = BandFilter::new(&FLAT_BANDS[4]);
        for (i, frame) in x.chunks_mut(480).enumerate() {
            let mut b = match i / 10 {
                0 => band(BandKind::Peaking, 300.0, 0.0, 1.0),
                1 => band(BandKind::Peaking, 300.0, 12.0, 1.0),
                2 => band(BandKind::Peaking, 5000.0, -12.0, 5.0),
                3 => band(BandKind::LowShelf, 1000.0, 12.0, 0.7),
                4 => band(BandKind::HighPass, 100.0, 0.0, 0.7),
                _ => band(BandKind::Peaking, 300.0, 12.0, 1.0),
            };
            b.enabled = i / 10 != 5;
            f.process(frame, &b);
        }
        assert!(max_step(&x) < natural * 1.1, "{} / {natural}", max_step(&x));
    }

    /// 2,5 kHz và 4,5 kHz chồng lên nhau nên đường tổng cao hơn từng band. Gaming cao nhất, khoảng 7,5 dB; bài thử
    /// cực đoan ±12 dB của người dùng lên tới 18 dB.
    #[test]
    fn presets_stay_moderate() {
        for preset in EqPreset::ALL {
            let bands = preset.tone().bands();
            let limit = if preset == EqPreset::Gaming { 8.0 } else { 5.5 };
            for i in 0..200 {
                let f = 20.0 * 1000f64.powf(f64::from(i) / 199.0);
                let db = total_response_db(&bands, f);
                assert!(db < limit, "{preset:?} nâng {db:.1} dB tại {f:.0} Hz");
                assert!(db > -9.0, "{preset:?} giảm {db:.1} dB tại {f:.0} Hz");
            }
        }
        assert!(total_response_db(&EqPreset::Natural.tone().bands(), 1000.0).abs() < 1e-9);
    }
}
