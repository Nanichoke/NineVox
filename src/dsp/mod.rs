//! DSP giọng nói mono 48 kHz.
//!
//! ```text
//! luồng capture:  Input gain -> High-pass -> RNNoise -> Gate -> giọng AI hoặc Voice changer -> PEQ -> Compressor -> (Bypass)
//! luồng render:   Output gain -> Limiter -> Mute -> chặn an toàn
//! ```
//!
//! Mọi hàm `process` chạy trong audio thread: không cấp phát, không khóa, không I/O.

pub mod ai;
pub mod chain;
pub mod denoise;
pub mod dynamics;
pub mod filter;
pub mod psola;
pub mod settings;
pub mod voice;

/// Khung xử lý của RNNoise: 10 ms ở 48 kHz.
pub const FRAME: usize = 480;
pub type Frame = [f32; FRAME];

/// Bộ làm mượt một cực, dùng cho gain/mute/bypass để tránh click.
pub struct Smoothed {
    value: f32,
    coeff: f32,
}

impl Smoothed {
    pub fn new(initial: f32, time_constant_ms: f32) -> Self {
        Self {
            value: initial,
            coeff: one_pole(time_constant_ms),
        }
    }

    #[inline]
    pub fn next(&mut self, target: f32) -> f32 {
        let diff = target - self.value;
        if diff.abs() < 1e-5 {
            // Chốt hẳn vào đích: mute là 0 tuyệt đối và không sinh số denormal.
            self.value = target;
        } else {
            self.value += diff * self.coeff;
        }
        self.value
    }
}

/// Hệ số bộ lọc một cực ứng với hằng số thời gian.
pub fn one_pole(time_constant_ms: f32) -> f32 {
    let samples = time_constant_ms * 0.001 * crate::audio::stats::SAMPLE_RATE as f32;
    1.0 - (-1.0 / samples.max(1.0)).exp()
}

/// Tín hiệu thử dùng chung cho các test.
#[cfg(test)]
pub mod signals {
    use std::f32::consts::TAU;

    pub fn sine(freq: f32, amplitude: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amplitude * (TAU * freq * (i as f64 / 48_000.0) as f32).sin())
            .collect()
    }

    /// Nhiễu trắng đều, lặp lại được.
    pub fn noise(amplitude: f32, n: usize) -> Vec<f32> {
        let mut seed = 0x1234_5678u32;
        (0..n)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    /// Tín hiệu giống nguyên âm: cao độ dao động quanh 140 Hz, ba formant, nhịp âm tiết 4 Hz.
    pub fn voice(amplitude: f32, n: usize) -> Vec<f32> {
        let mut phase = 0.0f32;
        let raw: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / 48_000.0;
                let f0 = 140.0 + 15.0 * (TAU * 0.7 * t).sin();
                phase = (phase + f0 / 48_000.0).fract();
                let mut v = 0.0;
                for h in 1..=30 {
                    let f = f0 * h as f32;
                    let formant = |c: f32, w: f32| (-((f - c) / w).powi(2)).exp();
                    let g = formant(650.0, 200.0)
                        + 0.6 * formant(1200.0, 250.0)
                        + 0.3 * formant(2600.0, 400.0)
                        + 0.05;
                    v += g / (h as f32).sqrt() * (TAU * phase * h as f32).sin();
                }
                v * (0.5 - 0.5 * (TAU * 4.0 * t).cos())
            })
            .collect();
        let peak = raw.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        raw.iter().map(|v| v / peak * amplitude).collect()
    }

    /// Như `voice`, nhưng `f0(giây)` do bên gọi đặt và không ngắt nhịp. Không có thì là im lặng.
    pub fn sung(amplitude: f32, n: usize, f0: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut phase = 0.0f32;
        (0..n)
            .map(|i| {
                let f0 = f0(i as f32 / 48_000.0);
                phase = (phase + f0 / 48_000.0).fract();
                let mut v = 0.0;
                for h in 1..=24 {
                    let f = f0 * h as f32;
                    let formant = |c: f32, w: f32| (-((f - c) / w).powi(2)).exp();
                    let g = formant(700.0, 200.0) + 0.5 * formant(2200.0, 400.0) + 0.04;
                    v += g * (TAU * phase * h as f32).cos();
                }
                v * amplitude * 0.25
            })
            .collect()
    }

    /// Cao độ ở giữa đoạn `x` (từ 50 tới 500 Hz) theo tự tương quan chuẩn hóa. `None` khi không có chu kỳ rõ.
    pub fn frequency(x: &[f32]) -> Option<f32> {
        const LONGEST: usize = 960;
        // Bỏ bớt họa âm cao: khi cao độ đang đổi nhanh chúng lệch pha giữa hai chu kỳ.
        let mut x = x.to_vec();
        for _ in 0..2 {
            x = x
                .windows(48)
                .map(|w| w.iter().sum::<f32>() / 48.0)
                .collect();
        }
        let n = x.len() - LONGEST;
        let likeness: Vec<f64> = (0..LONGEST)
            .map(|lag| {
                // Đối xứng quanh giữa đoạn, để cao độ đang lên hay xuống không làm lệch kết quả.
                let from = (LONGEST - lag) / 2;
                let (mut ab, mut aa, mut bb) = (0.0f64, 1e-12f64, 1e-12f64);
                for (a, b) in x[from..from + n].iter().zip(&x[from + lag..]) {
                    let (a, b) = (f64::from(*a), f64::from(*b));
                    ab += a * b;
                    aa += a * a;
                    bb += b * b;
                }
                ab / (aa * bb).sqrt()
            })
            .collect();
        let best = likeness[96..].iter().copied().fold(0.0, f64::max);
        let lag = (96..LONGEST - 1).find(|&i| {
            likeness[i] > 0.9 * best
                && likeness[i] >= likeness[i - 1]
                && likeness[i] > likeness[i + 1]
        })?;
        let (a, b, c) = (likeness[lag - 1], likeness[lag], likeness[lag + 1]);
        let shift = 0.5 * (a - c) / (a - 2.0 * b + c);
        (best > 0.6).then_some(48_000.0 / (lag as f64 + shift) as f32)
    }

    /// Tần số trung bình bình phương của phổ, Hz: chạy theo formant khi cao độ đứng yên.
    pub fn colour(x: &[f32]) -> f32 {
        let slope: f64 = x.windows(2).map(|w| f64::from(w[1] - w[0]).powi(2)).sum();
        let power: f64 = x.iter().map(|v| f64::from(*v).powi(2)).sum();
        ((slope / power).sqrt() * 48_000.0 / std::f64::consts::TAU) as f32
    }

    pub fn rms_db(x: &[f32]) -> f32 {
        let mean = x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len() as f64;
        10.0 * (mean.max(1e-20)).log10() as f32
    }

    pub fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Bước nhảy lớn nhất giữa hai mẫu liền nhau, để phát hiện click.
    pub fn max_step(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }
}
