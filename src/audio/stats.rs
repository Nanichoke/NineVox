//! Tham số điều khiển và thống kê dùng chung giữa UI và luồng âm thanh. Tất cả là atomic.

use std::ops::RangeInclusive;
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed,
};
use std::time::Duration;

use super::drift::RESAMPLER_DELAY;
use crate::ai::link::AiLink;
use crate::dsp::denoise::RNNOISE_DELAY;
use crate::dsp::dynamics::Limiter;
use crate::dsp::settings::{DspSettings, ParamCell};

/// `f32` lưu trong atomic.
#[derive(Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    pub fn store(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

/// Giữ đỉnh lớn nhất kể từ lần UI đọc gần nhất.
#[derive(Default)]
pub struct PeakMeter(AtomicU32);

impl PeakMeter {
    /// Với số không âm, thứ tự của bit `f32` trùng thứ tự giá trị nên `fetch_max` dùng được.
    pub fn update(&self, block: &[f32]) {
        let peak = block.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        self.set_max(peak);
    }
    /// `value` không âm.
    pub fn set_max(&self, value: f32) {
        self.0.fetch_max(value.max(0.0).to_bits(), Relaxed);
    }
    /// Đọc đỉnh và đặt lại về 0.
    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Relaxed))
    }
}

/// Mức RMS chạy, cửa sổ khoảng 300 ms.
#[derive(Default)]
pub struct RmsMeter(AtomicF32);

impl RmsMeter {
    /// Chỉ một luồng được ghi.
    pub fn update(&self, block: &[f32]) {
        let n = block.len().max(1) as f32;
        let mean = block.iter().map(|s| s * s).sum::<f32>() / n;
        let old = self.0.load();
        let value = old + (mean - old) * (n / (0.3 * SAMPLE_RATE as f32)).min(1.0);
        self.0.store(if value > 1e-20 { value } else { 0.0 });
    }
    pub fn load(&self) -> f32 {
        self.0.load().sqrt()
    }
}

/// Phân bố thời gian xử lý mỗi khung DSP. Bậc theo log2, mỗi bậc rộng khoảng 9%.
///
/// Bố cục cố định vì sidecar AI cũng ghi kiểu này trong vùng nhớ dùng chung.
#[repr(C)]
pub struct TimeHistogram {
    buckets: [AtomicU32; Self::BUCKETS],
    total_ns: AtomicU64,
    max_ns: AtomicU64,
}

impl Default for TimeHistogram {
    fn default() -> Self {
        Self {
            buckets: [const { AtomicU32::new(0) }; Self::BUCKETS],
            total_ns: AtomicU64::new(0),
            max_ns: AtomicU64::new(0),
        }
    }
}

/// Thời gian xử lý một khung, µs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameTime {
    pub mean: f32,
    pub p50: f32,
    pub p95: f32,
    pub p99: f32,
    pub max: f32,
}

impl TimeHistogram {
    const BUCKETS: usize = 128;
    const PER_OCTAVE: f32 = 8.0;

    pub fn add(&self, time: Duration) {
        let ns = time.as_nanos() as u64;
        let us = (ns as f32 / 1000.0).max(1.0);
        let i = (us.log2() * Self::PER_OCTAVE) as usize;
        self.buckets[i.min(Self::BUCKETS - 1)].fetch_add(1, Relaxed);
        self.total_ns.fetch_add(ns, Relaxed);
        self.max_ns.fetch_max(ns, Relaxed);
    }

    pub fn get(&self) -> FrameTime {
        let counts: Vec<u64> = self
            .buckets
            .iter()
            .map(|b| b.load(Relaxed).into())
            .collect();
        let total: u64 = counts.iter().sum();
        if total == 0 {
            return FrameTime::default();
        }
        let max = self.max_ns.load(Relaxed) as f32 / 1000.0;
        let percentile = |percent: u64| {
            let mut seen = 0;
            let bucket = counts.iter().position(|c| {
                seen += c;
                seen * 100 >= total * percent
            });
            // Cận trên của bậc, nên không bao giờ báo thấp hơn thật.
            let above = (bucket.unwrap_or(0) + 1) as f32;
            (above / Self::PER_OCTAVE).exp2().min(max)
        };
        FrameTime {
            mean: self.total_ns.load(Relaxed) as f32 / 1000.0 / total as f32,
            p50: percentile(50),
            p95: percentile(95),
            p99: percentile(99),
            max,
        }
    }

