//! RNNoise (crate `nnnoiseless`) và bộ ghép khung 480 mẫu.

use nnnoiseless::DenoiseState;

use super::{FRAME, Frame, Smoothed};

/// RNNoise ghép chồng nửa cửa sổ nên khung ra ứng với khung vào liền trước.
pub const RNNOISE_DELAY: usize = FRAME;

/// API cần biên độ PCM 16-bit, không phải ±1.
const PCM_SCALE: f32 = 32_768.0;
/// Input gain cao có thể đẩy mẫu vượt ±1; chỉ chặn để mạng không gặp số vô lý.
const MAX_LEVEL: f32 = 8.0 * PCM_SCALE;

pub struct Denoiser {
    state: Box<DenoiseState<'static>>,
    /// Dùng khi trạng thái chính hỏng (NaN), để không phải cấp phát trong audio thread.
    spare: Option<Box<DenoiseState<'static>>>,
    previous: Frame,
    amount: Smoothed,
    seed: u32,
}

impl Denoiser {
    /// Phải gọi trên chính luồng sẽ xử lý: bộ FFT của crate cấp phát bảng tính ở lần dùng đầu
    /// tiên của mỗi luồng, nên chạy nháp vài khung ở đây.
    pub fn new(amount: f32) -> Self {
        let mut warm_up = DenoiseState::new();
        let (input, mut output) = ([100.0; FRAME], [0.0; FRAME]);
        for _ in 0..3 {
            warm_up.process_frame(&mut output, &input);
        }
        Self {
            state: DenoiseState::new(),
            spare: Some(DenoiseState::new()),
            previous: [0.0; FRAME],
            amount: Smoothed::new(amount, 10.0),
            seed: 1,
        }
    }

    /// Khử noise tại chỗ; `frame` ra trễ đúng `RNNOISE_DELAY`. `amount` 0..1 trộn với tiếng gốc đã
    /// căn trễ. RNNoise luôn chạy để độ trễ không đổi và bật/tắt không gây click.
    ///
    /// Trả về xác suất có giọng nói của khung **vào**, tức là sớm hơn tiếng ra 10 ms.
    pub fn process(&mut self, frame: &mut Frame, amount: f32) -> f32 {
        let mut pcm = [0.0; FRAME];
        for (p, x) in pcm.iter_mut().zip(frame.iter()) {
            // Nhiễu cỡ -150 dBFS giữ trạng thái đệ quy bên trong khỏi vùng denormal khi micro
            // xuất im lặng tuyệt đối.
            self.seed = self
                .seed
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            let dither = (self.seed >> 16) as f32 / 65_536.0 - 0.5;
            *p = (x * PCM_SCALE).clamp(-MAX_LEVEL, MAX_LEVEL) + dither * 2e-3;
        }
        let mut wet = [0.0; FRAME];
        let mut vad = self.state.process_frame(&mut wet, &pcm);
        let healthy = vad.is_finite() && wet.iter().all(|v| v.is_finite());
        if !healthy {
            if let Some(fresh) = self.spare.take() {
                self.state = fresh;
            }
            vad = 0.0;
        }
        let previous = std::mem::replace(&mut self.previous, *frame);
        for ((out, dry), wet) in frame.iter_mut().zip(previous).zip(wet) {
            let amount = self.amount.next(amount);
            let wet = if healthy { wet / PCM_SCALE } else { dry };
            *out = dry + (wet - dry) * amount;
        }
        vad.clamp(0.0, 1.0)
    }
}

/// Chạy một bộ xử lý theo khung 480 mẫu trên block dài tùy ý, ra đúng bấy nhiêu mẫu.
///
/// Độ trễ thêm là `latency()`: 0 khi micro luôn giao bội số của 480 mẫu. Gặp block lẻ `n` thì tăng
/// một lần lên `480 - ƯCLN(n, 480)`, vừa đủ cho mọi block cùng cỡ sau đó (tối đa 479). Nó không
/// giảm lại, nên đường tiếng không bị nhảy qua lại.
pub struct FrameAdapter {
    input: Frame,
    filled: usize,
    /// Hàng đợi vòng cho tiếng đã xử lý.
    output: [f32; FRAME * 3],
    head: usize,
    len: usize,
    latency: usize,
    /// Im lặng còn phải phát trước khi trả tiếng trong hàng đợi.
    owed: usize,
}

impl Default for FrameAdapter {
    fn default() -> Self {
        Self {
            input: [0.0; FRAME],
            filled: 0,
            output: [0.0; FRAME * 3],
            head: 0,
            len: 0,
            latency: 0,
            owed: 0,
        }
    }
}

impl FrameAdapter {
    pub fn latency(&self) -> usize {
        self.latency
    }

    pub fn process(&mut self, block: &mut [f32], mut f: impl FnMut(&mut Frame)) {
        for part in block.chunks_mut(FRAME) {
            for s in part.iter() {
                self.input[self.filled] = *s;
                self.filled += 1;
                if self.filled == FRAME {
                    self.filled = 0;
                    f(&mut self.input);
                    for v in self.input {
                        self.output[(self.head + self.len) % self.output.len()] = v;
                        self.len += 1;
                    }
                }
            }
            let missing = part.len().saturating_sub(self.len + self.owed);
            if missing > 0 {
                let steady = FRAME - gcd(part.len(), FRAME);
                let latency = steady.max(self.latency + missing);
                self.owed += latency - self.latency;
                self.latency = latency;
            }
            for s in part.iter_mut() {
                *s = self.pop();
            }
        }
    }

    fn pop(&mut self) -> f32 {
        if self.owed > 0 {
            self.owed -= 1;
            return 0.0;
        }
        let v = self.output[self.head];
        self.head = (self.head + 1) % self.output.len();
        self.len -= 1;
        v
    }
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{noise, peak, rms_db, sine, voice};
    use super::*;

