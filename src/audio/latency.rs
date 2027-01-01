//! Chính sách độ trễ: chọn chu kỳ WASAPI, buffer mục tiêu và lúc nào lùi về mức an toàn hơn.
//! Toàn bộ là hàm thuần, không phụ thuộc thiết bị.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::stats::SAMPLE_RATE;
use crate::i18n::t;

/// Biên cho jitter đánh thức và gói micro tới muộn, cộng vào buffer tự động.
const JITTER_MARGIN_MS: f32 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LatencyMode {
    /// Chu kỳ mặc định của Windows (thường 10 ms).
    Safe,
    /// `IAudioClient3` khoảng 5 ms.
    #[default]
    Balanced,
    /// `IAudioClient3` khoảng 3 ms: ít biên hơn, tốn CPU hơn.
    Low,
}

impl LatencyMode {
    pub const ALL: [Self; 3] = [Self::Safe, Self::Balanced, Self::Low];

    pub fn label(self) -> &'static str {
        match self {
            Self::Safe => t!("An toàn (10 ms)", "Safe (10 ms)"),
            Self::Balanced => t!("Cân bằng (5 ms)", "Balanced (5 ms)"),
            Self::Low => t!("Thấp (3 ms)", "Low (3 ms)"),
        }
    }

    /// Chu kỳ muốn xin, tính bằng mẫu 48 kHz. `None`: dùng mặc định của Windows.
    ///
    /// Chọn số nguyên mili giây: VB-CABLE chạy theo timer 1 ms, chu kỳ lẻ (như 128 mẫu =
    /// 2,67 ms) bị đánh thức không đều và đo được trễ cao hơn 144 mẫu.
    pub fn period_frames(self) -> Option<u32> {
        match self {
            Self::Safe => None,
            Self::Balanced => Some(240),
            Self::Low => Some(144),
        }
    }

    pub fn safer(self) -> Option<Self> {
        match self {
            Self::Safe => None,
            Self::Balanced => Some(Self::Safe),
            Self::Low => Some(Self::Balanced),
        }
    }
}

/// Khoảng chu kỳ mà audio engine của Windows chấp nhận ở shared mode, tính bằng mẫu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeriodRange {
    pub default: u32,
    pub fundamental: u32,
    pub min: u32,
    pub max: u32,
}

/// Chu kỳ hợp lệ nhỏ nhất không dưới `wanted`. `None` nếu không ngắn hơn được mặc định.
pub fn choose_period(range: PeriodRange, wanted: u32) -> Option<u32> {
    let step = range.fundamental.max(1);
    let period = wanted.max(range.min).div_ceil(step) * step;
    (period < range.default && period <= range.max).then_some(period)
}

/// Buffer mục tiêu giữa micro và đầu ra, tính bằng mẫu.
///
/// Mức buffer nội suy gồm cả phần micro chưa giao (tối đa một chu kỳ capture), và mỗi lần
/// render cần một chu kỳ. Vì vậy tổng hai chu kỳ là sàn vật lý: thấp hơn thì ở pha xấu giữa
/// hai clock chắc chắn cạn. Tự động cộng thêm biên jitter; mức chỉnh tay chỉ bị chặn ở sàn.
pub fn target_frames(capture_ms: f32, render_ms: f32, manual_ms: Option<u32>) -> u32 {
    let floor = capture_ms + render_ms;
    let ms = manual_ms.map_or(floor + JITTER_MARGIN_MS, |ms| (ms as f32).max(floor));
    (ms * SAMPLE_RATE as f32 / 1000.0).round() as u32
}

