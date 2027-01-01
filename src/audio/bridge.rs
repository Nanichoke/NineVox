//! Nửa phía phát của cầu nối hai clock: lấy mẫu từ ring buffer qua resampler, bù drift,
//! và xử lý êm underrun/overrun. Không phụ thuộc WASAPI nên test được bằng mô phỏng.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use super::drift::{DriftController, Resampler, WriteClock};
use super::ring_buffer::Consumer;
use super::stats::{SAMPLE_RATE, Stats};

/// Trễ dồn quá mục tiêu bao nhiêu thì cắt thẳng về mục tiêu thay vì chờ PI kéo về.
const RESYNC_EXCESS: f64 = SAMPLE_RATE as f64 * 0.1;
const FADE_IN_STEP: f32 = 1.0 / (0.005 * SAMPLE_RATE as f32);
/// Đuôi tắt dần khi mất dữ liệu, hằng số thời gian khoảng 2 ms.
const TAIL_DECAY: f32 = 0.9896;

/// Đầu đọc của ring cùng số mẫu đã lấy ra. Đi cùng nhau để mức buffer vẫn đúng khi ring được dùng
/// lại cho một lần mở thiết bị khác.
pub struct Source {
    pub rx: Consumer,
    pub read: u32,
}

pub struct Bridge {
    rx: Consumer,
    clock: Arc<WriteClock>,
    resampler: Resampler,
    drift: DriftController,
    target: f64,
    /// Tổng mẫu đã lấy khỏi ring buffer (tràn số là hợp lệ).
    read: u32,
    running: bool,
    fade: f32,
    tail: f32,
    last_out: f32,
}

impl Bridge {
    pub fn new(rx: Consumer, clock: Arc<WriteClock>, target_samples: u32) -> Self {
        Self::resume(Source { rx, read: 0 }, clock, target_samples)
    }

    /// Như `new`, cho ring đã có người đọc trước đó.
    pub fn resume(source: Source, clock: Arc<WriteClock>, target_samples: u32) -> Self {
        let Source { rx, read } = source;
        Self {
            rx,
            clock,
            resampler: Resampler::new(),
            drift: DriftController::new(f64::from(target_samples)),
            target: f64::from(target_samples),
            read,
            running: false,
            fade: 0.0,
            tail: 0.0,
            last_out: 0.0,
        }
    }

    /// Trả lại đầu đọc để dùng cho lần mở sau.
    pub fn into_source(self) -> Source {
        Source {
            rx: self.rx,
            read: self.read,
        }
    }

