//! Bù lệch clock giữa micro và thiết bị phát.
//!
//! Hai thiết bị cùng khai báo 48 kHz nhưng thạch anh khác nhau (thường lệch vài chục tới vài
//! trăm ppm), nên buffer ở giữa sẽ đầy hoặc cạn dần. Ở đây:
//!
//! * [`Resampler`]: nội suy sinc có cửa sổ, đọc nhanh/chậm hơn một chút so với 1:1.
//! * [`DriftController`]: bộ điều khiển PI chậm, giữ mức buffer quanh mục tiêu.

use std::sync::atomic::{AtomicU64, Ordering};

const TAPS: usize = 32;
const PHASES: usize = 256;
/// Độ trễ của resampler, tính bằng mẫu.
pub const RESAMPLER_DELAY: usize = TAPS / 2;

/// Resampler tỉ lệ thay đổi được, chỉ dùng cho tỉ lệ rất gần 1.
/// (Thiết bị không chạy 48 kHz được Windows đổi sang 48 kHz trước khi tới đây.)
pub struct Resampler {
    table: Box<[[f32; TAPS]]>,
    /// Lịch sử ghi hai lần để luôn có một đoạn liên tục dài `TAPS`.
    history: [f32; TAPS * 2],
    head: usize,
    /// Vị trí phân số giữa hai mẫu vào; >= 1 nghĩa là cần nạp thêm mẫu.
    pos: f64,
}

impl Default for Resampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Resampler {
    pub fn new() -> Self {
        let table = (0..=PHASES)
            .map(|p| {
                let frac = p as f64 / PHASES as f64;
                let mut row = [0.0f64; TAPS];
                for (i, c) in row.iter_mut().enumerate() {
                    let t = i as f64 - (TAPS / 2 - 1) as f64 - frac;
                    *c = windowed_sinc(t);
                }
                // Chuẩn hóa để gain DC đúng bằng 1 ở mọi pha.
                let sum: f64 = row.iter().sum();
                row.map(|c| (c / sum) as f32)
            })
            .collect();
        Self {
            table,
            history: [0.0; TAPS * 2],
            head: 0,
            pos: 1.0,
        }
    }

    /// Tạo một mẫu ra, tiến `step` mẫu vào. `None` nếu nguồn hết dữ liệu; trạng thái vẫn hợp lệ
    /// để gọi tiếp khi có thêm dữ liệu.
    #[inline]
    pub fn next(&mut self, step: f64, mut source: impl FnMut() -> Option<f32>) -> Option<f32> {
        while self.pos >= 1.0 {
            let s = source()?;
            self.history[self.head] = s;
            self.history[self.head + TAPS] = s;
            self.head = (self.head + 1) % TAPS;
            self.pos -= 1.0;
        }
        let phase = self.pos * PHASES as f64;
        let index = phase as usize;
        let blend = (phase - index as f64) as f32;
        let (a, b) = (&self.table[index], &self.table[index + 1]);
        let window = &self.history[self.head..self.head + TAPS];
        let mut sum = 0.0;
        for i in 0..TAPS {
            sum += window[i] * (a[i] + (b[i] - a[i]) * blend);
        }
        self.pos += step;
        Some(sum)
    }
}

