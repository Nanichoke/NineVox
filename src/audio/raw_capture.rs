//! Luồng micro riêng cho soundtest, mở ở chế độ RAW của WASAPI.
//!
//! Luồng thường của Windows có thể đi qua hiệu ứng của hệ thống, ví dụ khử noise bằng AI hoặc tự chỉnh mức, trước khi
//! tới ứng dụng. Các hiệu ứng đó nuốt đuôi tiếng phím và có thể biến micro hai kênh thành hai kênh giống hệt nhau. Luồng
//! RAW bỏ qua chúng. Nó chỉ mở trong lúc ghi soundtest và không đụng tới luồng chính, nên tiếng gửi đi không đổi.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;

use wasapi::WasapiError;
use windows::core::w;

use super::devices::{ComGuard, describe_error};
use super::engine::{EVENT_TIMEOUT_MS, ThreadPriority, open_raw_capture, spawn};
use super::ring_buffer::{Consumer, Producer, ring_buffer};
use super::signal::{decode_f32le, downmix_f32le};
use super::stats::SAMPLE_RATE;
use crate::i18n::{Text, text};
use crate::logging::log;

pub(super) struct RawCapture {
    /// Số kênh mà micro báo. Hai kênh thì ring chứa cả hai xen kẽ, còn lại là một kênh.
    pub channels: usize,
    /// Số lần micro báo mất gói hoặc ring đầy.
    pub gaps: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RawCapture {
    /// Lỗi khi micro không hỗ trợ RAW hoặc không mở được.
    pub fn start(id: &str) -> Result<(Self, Consumer), Text> {
        let (ring, rx) = ring_buffer(SAMPLE_RATE as usize * 4);
        let (opened_tx, opened) = mpsc::channel();
        let (stop, gaps) = (Arc::<AtomicBool>::default(), Arc::<AtomicU64>::default());
        let (id, s, g) = (id.to_owned(), stop.clone(), gaps.clone());
        let thread = spawn("ninevox-soundtest", move || {
            if let Err(e) = run(&id, ring, &s, &g, &opened_tx) {
                log(&format!("Luồng RAW của micro: {}", e.for_log()));
                // Không ai nhận nữa nếu luồng đã mở được từ trước.
                let _ = opened_tx.send(Err(e));
            }
        });
        let mut capture = Self {
            channels: 0,
            gaps,
            stop,
            thread: Some(thread),
        };
        capture.channels = opened.recv().unwrap_or_else(|_| {
            Err(text!(
                "Luồng âm thanh gặp lỗi nội bộ (panic)",
                "An audio thread hit an internal error (panic)"
            ))
        })?;
        Ok((capture, rx))
    }
}

impl Drop for RawCapture {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    id: &str,
    mut ring: Producer,
    stop: &AtomicBool,
    gaps: &AtomicU64,
    opened: &Sender<Result<usize, Text>>,
) -> Result<(), Text> {
    let _com = ComGuard::new()?;
    let _priority = ThreadPriority::acquire(w!("Pro Audio"));
    let what = text!("Không mở được micro", "Could not open the microphone");
    let (client, event, info) = open_raw_capture(id, &what)?;
    let channels = info.channels;
    let mut bytes = vec![0u8; info.buffer_frames as usize * channels * 4];
    let mut samples = vec![0f32; info.buffer_frames as usize * 2];
    let mut run = || -> Result<(), WasapiError> {
        let capture = client.get_audiocaptureclient()?;
        client.start_stream()?;
        let _ = opened.send(Ok(channels));
        let mut first = true;
        while !stop.load(Relaxed) {
            let _ = event.wait_for_event(EVENT_TIMEOUT_MS);
            while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
                let (n, packet) = capture.read_from_device(&mut bytes)?;
                let packet_bytes = &bytes[..n as usize * channels * 4];
                let n = if channels == 2 {
                    decode_f32le(packet_bytes, &mut samples)
                } else {
                    downmix_f32le(packet_bytes, channels, &mut samples)
                };
                let full = ring.push_slice(&samples[..n]) < n;
                if full || (packet.flags.data_discontinuity && !first) {
                    gaps.fetch_add(1, Relaxed);
                }
                first = false;
            }
        }
        client.stop_stream()
    };
    run().map_err(|e| {
        describe_error(
            &text!("Micro bị ngắt", "The microphone was interrupted"),
            &e,
        )
    })
}