    fn run(input: &[f32], amount: f32) -> (Vec<f32>, Vec<f32>) {
        let mut d = Denoiser::new(amount);
        let (mut out, mut vad) = (Vec::new(), Vec::new());
        for frame in input.as_chunks::<FRAME>().0 {
            let mut f = *frame;
            vad.push(d.process(&mut f, amount));
            out.extend(f);
        }
        (out, vad)
    }

    /// Độ trễ (mẫu) cho tương quan lớn nhất, và hệ số tương quan.
    fn best_lag(x: &[f32], y: &[f32], max: usize) -> (usize, f32) {
        let y = &y[max..];
        let corr = |lag: usize| {
            let x = &x[max - lag..x.len() - lag];
            let dot: f32 = x.iter().zip(y).map(|(a, b)| a * b).sum();
            let e = |v: &[f32]| v.iter().map(|a| a * a).sum::<f32>();
            dot / (e(x) * e(y)).sqrt()
        };
        (0..max)
            .map(|l| (l, corr(l)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
    }

    #[test]
    fn adapter_keeps_every_sample_with_bounded_latency() {
        // (chuỗi kích thước block, độ trễ mong đợi)
        for (sizes, expected) in [
            (&[480usize][..], 0),
            (&[960], 0),
            (&[240], 240),
            (&[441], 477),
            (&[1], 479),
            (&[7, 480, 1000, 3, 128], usize::MAX),
        ] {
            let input: Vec<f32> = (1..=48_000).map(|i| i as f32).collect();
            let mut a = FrameAdapter::default();
            let (mut out, mut at, mut i) = (Vec::new(), 0, 0);
            while at < input.len() {
                let n = sizes[i % sizes.len()].min(input.len() - at);
                let mut block = input[at..at + n].to_vec();
                a.process(&mut block, |_| {});
                out.extend(block);
                at += n;
                i += 1;
            }
            let latency = a.latency();
            assert!(latency < FRAME);
            if expected != usize::MAX {
                assert_eq!(latency, expected, "block {sizes:?}");
            }
            // Im lặng chèn thêm có thể nằm rải ở vài block đầu; bỏ chúng đi phải còn nguyên chuỗi.
            let zeros = out.iter().filter(|v| **v == 0.0).count();
            assert_eq!(zeros, latency);
            let kept: Vec<f32> = out.into_iter().filter(|v| *v != 0.0).collect();
            assert_eq!(kept, input[..kept.len()]);
        }
    }

    #[test]
    fn silence_stays_silent() {
        let (out, vad) = run(&[0.0; 48_000], 1.0);
        assert!(peak(&out) < 1e-6, "dưới -120 dBFS: {}", peak(&out));
        assert!(vad.iter().all(|v| *v == 0.0));
    }

    /// Nhiễu nặng về trầm như quạt/điều hòa. Nhiễu trắng thuần thì mạng dễ tưởng là giọng nói và
    /// chỉ giảm vài dB, nên ở đó chỉ yêu cầu không làm to thêm.
    #[test]
    fn fan_noise_is_reduced_according_to_amount() {
        let white = noise(0.02, 48_000 * 4);
        let mut low = 0.0;
        let fan: Vec<f32> = white
            .iter()
            .map(|v| {
                low += (v - low) * 0.03;
                low * 5.0
            })
            .collect();
        let tail = 48_000 * 2..;
        let reduction =
            |x: &[f32], amount| rms_db(&x[tail.clone()]) - rms_db(&run(x, amount).0[tail.clone()]);
        let [light, medium, strong] = [0.5, 0.75, 1.0].map(|a| reduction(&fan, a));
        assert!((light - 6.0).abs() < 0.5, "Nhẹ: {light:.1} dB");
        assert!((medium - 12.0).abs() < 0.8, "Cân bằng: {medium:.1} dB");
        assert!(strong > 30.0, "Mạnh: {strong:.1} dB");
        assert!(reduction(&white, 1.0) > 0.0);
    }

    #[test]
    fn voice_like_signal_survives_with_exact_delay() {
        let clean = voice(0.3, 48_000 * 4);
        let noisy: Vec<f32> = clean
            .iter()
            .zip(noise(0.01, clean.len()))
            .map(|(a, b)| a + b)
            .collect();
        let (out, vad) = run(&noisy, 1.0);
        let (lag, r) = best_lag(&clean[48_000..], &out[48_000..], 1200);
        assert!(lag.abs_diff(RNNOISE_DELAY) <= 2, "trễ {lag}");
        assert!(r > 0.95, "tương quan {r}");
        let loss = rms_db(&clean[48_000..]) - rms_db(&out[48_000..]);
        assert!(loss.abs() < 2.0, "giọng đổi mức {loss:.1} dB");
        let speech = vad[100..].iter().filter(|v| **v > 0.5).count();
        assert!(speech > 150, "VAD nhận {speech}/300 khung");
    }

    #[test]
    fn zero_amount_is_a_pure_delay() {
        let input = noise(0.3, 9600);
        let (out, _) = run(&input, 0.0);
        assert_eq!(out[RNNOISE_DELAY..], input[..9600 - RNNOISE_DELAY]);
    }

    #[test]
    fn extreme_levels_give_finite_output() {
        for amplitude in [1e-30, 1e-6, 1.0, 16.0, 1e6] {
            for input in [sine(440.0, amplitude, 24_000), noise(amplitude, 24_000)] {
                let (out, vad) = run(&input, 1.0);
                assert!(out.iter().chain(&vad).all(|v| v.is_finite()), "{amplitude}");
            }
        }
    }
}