    pub fn count(&self) -> u64 {
        let buckets = self.buckets.iter();
        buckets.map(|b| u64::from(b.load(Relaxed))).sum()
    }

    /// Bắt đầu đo lại. Khung đang được ghi cùng lúc có thể lọt lại một phần.
    pub fn reset(&self) {
        for bucket in &self.buckets {
            bucket.store(0, Relaxed);
        }
        self.total_ns.store(0, Relaxed);
        self.max_ns.store(0, Relaxed);
    }
}

/// Đoạn tiếng gần nhất để UI vẽ phổ. Đọc trúng lúc đang ghi chỉ làm hình lệch một khung.
pub struct Scope {
    samples: [AtomicF32; Self::LEN],
    at: AtomicUsize,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            samples: [const { AtomicF32(AtomicU32::new(0)) }; Self::LEN],
            at: AtomicUsize::new(0),
        }
    }
}

impl Scope {
    pub const LEN: usize = 2048;

    pub fn push(&self, block: &[f32]) {
        let mut at = self.at.load(Relaxed);
        for s in block {
            self.samples[at % Self::LEN].store(*s);
            at = at.wrapping_add(1);
        }
        self.at.store(at, Relaxed);
    }

    /// Các mẫu theo thứ tự thời gian, cũ nhất trước.
    pub fn read(&self, out: &mut [f32; Self::LEN]) {
        let at = self.at.load(Relaxed);
        for (i, v) in out.iter_mut().enumerate() {
            *v = self.samples[at.wrapping_add(i) % Self::LEN].load();
        }
    }
}

/// Nhỏ hơn rõ so với tiếng gửi đi, để lần nghe thử đầu tiên không làm giật mình.
pub const MONITOR_DEFAULT_DB: f32 = -12.0;
/// Khoảng âm lượng nghe thử, dB: nguồn duy nhất cho cấu hình, `Controls` và thanh trượt. 0 dB là đúng mức gửi đi,
/// trên đó là phần tăng thêm chỉ có ở tai nghe.
pub const MONITOR_DB_RANGE: RangeInclusive<f32> = -40.0..=12.0;

/// Đưa về `MONITOR_DB_RANGE`; NaN và vô cực thành mặc định.
pub fn clamp_monitor_db(db: f32) -> f32 {
    if db.is_finite() {
        db.clamp(*MONITOR_DB_RANGE.start(), *MONITOR_DB_RANGE.end())
    } else {
        MONITOR_DEFAULT_DB
    }
}

/// UI ghi, luồng âm thanh đọc.
pub struct Controls {
    pub params: ParamCell,
    pub muted: AtomicBool,
    pub bypass: AtomicBool,
    /// Âm lượng tai nghe nghe thử, dB. Không đụng tới tiếng gửi đi. Chỉ ghi qua `set_monitor_db`, nên luồng âm thanh
    /// không bao giờ đọc thấy số ngoài khoảng.
    monitor_db: AtomicF32,
    /// Đường nối với sidecar AI. Ở đây vì nó sống lâu hơn mỗi lần Start.
    pub ai: AiLink,
}

impl Controls {
    pub fn new(settings: &DspSettings, muted: bool, bypass: bool) -> Self {
        Self {
            params: ParamCell::new(settings),
            muted: AtomicBool::new(muted),
            bypass: AtomicBool::new(bypass),
            monitor_db: AtomicF32::new(MONITOR_DEFAULT_DB),
            ai: AiLink::default(),
        }
    }

    pub fn set_monitor_db(&self, db: f32) {
        self.monitor_db.store(clamp_monitor_db(db));
    }

    pub fn monitor_db(&self) -> f32 {
        self.monitor_db.load()
    }
}