/// sinc cắt ở 0.95 Nyquist, cửa sổ Kaiser (beta 8, chặn khoảng 80 dB).
fn windowed_sinc(t: f64) -> f64 {
    const CUTOFF: f64 = 0.95;
    const BETA: f64 = 8.0;
    let half = TAPS as f64 / 2.0;
    let r = t / half;
    if r.abs() >= 1.0 {
        return 0.0;
    }
    let x = std::f64::consts::PI * t * CUTOFF;
    let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
    sinc * bessel_i0(BETA * (1.0 - r * r).sqrt()) / bessel_i0(BETA)
}

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-12 {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

/// Bộ điều khiển PI có lọc đầu vào.
///
/// Mô hình: d(fill)/dt = rate * (lệch_clock - hiệu_chỉnh). Hệ số chọn cho tần số riêng
/// 0,2 rad/s, tắt dần tới hạn: đủ chậm để không nghe thấy thay đổi cao độ, đủ nhanh để
/// bám drift nhiệt của thạch anh.
pub struct DriftController {
    target: f64,
    filtered: f64,
    integral: f64,
    correction: f64,
}

impl DriftController {
    const RATE: f64 = 48_000.0;
    const OMEGA: f64 = 0.2;
    const KP: f64 = 2.0 * Self::OMEGA / Self::RATE;
    const KI: f64 = Self::OMEGA * Self::OMEGA / Self::RATE;
    /// Hằng số thời gian lọc mức buffer, giây.
    const FILTER_TAU: f64 = 0.5;
    /// Giới hạn hiệu chỉnh: 0,3 % tương đương khoảng 5 cent.
    pub const MAX_CORRECTION: f64 = 0.003;

    pub fn new(target: f64) -> Self {
        Self {
            target,
            filtered: target,
            integral: 0.0,
            correction: 0.0,
        }
    }

    /// Gọi khi buffer vừa được đưa về mục tiêu. Giữ lại phần tích phân (drift đã học được).
    pub fn restart(&mut self) {
        self.filtered = self.target;
    }

    /// Nhận mức buffer hiện tại, trả về bước đọc (1.0 = đúng tốc độ).
    pub fn update(&mut self, fill: f64, dt: f64) -> f64 {
        self.filtered += (fill - self.filtered) * (dt / (Self::FILTER_TAU + dt));
        let error = self.filtered - self.target;
        let wanted = Self::KP * error + self.integral;
        self.correction = wanted.clamp(-Self::MAX_CORRECTION, Self::MAX_CORRECTION);
        // Chống windup: chỉ tích phân khi chưa chạm giới hạn, hoặc khi đang kéo về.
        if wanted == self.correction || wanted * error < 0.0 {
            self.integral = (self.integral + Self::KI * error * dt)
                .clamp(-Self::MAX_CORRECTION, Self::MAX_CORRECTION);
        }
        1.0 + self.correction
    }

    pub fn filtered_fill(&self) -> f64 {
        self.filtered
    }
    pub fn correction_ppm(&self) -> f64 {
        self.correction * 1e6
    }
    pub fn drift_ppm(&self) -> f64 {
        self.integral * 1e6
    }
}

/// Cặp (tổng mẫu đã ghi, thời điểm ghi) gói trong một atomic.
///
/// Micro giao dữ liệu theo gói 10 ms, nên mức buffer thô nhảy 480 mẫu mỗi khi pha giữa hai
/// thiết bị trượt qua nhau. Nội suy theo thời gian kể từ gói cuối biến nó thành đại lượng
/// liên tục, để bộ điều khiển chỉ thấy drift thật.
#[derive(Default)]
pub struct WriteClock(AtomicU64);

impl WriteClock {
    pub fn publish(&self, written: u32, now_us: u32) {
        self.0.store(
            (u64::from(written) << 32) | u64::from(now_us),
            Ordering::Release,
        );
    }

    /// Mức buffer liên tục tại `now_us`, khi phía đọc đã lấy `read` mẫu.
    pub fn fill_at(&self, read: u32, now_us: u32, sample_rate: u32) -> f64 {
        const MAX_EXTRAPOLATION_US: u32 = 20_000;
        let packed = self.0.load(Ordering::Acquire);
        let (written, at) = ((packed >> 32) as u32, packed as u32);
        let mut elapsed = now_us.wrapping_sub(at);
        if elapsed > u32::MAX / 2 {
            elapsed = 0; // `now_us` được lấy ngay trước lần ghi mới nhất.
        }
        let elapsed = elapsed.min(MAX_EXTRAPOLATION_US);
        let queued = written.wrapping_sub(read) as i32;
        f64::from(queued) + f64::from(elapsed) * f64::from(sample_rate) * 1e-6
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mô phỏng mức buffer với lệch clock cố định; trả về (mức cuối, độ lệch lớn nhất nửa sau).
    fn simulate(drift_ppm: f64, start_offset: f64, seconds: f64) -> (DriftController, f64) {
        let target = 1440.0;
        let mut c = DriftController::new(target);
        let mut fill = target + start_offset;
        let dt = 0.01;
        let steps = (seconds / dt) as usize;
        let mut worst = 0.0f64;
        for i in 0..steps {
            let step = c.update(fill, dt);
            fill += 480.0 * (1.0 + drift_ppm * 1e-6) - 480.0 * step;
            if i > steps / 2 {
                worst = worst.max((fill - target).abs());
            }
        }
        (c, worst)
    }

    #[test]
    fn controller_holds_target_under_constant_drift() {
        for ppm in [-500.0, -50.0, 0.0, 80.0, 500.0] {
            let (c, worst) = simulate(ppm, 0.0, 600.0);
            assert!(worst < 2.0, "{ppm} ppm: lệch {worst} mẫu");
            assert!((c.drift_ppm() - ppm).abs() < 2.0, "ước lượng {ppm} ppm sai");
        }
    }

    #[test]
    fn controller_recovers_from_offset_without_exceeding_limit() {
        let (c, worst) = simulate(100.0, 2000.0, 600.0);
        assert!(worst < 2.0);
        assert!(c.correction_ppm().abs() <= DriftController::MAX_CORRECTION * 1e6);
    }

    #[test]
    fn resampler_preserves_sine_quality() {
        for (freq, step) in [(1000.0, 1.0), (1000.0, 1.002), (8000.0, 0.998)] {
            let w = std::f64::consts::TAU * freq / 48_000.0;
            let mut n = 0u32;
            let mut rs = Resampler::new();
            let (mut noise, mut signal) = (0.0f64, 0.0f64);
            for i in 0..48_000 {
                let y = rs
                    .next(step, || {
                        let s = (w * f64::from(n)).sin() as f32;
                        n += 1;
                        Some(s)
                    })
                    .unwrap();
                if i > 100 {
                    let ideal = (w * (f64::from(i) * step - RESAMPLER_DELAY as f64)).sin();
                    noise += (f64::from(y) - ideal).powi(2);
                    signal += ideal * ideal;
                }
            }
            let snr = 10.0 * (signal / noise).log10();
            assert!(snr > 70.0, "{freq} Hz, step {step}: SNR {snr:.1} dB");
        }
    }

    #[test]
    fn resampler_can_resume_after_source_runs_dry() {
        let mut rs = Resampler::new();
        assert_eq!(rs.next(1.0, || None), None);
        let mut last = 0.0;
        for _ in 0..TAPS * 2 {
            last = rs.next(1.0, || Some(0.5)).unwrap();
        }
        assert!((last - 0.5).abs() < 1e-6);
    }

    #[test]
    fn write_clock_is_continuous_across_packets() {
        let clock = WriteClock::default();
        clock.publish(4800, 100_000);
        let before = clock.fill_at(4000, 109_999, 48_000);
        clock.publish(5280, 110_000);
        let after = clock.fill_at(4000, 110_000, 48_000);
        assert!((after - before).abs() < 1.0, "{before} -> {after}");
    }

    #[test]
    fn write_clock_handles_wraparound_and_stall() {
        let clock = WriteClock::default();
        clock.publish(10, u32::MAX - 500);
        // Bộ đếm mẫu và thời gian đều tràn: 20 mẫu đang chờ + 1001 us (48,048 mẫu).
        let fill = clock.fill_at(10u32.wrapping_sub(20), 500, 48_000);
        assert!((fill - 68.048).abs() < 1e-3, "{fill}");
        // Micro đứng: phần ngoại suy bị chặn ở 20 ms.
        let stalled = clock.fill_at(10, 5_000_000, 48_000);
        assert!((stalled - 960.0).abs() < 1e-9);
    }
}
