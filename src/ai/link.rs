//! Chỗ gặp nhau của luồng âm thanh và luồng quản lý sidecar. Luồng âm thanh chỉ đọc/ghi atomic ở đây.

use std::sync::OnceLock;
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

use super::ipc::AppEnd;

/// Engine đang ở đâu, nhìn từ luồng âm thanh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Không có engine, hoặc sắp không có: không giữ trễ chờ nó.
    Off,
    /// Engine vừa hỏng và đang được mở lại: giữ nguyên độ trễ, để khi nó về thì không phải trượt lại từ đầu.
    Returning,
    /// Người dùng vừa chọn engine hoặc model khác: engine cũ còn chạy thêm một chút, chỉ để crossfade về tiếng dự phòng
    /// có tiếng AI mà dùng. Độ trễ được giữ. Số kèm theo như ở `Ready`.
    Swapping(u32),
    /// Nhận khung được. Số kèm theo là độ trễ riêng của engine, mẫu.
    Ready(u32),
}

/// Đánh dấu `Swapping` trong `AiLink::phase`. Độ trễ thật chỉ vài nghìn mẫu nên không chạm tới bit này.
const SWAPPING: u32 = 1 << 31;

#[derive(Default)]
pub struct AiLink {
    channel: OnceLock<AppEnd>,
    /// 0: `Off`, 1: `Returning`, có bit `SWAPPING`: `Swapping`, còn lại là `Ready(n - 2)`.
    phase: AtomicU32,
    /// Người nghe đang nhận giọng AI ở B.
    pub heard: AtomicBool,
    /// Khung đã gửi, và khung chưa về đúng hẹn.
    pub sent: AtomicU64,
    pub late: AtomicU64,
    /// Trong số khung trễ hẹn, số khung rơi vào lúc đang phát giọng AI: mỗi khung là 10 ms hụt tiếng.
    pub gaps: AtomicU64,
    /// Số lần đang phát giọng AI mà phải chuyển sang tiếng dự phòng.
    pub fallbacks: AtomicU64,
}

impl AiLink {
    /// Mở kênh tiếng lần đầu; các lần sau trả lại đúng kênh đó. Không gọi từ luồng âm thanh.
    pub fn open(&self) -> windows::core::Result<&AppEnd> {
        if self.channel.get().is_none() {
            let _ = self.channel.set(AppEnd::create()?);
        }
        Ok(self.channel.get().expect("vừa đặt"))
    }

    pub fn channel(&self) -> Option<&AppEnd> {
        self.channel.get()
    }

    pub fn set_phase(&self, phase: Phase) {
        let word = match phase {
            Phase::Off => 0,
            Phase::Returning => 1,
            Phase::Swapping(latency) => latency | SWAPPING,
            Phase::Ready(latency) => latency + 2,
        };
        self.phase.store(word, Release);
    }

    pub fn phase(&self) -> Phase {
        match self.phase.load(Acquire) {
            0 => Phase::Off,
            1 => Phase::Returning,
            n if n & SWAPPING != 0 => Phase::Swapping(n & !SWAPPING),
            n => Phase::Ready(n - 2),
        }
    }

    /// (đã gửi, trễ hẹn, hụt tiếng, chuyển dự phòng)
    pub fn counters(&self) -> [u64; 4] {
        [&self.sent, &self.late, &self.gaps, &self.fallbacks].map(|c| c.load(Relaxed))
    }
}