pub fn db_to_linear(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn linear_to_db(v: f32) -> f32 {
    20.0 * v.max(1e-6).log10()
}

/// Số dB làm tròn, có dấu cộng khi dương: "+6", "0", "-12".
pub fn signed_whole(db: f64) -> String {
    // Cộng 0 để -0.0 không thành "-0".
    let db = db.round() + 0.0;
    let sign = if db > 0.0 { "+" } else { "" };
    format!("{sign}{db:.0}")
}

/// Luồng âm thanh ghi, UI/log đọc.
#[derive(Default)]
pub struct Stats {
    /// Sau Input gain.
    pub input_peak: PeakMeter,
    pub output_peak: PeakMeter,
    pub input_rms: RmsMeter,
    pub output_rms: RmsMeter,
    /// Xác suất có giọng nói theo RNNoise, 0..1.
    pub vad: AtomicF32,
    pub gate_open: AtomicBool,
    /// Mức giảm lớn nhất kể từ lần đọc trước, dB dương.
    pub gate_reduction: PeakMeter,
    pub compressor_reduction: PeakMeter,
    pub limiter_reduction: PeakMeter,
    /// Độ trễ ghép khung (mẫu); 0 khi micro giao bội số của 480 mẫu.
    pub dsp_framing: AtomicU32,
    pub dsp_time: TimeHistogram,
    /// Độ trễ Voice changer đang cộng thêm (mẫu); 0 khi tắt.
    pub voice_delay: AtomicF32,
    /// Thời gian riêng của Voice changer trong mỗi khung, chỉ tính khung nó có chạy. Đã nằm trong `dsp_time`.
    pub voice_time: TimeHistogram,
    /// Như hai mục trên, cho giọng AI: độ trễ chờ sidecar cộng độ trễ engine tự báo, và thời gian NineVox tốn để gửi,
    /// nhận và trộn. Thời gian của chính engine nằm ở `ai::ipc::Timing`.
    pub ai_delay: AtomicF32,
    pub ai_time: TimeHistogram,
    /// Tiếng sau EQ/compressor, trước Output gain.
    pub scope: Scope,
    /// Số lần buffer cạn khi đang phát.
    pub underruns: AtomicU64,
    /// Số lần buffer đầy hoặc phải cắt bớt vì trễ dồn quá mức.
    pub overruns: AtomicU64,
    /// Tổng mẫu đã bỏ vì overrun.
    pub dropped_samples: AtomicU64,
    /// Số lần Windows báo micro bị mất dữ liệu (DATA_DISCONTINUITY), không tính gói đầu.
    pub capture_glitches: AtomicU64,
    /// Số mẫu đầu ra bị chặn ở ±1.0.
    pub clipped_samples: AtomicU64,
    /// Mức buffer (mẫu) đã lọc, và mục tiêu.
    pub fill: AtomicF32,
    pub target: AtomicU32,
    /// Hiệu chỉnh tốc độ đọc đang áp dụng, đơn vị ppm.
    pub correction_ppm: AtomicF32,
    /// Phần tích phân: ước lượng độ lệch clock dài hạn, ppm.
    pub drift_ppm: AtomicF32,
    /// Tuổi của mẫu micro mới nhất khi tới tay NineVox (mẫu, đã làm mượt), theo mốc QPC.
    pub capture_age: AtomicF32,
    /// Số mẫu xếp trước một mẫu vừa ghi ra, tới vị trí đang phát thật theo `IAudioClock`.
    pub render_queue: AtomicF32,
    /// Mẫu còn trong buffer thiết bị phát lúc được đánh thức (đã làm mượt).
    pub render_padding: AtomicF32,
    /// Biên an toàn nhỏ nhất từng thấy (mẫu): số mẫu còn dư nếu thiết bị phát lấy thêm ngay một
    /// chu kỳ. Âm nghĩa là đã cạn. `i32::MAX` khi chưa đo.
    pub min_headroom: MinGauge,
    /// Số lần thiết bị phát đã cạn hẳn lúc được đánh thức.
    pub device_dry: AtomicU64,
    /// Số lần chỉ ghi được một phần vì ring buffer chưa đủ (không phải lỗi, tiếng không ngắt).
    pub partial_writes: AtomicU64,
    /// Kích thước gói micro gần nhất (mẫu).
    pub packet_frames: AtomicU32,
    /// Khoảng cách giữa hai gói micro: trung bình và lớn nhất, ms.
    pub packet_gap_ms: AtomicF32,
    pub max_packet_gap_ms: AtomicF32,
    pub captured_frames: AtomicU64,
    pub rendered_frames: AtomicU64,
}

pub const SAMPLE_RATE: u32 = 48_000;

/// Giữ giá trị nhỏ nhất.
pub struct MinGauge(AtomicI32);

impl Default for MinGauge {
    fn default() -> Self {
        Self(AtomicI32::new(i32::MAX))
    }
}

impl MinGauge {
    pub fn update(&self, v: i32) {
        self.0.fetch_min(v, Relaxed);
    }
    pub fn reset(&self) {
        self.0.store(i32::MAX, Relaxed);
    }
    pub fn get(&self) -> Option<i32> {
        Some(self.0.load(Relaxed)).filter(|v| *v != i32::MAX)
    }
}

/// Các thành phần của độ trễ ước tính, ms.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Latency {
    /// Tuổi của mẫu micro mới nhất khi tới NineVox.
    pub capture_age: f32,
    /// Buffer giữa hai thiết bị.
    pub fill: f32,
    pub resampler: f32,
    /// Từ lúc NineVox ghi ra tới lúc thiết bị phát, theo `IAudioClock`.
    pub render_queue: f32,
    /// Ghép khung 480 mẫu, khung chồng của RNNoise, và nhìn trước của limiter.
    pub framing: f32,
    pub rnnoise: f32,
    /// Voice changer; 0 khi tắt.
    pub voice: f32,
    /// Giọng AI: hai khung chờ sidecar, cộng độ trễ engine tự báo; 0 khi tắt.
    pub ai: f32,
    pub limiter: f32,
}

