//! Số đo đã làm mượt để hiển thị. Chỉ luồng UI dùng.

use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use crate::audio::stats::{Stats, linear_to_db};

pub const METER_FLOOR_DB: f32 = -80.0;
const METER_FALL_DB_PER_S: f32 = 40.0;
/// Cảnh báo quá lớn, đèn clipping và dấu "có tín hiệu" còn giữ bấy lâu sau lần cuối.
const HOLD: Duration = Duration::from_secs(3);
/// Trên mức này mới coi là micro có tín hiệu, không phải chỉ có nhiễu điện.
const SIGNAL_DB: f32 = -65.0;

pub struct Meters {
    pub input_db: f32,
    pub output_db: f32,
    pub gate: f32,
    pub compressor: f32,
    pub limiter: f32,
    pub vad: f32,
    /// RMS đầu vào tính riêng lúc có giọng nói.
    speech_db: Option<f32>,
    /// Tổng thời gian đã nghe giọng nói, giây.
    speech_seconds: f32,
    loud_at: Option<Instant>,
    signal_at: Option<Instant>,
    clip_at: Option<Instant>,
    clipped: u64,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            input_db: METER_FLOOR_DB,
            output_db: METER_FLOOR_DB,
            gate: 0.0,
            compressor: 0.0,
            limiter: 0.0,
            vad: 0.0,
            speech_db: None,
            speech_seconds: 0.0,
            loud_at: None,
            signal_at: None,
            clip_at: None,
            clipped: 0,
        }
    }
}

fn recent(at: Option<Instant>) -> bool {
    at.is_some_and(|t| t.elapsed() < HOLD)
}

impl Meters {
    pub fn update(&mut self, stats: &Stats, dt: f32) {
        for (shown, peak) in [
            (&mut self.input_db, &stats.input_peak),
            (&mut self.output_db, &stats.output_peak),
        ] {
            *shown = (*shown - METER_FALL_DB_PER_S * dt)
                .max(linear_to_db(peak.take()))
                .max(METER_FLOOR_DB);
        }
        for (shown, reduction) in [
            (&mut self.gate, &stats.gate_reduction),
            (&mut self.compressor, &stats.compressor_reduction),
            (&mut self.limiter, &stats.limiter_reduction),
        ] {
            *shown = (*shown - METER_FALL_DB_PER_S * dt).max(reduction.take());
        }
        self.vad = stats.vad.load();
        if self.vad > 0.7 {
            self.speech_seconds += dt;
            let level = linear_to_db(stats.input_rms.load());
            let speech = self.speech_db.get_or_insert(level);
            *speech += (level - *speech) * (dt / 2.0).min(1.0);
        }
        let now = Some(Instant::now());
        if self.input_db > -1.0 {
            self.loud_at = now;
        }
        if self.input_db > SIGNAL_DB {
            self.signal_at = now;
        }
        let clipped = stats.clipped_samples.load(Relaxed);
        if clipped > self.clipped {
            self.clip_at = now;
        }
        self.clipped = clipped;
    }

    /// Đầu vào chạm trần trong vài giây vừa qua. Đèn giữ lại nên đỉnh rất ngắn vẫn nhìn thấy.
    pub fn input_too_loud(&self) -> bool {
        recent(self.loud_at)
    }

    /// Đầu ra vừa bị chặn cứng.
    pub fn output_clipping(&self) -> bool {
        recent(self.clip_at)
    }

    pub fn has_signal(&self) -> bool {
        recent(self.signal_at)
    }

    pub fn speech_too_quiet(&self) -> bool {
        self.speech_seconds > 3.0 && self.speech_db.is_some_and(|db| db < -42.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_clipped_sample_stays_visible() {
        let (stats, mut m) = (Stats::default(), Meters::default());
        m.update(&stats, 0.03);
        assert!(!m.output_clipping() && !m.has_signal());
        stats.clipped_samples.store(1, Relaxed);
        stats.input_peak.set_max(1.0);
        m.update(&stats, 0.03);
        m.update(&stats, 1.0);
        assert!(m.output_clipping() && m.input_too_loud() && m.has_signal());
        assert!(m.input_db < -30.0, "thanh đo rơi, đèn vẫn giữ");
    }
}