/// Giới hạn số mẫu xếp sẵn trong tai nghe nghe thử.
///
/// Ghi đầy buffer của WASAPI thì mỗi lần thức dậy vẫn còn thừa hơn một chu kỳ, và tiếng nào cũng phải chờ
/// hết phần thừa đó. Windows chỉ cần đủ một chu kỳ trước mỗi lần lấy, nên bình thường chỉ giữ thêm một biên nhỏ.
/// Thiết bị nào lấy không đều làm tiếng ngắt nhiều lần thì quay về ghi đầy cho tới khi mở lại.
pub struct QueueLimit {
    period: u32,
    steady: bool,
    frames: u32,
    full: u32,
    raised: bool,
    seen: u64,
    recent: [Option<Instant>; Self::LIMIT],
}

impl QueueLimit {
    const MARGIN_MS: f32 = 3.0;
    /// Cùng luật với [`GlitchMonitor`], nhưng không cấp phát vì chạy trong luồng âm thanh.
    const LIMIT: usize = GlitchMonitor::LIMIT as usize;

    /// `total`: tổng số lần ngắt đã có từ trước.
    pub fn new(period_ms: f32, buffer_frames: u32, total: u64) -> Self {
        let frames = |ms: f32| (ms * SAMPLE_RATE as f32 / 1000.0).ceil() as u32;
        let wanted = frames(period_ms + Self::MARGIN_MS);
        Self {
            period: frames(period_ms),
            steady: false,
            frames: wanted.min(buffer_frames),
            full: buffer_frames,
            raised: false,
            seen: total,
            recent: [None; Self::LIMIT],
        }
    }

    /// Nhận tổng số lần ngắt tích lũy.
    pub fn watch(&mut self, total: u64, now: Instant) {
        let new = total.saturating_sub(self.seen);
        self.seen = total;
        for _ in 0..new.min(Self::LIMIT as u64) {
            self.recent.rotate_left(1);
            self.recent[Self::LIMIT - 1] = Some(now);
        }
        if let Some(oldest) = self.recent[0]
            && now.duration_since(oldest) <= GlitchMonitor::WINDOW
        {
            self.frames = self.full;
            self.raised = true;
        }
    }

    /// Đã phải quay về ghi đầy buffer.
    pub fn is_raised(&self) -> bool {
        self.raised
    }

    /// Buffer nạp đầy lúc mở đã rút về mức thường chưa. Chưa thì phải ghi im lặng: nối tiếng sớm hơn làm ring
    /// dồn thêm đúng phần đang rút, và bộ bù drift mất hàng chục giây mới kéo về.
    pub fn is_steady(&mut self, padding: u32) -> bool {
        self.steady |= 2 * self.free(padding) >= self.period as usize;
        self.steady
    }

    /// Số mẫu được ghi thêm khi thiết bị còn `padding` mẫu chưa phát.
    pub fn free(&self, padding: u32) -> usize {
        self.frames.saturating_sub(padding) as usize
    }
}

/// Quyết định khi nào phải lùi về chế độ an toàn hơn: nhiều lần ngắt tiếng trong thời gian ngắn.
/// Một lần lẻ (ví dụ máy bận chốc lát) không đủ để đổi.
pub struct GlitchMonitor {
    last_total: u64,
    recent: VecDeque<(Instant, u64)>,
}

impl GlitchMonitor {
    const WINDOW: Duration = Duration::from_secs(60);
    const LIMIT: u64 = 3;

    pub fn new(total: u64) -> Self {
        Self {
            last_total: total,
            recent: VecDeque::new(),
        }
    }