    /// Đã gom đủ dữ liệu và đang phát tiếng thật.
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// Tạo tiếng ra đã bù drift cho phần trống của thiết bị phát, trả về số mẫu cần ghi.
    ///
    /// `out` dài bằng phần trống; thiết bị còn `queued` mẫu chưa phát và lấy `period` mẫu mỗi
    /// chu kỳ. Khi ring buffer chưa đủ, chỉ ghi phần đang có miễn là thiết bị còn ít nhất một
    /// chu kỳ; phần thiếu được bù ở lần sau. Nếu cứ cố lấp đầy thì ring có thể cạn oan trong
    /// khi thiết bị vẫn còn tiếng để phát. Chỉ khi thiết bị sắp cạn thật mới tính underrun.
    pub fn render(
        &mut self,
        out: &mut [f32],
        queued: usize,
        period: usize,
        now_us: u32,
        stats: &Stats,
    ) -> usize {
        let enough = |ready: usize, free: usize| ready >= free || queued + ready >= period;
        let mut fill = self.clock.fill_at(self.read, now_us, SAMPLE_RATE);
        if self.running && fill > self.target + RESYNC_EXCESS {
            stats.overruns.fetch_add(1, Relaxed);
            let dropped = self.trim_to_target(fill);
            stats.dropped_samples.fetch_add(dropped, Relaxed);
            self.begin_fade_in();
            fill = self.target;
        } else if !self.running
            && fill >= self.target
            // `fill` gồm cả phần nội suy chưa tới tay: phải có thật ít nhất một chu kỳ trong ring,
            // nếu không thì micro ngừng gửi cũng bị hiểu là đã sẵn sàng.
            && self.ready(fill - self.target) >= period.min(out.len())
        {
            self.trim_to_target(fill);
            self.begin_fade_in();
            self.running = true;
            fill = self.target;
        }

        let mut n = out.len();
        if self.running {
            let ready = self.ready(0.0);
            stats
                .min_headroom
                .update((queued + ready.min(n)) as i32 - period as i32);
            if ready < n && enough(ready, n) {
                n = ready;
                stats.partial_writes.fetch_add(1, Relaxed);
            }
        }
        let out = &mut out[..n];

        let mut step = 1.0;
        if self.running {
            step = self
                .drift
                .update(fill, out.len() as f64 / f64::from(SAMPLE_RATE));
            stats.fill.store(self.drift.filtered_fill() as f32);
            stats
                .correction_ppm
                .store(self.drift.correction_ppm() as f32);
            stats.drift_ppm.store(self.drift.drift_ppm() as f32);
        } else {
            stats.fill.store(fill.max(0.0) as f32);
        }

        for sample in out {
            let mut value = 0.0;
            if self.running {
                let (rx, read) = (&mut self.rx, &mut self.read);
                let next = self.resampler.next(step, || {
                    let mut one = [0.0];
                    (rx.pop_slice(&mut one) == 1).then(|| {
                        *read = read.wrapping_add(1);
                        one[0]
                    })
                });
                match next {
                    Some(v) => {
                        value = v * self.fade;
                        self.fade = (self.fade + FADE_IN_STEP).min(1.0);
                    }
                    None => {
                        stats.underruns.fetch_add(1, Relaxed);
                        self.running = false;
                        self.tail = self.last_out;
                    }
                }
            }
            if self.tail != 0.0 {
                self.tail *= TAIL_DECAY;
                if self.tail.abs() < 1e-6 {
                    self.tail = 0.0;
                }
            }
            self.last_out = value + self.tail;
            *sample = self.last_out;
        }
        n
    }

    /// Số mẫu ra chắc chắn tạo được từ ring buffer sau khi bỏ `excess` mẫu cũ nhất.
    fn ready(&self, excess: f64) -> usize {
        // Resampler có thể đọc nhanh hơn 1:1, cộng tối đa một mẫu do làm tròn vị trí.
        let input = (self.rx.len() as f64 - excess - 1.0).max(0.0);
        (input / (1.0 + DriftController::MAX_CORRECTION)) as usize
    }

    fn begin_fade_in(&mut self) {
        self.tail = self.last_out;
        self.fade = 0.0;
        self.drift.restart();
    }