impl Latency {
    /// Đường truyền NineVox/WASAPI, cùng định nghĩa với bản 0.0.1.
    pub fn transport(&self) -> f32 {
        self.capture_age + self.fill + self.resampler + self.render_queue
    }
    /// Phần DSP cộng thêm.
    pub fn dsp(&self) -> f32 {
        self.framing + self.rnnoise + self.voice + self.ai + self.limiter
    }
    pub fn total(&self) -> f32 {
        self.transport() + self.dsp()
    }
}

impl Stats {
    /// Trễ ước tính từ lúc micro thu tới lúc thiết bị đầu ra phát, theo mốc thời gian của
    /// WASAPI. Không gồm buffer bên trong VB-CABLE và ứng dụng đích.
    pub fn latency(&self) -> Latency {
        let ms = |samples: f32| samples * 1000.0 / SAMPLE_RATE as f32;
        Latency {
            capture_age: ms(self.capture_age.load()),
            fill: ms(self.fill.load()),
            resampler: ms(RESAMPLER_DELAY as f32),
            render_queue: ms(self.render_queue.load()),
            framing: ms(self.dsp_framing.load(Relaxed) as f32),
            rnnoise: ms(RNNOISE_DELAY as f32),
            voice: ms(self.voice_delay.load()),
            ai: ms(self.ai_delay.load()),
            limiter: ms(Limiter::LOOKAHEAD as f32),
        }
    }

    /// Trễ từ micro tới tai nghe nghe thử. `monitor` là thống kê của nhánh nghe thử. Tiếng rẽ ra ngay sau DSP,
    /// nên buffer và hàng đợi của đầu ra chính không nằm trong đó. Limiter riêng của nhánh cũng nhìn trước 1 ms.
    pub fn monitor_latency(&self, monitor: &Stats) -> Latency {
        let branch = monitor.latency();
        Latency {
            fill: branch.fill,
            resampler: branch.resampler,
            render_queue: branch.render_queue,
            ..self.latency()
        }
    }

    /// Riêng phần chờ của nhánh nghe thử: từ điểm rẽ tới lúc tai nghe phát, không kể limiter.
    pub fn monitor_branch_ms(&self) -> f32 {
        let l = self.latency();
        l.fill + l.resampler + l.render_queue
    }

    pub fn estimated_latency_ms(&self) -> f32 {
        self.latency().total()
    }