    /// Nhận tổng số lần ngắt tích lũy; trả về `true` nếu nên lùi.
    pub fn should_step_back(&mut self, total: u64, now: Instant) -> bool {
        if total > self.last_total {
            self.recent.push_back((now, total - self.last_total));
            self.last_total = total;
        }
        while let Some((at, _)) = self.recent.front()
            && now.duration_since(*at) > Self::WINDOW
        {
            self.recent.pop_front();
        }
        self.recent.iter().map(|(_, n)| n).sum::<u64>() >= Self::LIMIT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Giá trị đọc được từ thiết bị thật ngày 27/12/2026.
    const CABLE_IN: PeriodRange = PeriodRange {
        default: 480,
        fundamental: 1,
        min: 128,
        max: 480,
    };
    const USB_MIC: PeriodRange = PeriodRange {
        default: 480,
        fundamental: 480,
        min: 480,
        max: 480,
    };

    #[test]
    fn picks_requested_period_when_supported() {
        assert_eq!(choose_period(CABLE_IN, 240), Some(240));
        assert_eq!(choose_period(CABLE_IN, 64), Some(128));
    }

    #[test]
    fn falls_back_when_device_only_supports_default() {
        assert_eq!(choose_period(USB_MIC, 240), None);
        assert_eq!(choose_period(CABLE_IN, 480), None);
    }

    #[test]
    fn period_is_multiple_of_fundamental() {
        let range = PeriodRange {
            default: 448,
            fundamental: 32,
            min: 128,
            max: 448,
        };
        assert_eq!(choose_period(range, 144), Some(160));
        assert_eq!(choose_period(range, 440), None);
    }

    #[test]
    fn target_follows_real_periods() {
        assert_eq!(target_frames(10.0, 10.0, None), 23 * 48);
        assert_eq!(target_frames(10.0, 5.0, None), 18 * 48);
        assert_eq!(target_frames(3.0, 3.0, None), 9 * 48);
    }

    #[test]
    fn manual_target_is_respected_down_to_the_physical_floor() {
        assert_eq!(target_frames(10.0, 10.0, Some(30)), 1440);
        assert_eq!(target_frames(10.0, 5.0, Some(10)), 15 * 48);
    }

    #[test]
    fn steps_back_only_after_repeated_glitches() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut m = GlitchMonitor::new(5);
        assert!(!m.should_step_back(5, at(0)));
        assert!(!m.should_step_back(6, at(1)));
        assert!(!m.should_step_back(7, at(2)));
        assert!(!m.should_step_back(7, at(70)), "lỗi cũ phải hết hạn");
        assert!(!m.should_step_back(9, at(71)));
        assert!(m.should_step_back(10, at(80)));
    }

    #[test]
    fn headphone_queue_is_short_until_the_device_proves_it_needs_more() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let mut q = QueueLimit::new(10.0, 1056, 7);
        assert_eq!((q.free(0), q.free(144), q.free(1056)), (624, 480, 0));
        for (total, seconds) in [(7, 0), (8, 1), (9, 2), (9, 70), (10, 71), (11, 80)] {
            q.watch(total, at(seconds));
            assert!(!q.is_raised(), "lần lẻ không đủ để đổi, giây {seconds}");
        }
        q.watch(12, at(90));
        assert!(q.is_raised());
        assert_eq!(q.free(576), 480);
        q.watch(12, at(900));
        assert!(q.is_raised(), "không tự rút ngắn lại giữa phiên");
        let mut burst = QueueLimit::new(10.0, 1056, 0);
        burst.watch(50, t);
        assert!(burst.is_raised());
    }

    #[test]
    fn headphone_queue_never_exceeds_the_device_buffer() {
        let q = QueueLimit::new(10.0, 500, 0);
        assert_eq!((q.free(0), q.free(600)), (500, 0));
        assert_eq!(QueueLimit::new(3.0, 316, 0).free(144), 144);
    }

    #[test]
    fn audio_joins_only_after_the_startup_silence_drained() {
        let mut q = QueueLimit::new(10.0, 1056, 0);
        // 1056 mẫu im lặng lúc mở, mỗi chu kỳ thiết bị lấy 480.
        for (padding, steady) in [(1056, false), (576, false), (144, true), (576, true)] {
            assert_eq!(q.is_steady(padding), steady, "{padding}");
        }
    }

    #[test]
    fn modes_step_down_to_safe_and_stop() {
        assert_eq!(LatencyMode::Low.safer(), Some(LatencyMode::Balanced));
        assert_eq!(LatencyMode::Balanced.safer(), Some(LatencyMode::Safe));
        assert_eq!(LatencyMode::Safe.safer(), None);
    }
}