    fn trim_to_target(&mut self, fill: f64) -> u64 {
        let excess = (fill - self.target).max(0.0) as usize;
        let dropped = self.rx.discard(excess);
        self.read = self.read.wrapping_add(dropped as u32);
        dropped as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::ring_buffer::{Producer, ring_buffer};

    use crate::audio::latency::target_frames;

    const TARGET: u32 = 1440;
    /// (chu kỳ, buffer) của đầu ra đo được trên CABLE In 16ch: mặc định, 5 ms và 3 ms.
    const OUTPUTS: [(usize, usize); 3] = [(480, 1056), (240, 528), (144, 316)];

    /// Hai thiết bị ảo có clock lệch nhau. Micro giao gói 480 mẫu; đầu ra lấy `period` mẫu mỗi
    /// chu kỳ từ buffer riêng của nó. Cả hai bên đều bị đánh thức trễ ngẫu nhiên 0..2 ms.
    struct Sim {
        tx: Producer,
        clock: Arc<WriteClock>,
        bridge: Bridge,
        stats: Stats,
        written: u32,
        phase: f64,
        capture_period_us: f64,
        next_capture_us: f64,
        next_render_us: f64,
        capture_delay_us: f64,
        render_delay_us: f64,
        capture_on: bool,
        render_on: bool,
        period: usize,
        device_buffer: usize,
        /// Mẫu đang nằm trong buffer của thiết bị phát.
        queued: usize,
        /// Cứ bao nhiêu chu kỳ thì thiết bị phát lấy sớm một chu kỳ (0: không bao giờ).
        early_pull_every: u32,
        cycle: u32,
        /// Số lần thiết bị phát cạn thật.
        device_dry: u32,
        jitter: u32,
    }

    impl Sim {
        fn new(drift_ppm: f64) -> Self {
            Self::with(drift_ppm, OUTPUTS[0], TARGET)
        }

        fn with(drift_ppm: f64, (period, device_buffer): (usize, usize), target: u32) -> Self {
            let (tx, rx) = ring_buffer(16_384);
            let clock = Arc::new(WriteClock::default());
            Self {
                tx,
                bridge: Bridge::new(rx, clock.clone(), target),
                clock,
                stats: Stats::default(),
                written: 0,
                phase: 0.0,
                capture_period_us: 10_000.0 / (1.0 + drift_ppm * 1e-6),
                next_capture_us: 0.0,
                next_render_us: 3_000.0,
                capture_delay_us: 0.0,
                render_delay_us: 0.0,
                capture_on: true,
                render_on: true,
                period,
                device_buffer,
                queued: device_buffer,
                early_pull_every: 0,
                cycle: 0,
                device_dry: 0,
                jitter: 1,
            }
        }

        fn random_delay_us(&mut self) -> f64 {
            self.jitter = self
                .jitter
                .wrapping_mul(1_664_525)
                .wrapping_add(1_013_904_223);
            f64::from(self.jitter >> 21)
        }

        fn capture(&mut self, now_us: f64) {
            let mut block = [0.0f32; 480];
            for s in &mut block {
                *s = (0.5 * self.phase.sin()) as f32;
                self.phase += std::f64::consts::TAU * 1000.0 / 48_000.0;
            }
            let n = self.tx.push_slice(&block);
            self.written = self.written.wrapping_add(n as u32);
            self.clock.publish(self.written, now_us as u64 as u32);
        }

        fn render(&mut self, now_us: f64, output: &mut Vec<f32>) {
            let pull = match self.cycle.checked_rem(self.early_pull_every) {
                Some(1) => 2 * self.period,
                Some(2) => 0,
                _ => self.period,
            };
            self.cycle += 1;
            self.device_dry += u32::from(self.queued < pull);
            self.queued = self.queued.saturating_sub(pull);
            let mut out = vec![0.0f32; self.device_buffer - self.queued];
            let n = self.bridge.render(
                &mut out,
                self.queued,
                self.period,
                now_us as u64 as u32,
                &self.stats,
            );
            self.queued += n;
            output.extend_from_slice(&out[..n]);
        }

        /// Chạy `seconds`, trả về tiếng ra. Micro phát sin 1 kHz theo clock của chính nó.
        fn run(&mut self, seconds: f64) -> Vec<f32> {
            let render_period_us = self.period as f64 / 0.048;
            let end = self.next_render_us + seconds * 1e6;
            let mut output = Vec::new();
            while self.next_render_us < end {
                let capture_at = self.next_capture_us + self.capture_delay_us;
                let render_at = self.next_render_us + self.render_delay_us;
                if capture_at <= render_at {
                    if self.capture_on {
                        self.capture(capture_at);
                    }
                    self.next_capture_us += self.capture_period_us;
                    self.capture_delay_us = self.random_delay_us();
                } else {
                    if self.render_on {
                        self.render(render_at, &mut output);
                    }
                    self.next_render_us += render_period_us;
                    self.render_delay_us = self.random_delay_us();
                }
            }
            output
        }
    }

    fn max_step(s: &[f32]) -> f32 {
        s.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }
    /// Bước lớn nhất giữa hai mẫu của sin 1 kHz biên độ 0.5, thêm biên cho fade/đuôi.
    const SINE_STEP: f32 = 0.5 * 0.131;

    /// Lệch 200 ppm quét qua mọi pha giữa hai thiết bị mỗi 50 giây.
    #[test]
    fn thirty_minutes_of_drift_without_underrun_or_growing_latency() {
        std::thread::scope(|scope| {
            for output in OUTPUTS {
                for ppm in [-200.0, 200.0] {
                    scope.spawn(move || {
                        let what = format!("đầu ra {output:?}, {ppm} ppm");
                        let target = target_frames(10.0, output.0 as f32 / 48.0, None);
                        let mut sim = Sim::with(ppm, output, target);
                        sim.run(120.0);
                        for _ in 0..28 {
                            let out = sim.run(60.0);
                            let fill = sim.stats.fill.load();
                            assert!((fill - target as f32).abs() < 60.0, "{what}: fill {fill}");
                            assert!(max_step(&out) < SINE_STEP * 1.05, "{what}: gián đoạn");
                        }
                        assert_eq!(sim.stats.underruns.load(Relaxed), 0, "{what}");
                        assert_eq!(sim.stats.overruns.load(Relaxed), 0, "{what}");
                        assert_eq!(sim.device_dry, 0, "{what}");
                        let est = sim.stats.drift_ppm.load();
                        assert!((est - ppm as f32).abs() < 40.0, "{what}: ước lượng {est}");
                    });
                }
            }
        });
    }

    #[test]
    fn early_device_pull_never_underruns_at_any_phase() {
        for output in OUTPUTS {
            let target = target_frames(10.0, output.0 as f32 / 48.0, None);
            for phase_us in (0..10_000).step_by(250) {
                let what = format!("đầu ra {output:?}, pha {phase_us} us");
                let mut sim = Sim::with(0.0, output, target);
                sim.next_render_us = f64::from(phase_us);
                sim.early_pull_every = 50;
                let out = sim.run(20.0);
                assert_eq!(sim.stats.underruns.load(Relaxed), 0, "{what}");
                assert_eq!(sim.device_dry, 0, "{what}");
                assert!(max_step(&out) < SINE_STEP * 1.05, "{what}");
            }
        }
    }

    #[test]
    fn headroom_turns_negative_only_when_audio_is_lost() {
        let mut sim = Sim::with(0.0, OUTPUTS[1], 864);
        sim.run(5.0);
        assert!(sim.stats.min_headroom.get().unwrap() >= 0);
        sim.capture_on = false;
        sim.run(0.5);
        assert!(sim.stats.min_headroom.get().unwrap() < 0);
        assert_eq!(sim.stats.underruns.load(Relaxed), 1);
    }

    #[test]
    fn pitch_is_preserved() {
        let mut sim = Sim::new(100.0);
        sim.run(60.0);
        let out = sim.run(10.0);
        let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        assert!((crossings as i32 - 10_000).abs() <= 5, "{crossings} chu kỳ");
    }

    #[test]
    fn underrun_is_counted_once_fades_out_and_recovers() {
        let mut sim = Sim::new(0.0);
        let mut out = sim.run(2.0);
        sim.capture_on = false;
        out.extend(sim.run(0.5));
        assert_eq!(sim.stats.underruns.load(Relaxed), 1);
        assert_eq!(*out.last().unwrap(), 0.0);
        sim.capture_on = true;
        let tail = sim.run(2.0);
        out.extend(&tail);
        assert_eq!(sim.stats.underruns.load(Relaxed), 1);
        assert!(tail[tail.len() - 4800..].iter().any(|s| s.abs() > 0.45));
        assert!(max_step(&out) < SINE_STEP * 1.2, "click {}", max_step(&out));
    }

    #[test]
    fn long_render_stall_is_trimmed_instead_of_adding_latency() {
        let mut sim = Sim::new(0.0);
        let mut out = sim.run(2.0);
        sim.render_on = false;
        sim.run(0.25);
        sim.render_on = true;
        out.extend(sim.run(2.0));
        assert_eq!(sim.stats.overruns.load(Relaxed), 1);
        assert!(sim.stats.dropped_samples.load(Relaxed) > 10_000);
        assert!((sim.stats.fill.load() - TARGET as f32).abs() < 200.0);
        assert!(max_step(&out) < SINE_STEP * 1.5, "click {}", max_step(&out));
    }

    #[test]
    fn silence_until_primed() {
        let (_tx, rx) = ring_buffer(4096);
        let mut bridge = Bridge::new(rx, Arc::new(WriteClock::default()), TARGET);
        let stats = Stats::default();
        let mut out = [1.0f32; 480];
        assert_eq!(bridge.render(&mut out, 576, 480, 0, &stats), 480);
        assert_eq!(out, [0.0; 480]);
        assert_eq!(stats.underruns.load(Relaxed), 0);
    }
}