    /// Tổng số lần tiếng ra bị ngắt, dùng để quyết định lùi chế độ.
    pub fn interruptions(&self) -> u64 {
        self.underruns.load(Relaxed) + self.device_dry.load(Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_meter_holds_max_then_resets() {
        let m = PeakMeter::default();
        m.update(&[0.1, -0.7, 0.2]);
        m.update(&[0.3]);
        assert_eq!(m.take(), 0.7);
        assert_eq!(m.take(), 0.0);
    }

    #[test]
    fn min_gauge_and_latency_sum() {
        let g = MinGauge::default();
        assert_eq!(g.get(), None);
        g.update(5);
        g.update(-3);
        g.update(9);
        assert_eq!(g.get(), Some(-3));

        let stats = Stats::default();
        stats.capture_age.store(480.0);
        stats.fill.store(960.0);
        stats.render_queue.store(240.0);
        let l = stats.latency();
        assert_eq!((l.capture_age, l.fill, l.render_queue), (10.0, 20.0, 5.0));
        assert!((l.transport() - 35.0 - l.resampler).abs() < 1e-4);
        assert_eq!(l.dsp(), 11.0);
        assert!((l.total() - l.transport() - 11.0).abs() < 1e-4);
    }

    #[test]
    fn monitor_latency_is_separate_from_the_main_path() {
        let (main, monitor) = (Stats::default(), Stats::default());
        main.capture_age.store(480.0);
        main.fill.store(960.0);
        main.render_queue.store(240.0);
        let before = main.latency();
        monitor.fill.store(480.0);
        monitor.render_queue.store(960.0);
        assert_eq!(main.latency(), before, "độ trễ Discord không đổi");
        let branch = monitor.monitor_branch_ms();
        assert!((branch - 30.0 - before.resampler).abs() < 1e-4);
        let ear = main.monitor_latency(&monitor);
        // micro 10 + DSP 11 + nhánh nghe thử; không có buffer 20 ms và hàng đợi 5 ms của đường chính.
        assert!((ear.total() - (10.0 + before.dsp() + branch)).abs() < 1e-4);
        assert_eq!((ear.fill, ear.render_queue), (10.0, 20.0));
    }

    #[test]
    fn frame_time_percentile_ignores_rare_spikes() {
        let h = TimeHistogram::default();
        assert_eq!(h.get(), FrameTime::default());
        for i in 0..1000 {
            h.add(Duration::from_micros(if i < 5 { 3000 } else { 100 }));
        }
        let t = h.get();
        assert!((t.mean - 114.5).abs() < 0.1, "{t:?}");
        assert!((100.0..112.0).contains(&t.p99), "{t:?}");
        assert_eq!(
            (t.p50, t.p95),
            (t.p99, t.p99),
            "995 trên 1000 khung như nhau"
        );
        assert_eq!(t.max, 3000.0);
        assert_eq!(h.count(), 1000);
        h.reset();
        assert_eq!(h.get(), FrameTime::default());
        // Nửa nhanh, một phần mười chậm: mỗi bậc phần trăm rơi vào đúng nhóm.
        for i in 0..1000 {
            h.add(Duration::from_micros(match i {
                0..600 => 100,
                600..900 => 400,
                _ => 2000,
            }));
        }
        let t = h.get();
        assert!((100.0..112.0).contains(&t.p50), "{t:?}");
        assert_eq!((t.p95, t.p99), (2000.0, 2000.0), "{t:?}");
    }

    #[test]
    fn scope_returns_samples_in_order() {
        let scope = Scope::default();
        let all: Vec<f32> = (0..5000).map(|i| i as f32).collect();
        for part in all.chunks(480) {
            scope.push(part);
        }
        let mut out = [0.0; Scope::LEN];
        scope.read(&mut out);
        assert_eq!(out[..], all[5000 - Scope::LEN..]);
    }

    #[test]
    fn rms_meter_settles_on_true_level() {
        let m = RmsMeter::default();
        for _ in 0..400 {
            m.update(&[0.5, -0.5].repeat(240));
        }
        assert!((m.load() - 0.5).abs() < 1e-3);
    }

    /// Mọi đường ghi âm lượng nghe thử đều qua đây; luồng âm thanh chỉ đọc lại.
    #[test]
    fn listening_volume_is_always_inside_the_range() {
        assert_eq!(MONITOR_DB_RANGE, -40.0..=12.0);
        let c = Controls::new(&DspSettings::default(), false, false);
        assert_eq!(c.monitor_db(), -12.0, "mặc định");
        for (set, kept) in [
            (-40.0, -40.0),
            (-12.0, -12.0),
            (-0.5, -0.5),
            (0.0, 0.0),
            (6.0, 6.0),
            (12.0, 12.0),
            (12.01, 12.0),
            (60.0, 12.0),
            (-40.01, -40.0),
            (f32::MIN, -40.0),
            (f32::NAN, -12.0),
            (f32::INFINITY, -12.0),
            (f32::NEG_INFINITY, -12.0),
        ] {
            c.set_monitor_db(set);
            assert_eq!(c.monitor_db(), kept, "{set}");
        }
    }

    #[test]
    fn only_positive_levels_get_a_plus() {
        for (db, text) in [
            (12.0, "+12"),
            (0.6, "+1"),
            (0.4, "0"),
            (0.0, "0"),
            (-0.4, "0"),
            (-12.0, "-12"),
        ] {
            assert_eq!(signed_whole(db), text, "{db}");
        }
    }

    #[test]
    fn db_conversion_round_trips() {
        assert_eq!(db_to_linear(0.0), 1.0);
        assert!((linear_to_db(db_to_linear(-12.0)) + 12.0).abs() < 1e-4);
        assert!((db_to_linear(6.0206) - 2.0).abs() < 1e-4);
    }
}
