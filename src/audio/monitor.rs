//! Nghe thử trực tiếp: một nhánh phát thứ hai ra tai nghe, tách hẳn khỏi đường gửi Discord/OBS.
//!
//! ```text
//! luồng capture:   VoiceChain (sau DSP và A/B) -> MonitorTap -> ring
//! luồng nghe thử:  ring -> Bridge (drift) -> MonitorStage (phần tăng, Output gain, limiter, phần giảm, fade)
//!                       -> upmix -> tai nghe
//! ```
//!
//! Rẽ ở đây thì tiếng không phải chờ buffer của đường gửi đi rồi mới chờ buffer của tai nghe. Output gain và
//! limiter là bản riêng, cùng thông số; Mute chỉ có ở đường gửi đi nên không đụng tới nhánh này.
//!
//! Luồng capture chỉ làm đúng một việc cho nhánh này: chép block vào ring, sau khi đường chính đã có phần của nó.
//! Ring đầy thì mẫu bị bỏ, không ai chờ ai. Mở, đóng, treo hay hỏng thiết bị nghe thử đều chỉ xảy ra trên
//! luồng nghe thử.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wasapi::{Direction, WasapiError};
use windows::core::w;

use super::bridge::{Bridge, Source};
use super::devices::{ComGuard, describe_error};
use super::drift::WriteClock;
use super::engine::{
    Average, EVENT_TIMEOUT_MS, Qpc, RENDER_SETTLE, STALL_TIMEOUT, StreamInfo, WARM_UP,
};
use super::engine::{ThreadPriority, open, spawn};
use super::latency::{QueueLimit, target_frames};
use super::ring_buffer::{Producer, ring_buffer};
use super::signal::upmix_f32le;
use super::stats::{AtomicF32, Controls, SAMPLE_RATE, Stats, db_to_linear};
use crate::dsp::Smoothed;
use crate::dsp::chain::Loudness;
use crate::i18n::{Text, text};
use crate::logging::log;

const FADE_IN_MS: f32 = 100.0;
const FADE_OUT_MS: f32 = 25.0;
/// Quãng trượt của phần giảm và phần tăng. Phần tăng trượt chậm hơn: limiter cần khoảng 80 ms để nhả, nên rút phần
/// tăng nhanh hơn nó thì tiếng to bị hụt mất một nhịp (15 ms: hụt 3,9 dB trong 150 ms; 60 ms: 0,6 dB).
const CUT_MS: f32 = 15.0;
const BOOST_MS: f32 = 60.0;
/// Tắt nghe thử lâu hơn mức này thì cắt luôn, không chờ thiết bị phát nốt.
const CLOSE_LIMIT: Duration = Duration::from_millis(300);
/// Khi dừng cả đường tiếng, chờ luồng nghe thử tối đa bấy lâu rồi bỏ mặc nó tự kết thúc: driver tai
/// nghe bị treo không được giữ nút Stop.
const JOIN_LIMIT: Duration = Duration::from_millis(1000);

#[derive(Clone, Debug, Default)]
pub enum MonitorStatus {
    #[default]
    Off,
    Opening,
    Listening(Box<StreamInfo>),
    Error(Text),
}

/// Output gain và limiter như tiếng gửi đi, cộng với âm lượng và fade của tai nghe.
///
/// Âm lượng tách làm hai. Phần trên 0 dB đứng trước limiter riêng của nhánh này, nên đỉnh không bao giờ vượt trần của
/// limiter, kể cả khi loa ngoài bị hú, và không cần thêm limiter hay độ trễ. Phần dưới 0 dB đứng sau limiter. Từ 0 dB
/// trở xuống thì phần tăng đúng bằng 1, nên từng mẫu giống hệt khi chưa có nó.
pub struct MonitorStage {
    boost: Smoothed,
    loudness: Loudness,
    cut: Smoothed,
    fade: f32,
}

/// (phần tăng, phần giảm) của âm lượng nghe thử; tích của chúng là âm lượng.
fn volume(controls: &Controls) -> (f32, f32) {
    let volume = db_to_linear(controls.monitor_db());
    (volume.max(1.0), volume.min(1.0))
}

impl MonitorStage {
    pub fn new(controls: &Controls) -> Self {
        let (boost, cut) = volume(controls);
        Self {
            boost: Smoothed::new(boost, BOOST_MS),
            loudness: Loudness::new(controls),
            cut: Smoothed::new(cut, CUT_MS),
            fade: 0.0,
        }
    }

    /// `audible` là `false` khi chưa có tiếng thật hoặc đang đóng: tiếng tắt dần về 0.
    pub fn process(&mut self, block: &mut [f32], controls: &Controls, audible: bool) {
        let step = |ms: f32| 1000.0 / (ms * SAMPLE_RATE as f32);
        let step = if audible {
            step(FADE_IN_MS)
        } else {
            -step(FADE_OUT_MS)
        };
        let (boost, cut) = volume(controls);
        for x in block.iter_mut() {
            *x *= self.boost.next(boost);
        }
        self.loudness.process(block, controls);
        for x in block {
            let v = *x * self.cut.next(cut) * self.fade;
            *x = if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            self.fade = (self.fade + step).clamp(0.0, 1.0);
        }
    }

    pub fn is_silent(&self) -> bool {
        self.fade == 0.0
    }
}

/// Phần dùng chung giữa luồng capture, luồng nghe thử và UI.
struct Link {
    /// Thiết bị nghe thử đang nhận tiếng; tắt thì luồng capture không chép gì.
    open: AtomicBool,
    clock: Arc<WriteClock>,
    epoch: Instant,
    /// Chu kỳ của micro, tức nhịp mà tiếng được đẩy vào ring.
    source_period_ms: AtomicF32,
    /// Tai nghe đã bị ngắt nhiều lần nên đang được ghi đầy buffer.
    raised_queue: AtomicBool,
    stats: Stats,
    status: Mutex<MonitorStatus>,
    wanted: Mutex<Option<String>>,
    wake: Condvar,
    /// Tăng mỗi khi `wanted` đổi hoặc phải dừng; vòng lặp thời gian thực chỉ đọc số này.
    generation: AtomicU32,
    stop: AtomicBool,
}

impl Link {
    fn now_us(&self) -> u32 {
        self.epoch.elapsed().as_micros() as u32
    }

    fn change(&self, edit: impl FnOnce(&mut Option<String>)) {
        let mut wanted = self.wanted.lock().unwrap();
        edit(&mut wanted);
        self.generation.fetch_add(1, Relaxed);
        self.wake.notify_all();
    }

    fn set_status(&self, status: MonitorStatus) {
        *self.status.lock().unwrap() = status;
    }

    /// Chờ yêu cầu mới hơn `seen`. `None` khi phải kết thúc.
    fn next_request(&self, seen: u32) -> Option<(u32, Option<String>)> {
        let mut wanted = self.wanted.lock().unwrap();
        loop {
            if self.stop.load(Relaxed) {
                return None;
            }
            let generation = self.generation.load(Relaxed);
            if generation != seen {
                return Some((generation, wanted.clone()));
            }
            wanted = self.wake.wait(wanted).unwrap();
        }
    }
}

/// Đầu ghi, luồng capture giữ.
pub struct MonitorTap {
    tx: Producer,
    written: u32,
    link: Arc<Link>,
}

impl MonitorTap {
    /// Chạy trong luồng capture: không cấp phát, không khóa, không bao giờ chờ.
    pub fn push(&mut self, block: &[f32]) {
        if !self.link.open.load(Relaxed) {
            return;
        }
        let pushed = self.tx.push_slice(block);
        self.written = self.written.wrapping_add(pushed as u32);
        self.link.clock.publish(self.written, self.link.now_us());
        if pushed < block.len() {
            let stats = &self.link.stats;
            stats.overruns.fetch_add(1, Relaxed);
            let dropped = (block.len() - pushed) as u64;
            stats.dropped_samples.fetch_add(dropped, Relaxed);
        }
    }

    pub fn set_source_period(&self, ms: f32) {
        self.link.source_period_ms.store(ms);
    }
}

/// Cho luồng giám sát của đường chính: ghi log định kỳ và tắt nghe thử khi đường chính kết thúc.
#[derive(Clone)]
pub struct MonitorHandle(Arc<Link>);

impl MonitorHandle {
    /// Một dòng thống kê khi đang nghe thử.
    pub fn log_line(&self) -> Option<String> {
        let listening = matches!(*self.0.status.lock().unwrap(), MonitorStatus::Listening(_));
        listening.then(|| format!("Nghe thử: {}", summary(&self.0)))
    }

    pub fn turn_off(&self) {
        self.0.change(|wanted| *wanted = None);
    }
}

pub struct Monitor {
    link: Arc<Link>,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    /// Tạo luồng nghe thử ở trạng thái tắt; chưa chạm tới thiết bị nào.
    pub fn new(controls: Arc<Controls>, wanted_period: Option<u32>) -> (Self, MonitorTap) {
        let (tap, source) = link();
        let link = tap.link.clone();
        let l = link.clone();
        let thread = spawn("ninevox-monitor", move || {
            run(&l, &controls, source, wanted_period);
        });
        let monitor = Self {
            link,
            thread: Some(thread),
        };
        (monitor, tap)
    }

    /// Nghe thử ở thiết bị này, hoặc tắt. Trả về ngay; thiết bị mở và đóng trên luồng nghe thử.
    pub fn set(&self, device_id: Option<String>) {
        if device_id.is_some() {
            self.link.set_status(MonitorStatus::Opening);
        }
        self.link.change(|wanted| *wanted = device_id);
    }

    pub fn handle(&self) -> MonitorHandle {
        MonitorHandle(self.link.clone())
    }

    pub fn status(&self) -> MonitorStatus {
        self.link.status.lock().unwrap().clone()
    }

    pub fn stats(&self) -> &Stats {
        &self.link.stats
    }

    /// Báo dừng; tiếng tắt dần trong lúc đường chính đóng.
    pub fn close(&self) {
        self.link.stop.store(true, Relaxed);
        self.link.change(|wanted| *wanted = None);
    }

    /// Chờ luồng kết thúc, nhưng không lâu hơn `JOIN_LIMIT`.
    pub fn join(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = Instant::now() + JOIN_LIMIT;
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        } else {
            log("Nghe thử: thiết bị không phản hồi, bỏ qua để dừng đường tiếng");
        }
    }
}

fn link() -> (MonitorTap, Source) {
    // Khoảng 340 ms: đủ che lúc luồng nghe thử bị hoãn mà vẫn cắt được trễ dồn.
    let (tx, rx) = ring_buffer(SAMPLE_RATE as usize / 4);
    let link = Arc::new(Link {
        open: AtomicBool::new(false),
        clock: Arc::default(),
        epoch: Instant::now(),
        source_period_ms: AtomicF32::new(10.0),
        raised_queue: AtomicBool::new(false),
        stats: Stats::default(),
        status: Mutex::default(),
        wanted: Mutex::default(),
        wake: Condvar::new(),
        generation: AtomicU32::new(0),
        stop: AtomicBool::new(false),
    });
    let tap = MonitorTap {
        tx,
        written: 0,
        link,
    };
    (tap, Source { rx, read: 0 })
}

fn run(link: &Link, controls: &Controls, source: Source, wanted_period: Option<u32>) {
    let mut source = Some(source);
    let mut seen = 0;
    while let Some((generation, wanted)) = link.next_request(seen) {
        seen = generation;
        let Some(id) = wanted else {
            link.set_status(MonitorStatus::Off);
            continue;
        };
        link.set_status(MonitorStatus::Opening);
        let result = listen(link, controls, &id, wanted_period, generation, &mut source);
        link.open.store(false, Relaxed);
        match result {
            Ok(()) => {
                log(&format!("Nghe thử: đã đóng. {}", summary(link)));
                // Yêu cầu mới hơn đang chờ thì vòng sau sẽ đặt trạng thái của nó.
                let status = &mut *link.status.lock().unwrap();
                if matches!(status, MonitorStatus::Listening(_)) {
                    *status = MonitorStatus::Off;
                }
            }
            Err(e) => {
                log(&format!(
                    "LỖI nghe thử (đường gửi Discord vẫn chạy): {}. {}",
                    e.for_log(),
                    summary(link)
                ));
                // Người dùng đã đổi ý trong lúc thiết bị cũ hỏng: lỗi đó không còn liên quan.
                if link.generation.load(Relaxed) == generation {
                    link.set_status(MonitorStatus::Error(e));
                }
            }
        }
    }
    link.set_status(MonitorStatus::Off);
}

fn summary(link: &Link) -> String {
    let stats = &link.stats;
    format!(
        "trễ của nhánh ~{:.1} ms (buffer {:.1} + hàng đợi tai nghe {:.1}{}), fill {:.0}/{} mẫu, drift {:+.0} ppm, \
         underrun {}, thiết bị cạn {}, overrun {}, bỏ {} mẫu, biên nhỏ nhất {}",
        stats.monitor_branch_ms(),
        stats.latency().fill,
        stats.latency().render_queue,
        if link.raised_queue.load(Relaxed) {
            ", đã tăng vì tiếng bị ngắt nhiều lần"
        } else {
            ""
        },
        stats.fill.load(),
        stats.target.load(Relaxed),
        stats.drift_ppm.load(),
        stats.underruns.load(Relaxed),
        stats.device_dry.load(Relaxed),
        stats.overruns.load(Relaxed),
        stats.dropped_samples.load(Relaxed),
        stats
            .min_headroom
            .get()
            .map_or("?".to_owned(), |v| v.to_string()),
    )
}

/// Mở thiết bị và phát cho tới khi có yêu cầu khác. Trong vòng lặp không có cấp phát, khóa, I/O hay log.
fn listen(
    link: &Link,
    controls: &Controls,
    id: &str,
    wanted_period: Option<u32>,
    generation: u32,
    source: &mut Option<Source>,
) -> Result<(), Text> {
    let _com = ComGuard::new()?;
    // Thấp hơn lớp "Pro Audio" của đường chính, để nhánh này không bao giờ giành CPU với nó.
    let _priority = ThreadPriority::acquire(w!("Audio"));
    let what = text!(
        "Không mở được tai nghe nghe thử",
        "Could not open the listening device"
    );
    let (client, event, info) = open(id, Direction::Render, wanted_period, &what)?;
    let (channels, buffer_frames) = (info.channels, info.buffer_frames);
    let period_frames = (info.period_ms * SAMPLE_RATE as f32 / 1000.0).ceil() as usize;
    let target = target_frames(link.source_period_ms.load(), info.period_ms, None);
    let stats = &link.stats;
    stats.target.store(target, Relaxed);
    stats.min_headroom.reset();
    // Buffer cạn trong lúc đang đóng là bình thường, không được tính là ngắt tiếng.
    let ignored = Box::new(Stats::default());
    let mut bytes = vec![0u8; buffer_frames as usize * channels * 4];
    let mut mono = vec![0f32; buffer_frames as usize];
    let mut stage = MonitorStage::new(controls);
    log(&format!(
        "Nghe thử: {} | {}, buffer mục tiêu {target} mẫu",
        info.name,
        info.describe()
    ));

    let mut bridge = {
        let mut source = source.take().expect("đã trả lại sau lần mở trước");
        // Mẫu còn sót của lần nghe trước.
        source.read = source
            .read
            .wrapping_add(source.rx.discard(usize::MAX) as u32);
        Bridge::resume(source, link.clock.clone(), target)
    };
    let run = || -> Result<(), WasapiError> {
        let render = client.get_audiorenderclient()?;
        // Nạp đầy im lặng trước khi chạy, theo khuyến nghị của WASAPI. Phần thừa tự cạn dần sau RENDER_SETTLE.
        render.write_to_device(&bytes, None)?;
        client.start_stream()?;
        let position = client.get_audioclock()?;
        let ticks_per_second = position.get_frequency()?.max(1) as f64;
        let (qpc, mut queue) = (Qpc::new(), Average::default());
        let mut mean_padding = Average::default();
        let mut written = u64::from(buffer_frames);
        let started = Instant::now();
        let mut last_write = started;
        let mut limit = QueueLimit::new(info.period_ms, buffer_frames, stats.interruptions());
        link.raised_queue.store(limit.is_raised(), Relaxed);
        let mut closing_since = None;
        // Số mẫu im lặng đã ghi sau khi fade-out xong: đủ một buffer thì đóng không còn click.
        let mut silence = 0;
        link.set_status(MonitorStatus::Listening(info.into()));
        link.open.store(true, Relaxed);
        loop {
            let _ = event.wait_for_event(EVENT_TIMEOUT_MS);
            if closing_since.is_none() && link.generation.load(Relaxed) != generation {
                closing_since = Some(Instant::now());
            }
            if closing_since
                .is_some_and(|t| silence >= buffer_frames as usize || t.elapsed() > CLOSE_LIMIT)
            {
                break;
            }
            let stats = if closing_since.is_some() {
                &*ignored
            } else {
                stats
            };
            // Thiết bị bị rút: lệnh này trả về DEVICE_INVALIDATED dù event không còn được báo.
            let padding = client.get_current_padding()?;
            stats.render_padding.store(mean_padding.add(padding as f32));
            if started.elapsed() > WARM_UP {
                stats.device_dry.fetch_add(u64::from(padding == 0), Relaxed);
                if closing_since.is_none() {
                    limit.watch(stats.interruptions(), Instant::now());
                    link.raised_queue.store(limit.is_raised(), Relaxed);
                }
            }
            if let Ok((ticks, at)) = position.get_position() {
                let played = ticks as f64 / ticks_per_second * f64::from(SAMPLE_RATE);
                let waiting = (written as f64 - played) as f32 - qpc.samples_since(at);
                stats.render_queue.store(queue.add(waiting));
            }
            let settling = started.elapsed() < RENDER_SETTLE;
            let free = if settling {
                buffer_frames.saturating_sub(padding) as usize
            } else {
                limit.free(padding)
            };
            if free == 0 {
                if last_write.elapsed() > STALL_TIMEOUT {
                    return Err(WasapiError::Windows(stalled()));
                }
                continue;
            }
            let n = if !settling && limit.is_steady(padding) {
                bridge.render(
                    &mut mono[..free],
                    padding as usize,
                    period_frames,
                    link.now_us(),
                    stats,
                )
            } else {
                mono[..free].fill(0.0);
                free
            };
            let block = &mut mono[..n];
            let audible = closing_since.is_none() && bridge.is_running();
            stage.process(block, controls, audible);
            if closing_since.is_some() && stage.is_silent() {
                silence += n;
            }
            stats.output_peak.update(block);
            let out = &mut bytes[..n * channels * 4];
            upmix_f32le(block, channels, out);
            if n > 0 {
                render.write_to_device(out, None)?;
                last_write = Instant::now();
            }
            written += n as u64;
            stats.rendered_frames.fetch_add(n as u64, Relaxed);
        }
        client.stop_stream()
    };
    let result = run();
    link.open.store(false, Relaxed);
    *source = Some(bridge.into_source());
    result.map_err(|e| {
        let what = text!(
            "Tai nghe nghe thử bị ngắt",
            "The listening device was interrupted"
        );
        describe_error(&what, &e)
    })
}

/// Thiết bị còn đó nhưng không lấy thêm mẫu nào nữa: xử lý như đã bị rút.
fn stalled() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::Win32::Media::Audio::AUDCLNT_E_DEVICE_INVALIDATED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::drift::RESAMPLER_DELAY;
    use crate::audio::stats::linear_to_db;
    use crate::dsp::chain::{OutputStage, VoiceChain};
    use crate::dsp::settings::{BandKind, DspSettings, VoiceMode};
    use crate::dsp::signals::{frequency, max_step, noise, peak, rms_db, sine, sung, voice};

    fn controls(volume_db: f32) -> Controls {
        let c = Controls::new(&DspSettings::default(), false, false);
        c.set_monitor_db(volume_db);
        c
    }

    #[test]
    fn volumes_up_to_zero_and_fades_never_click_or_amplify() {
        let c = controls(0.0);
        let mut stage = MonitorStage::new(&c);
        let input = sine(300.0, 0.9, 48_000);
        let mut out = input.clone();
        let (on, rest) = out.split_at_mut(24_000);
        stage.process(on, &c, true);
        assert_eq!(on[0], 0.0, "bắt đầu từ im lặng");
        assert!(peak(&on[..480]) < 0.1, "10 ms đầu còn nhỏ");
        assert!(peak(&on[12_000..]) > 0.89, "sau fade-in nghe đủ mức");
        // Kéo âm lượng đột ngột rồi tắt.
        let (quiet, off) = rest.split_at_mut(12_000);
        c.set_monitor_db(-40.0);
        stage.process(quiet, &c, true);
        assert!(peak(&quiet[9_000..]) < 0.0091);
        c.set_monitor_db(0.0);
        stage.process(off, &c, false);
        assert!(stage.is_silent() && off[2_400..].iter().all(|v| *v == 0.0));
        assert!(
            max_step(&out) < max_step(&input) * 1.1,
            "{}",
            max_step(&out)
        );
        assert!(peak(&out) <= peak(&input), "không bao giờ to hơn nguồn");
    }

    #[test]
    fn odd_values_become_safe_levels_not_noise() {
        let default = 0.5 * db_to_linear(-12.0) * 1.0001;
        for (volume, limit) in [
            (f32::NAN, default),
            (f32::NEG_INFINITY, default),
            (f32::INFINITY, default),
            (60.0, db_to_linear(-1.0) * 1.0001),
        ] {
            let c = controls(volume);
            let mut stage = MonitorStage::new(&c);
            let mut block = vec![0.5; 9_600];
            block[7_000] = f32::NAN;
            block[7_001] = f32::INFINITY;
            stage.process(&mut block, &c, true);
            assert!(
                block.iter().all(|v| v.is_finite() && v.abs() <= limit),
                "{volume}"
            );
        }
    }

    /// `MonitorStage` của bản 0.4.0, nguyên công thức.
    struct Before {
        loudness: Loudness,
        volume: Smoothed,
        fade: f32,
    }

    impl Before {
        fn process(&mut self, block: &mut [f32], c: &Controls, audible: bool) {
            let ms = if audible { 100.0 } else { -25.0 };
            let step = 1000.0 / (ms * SAMPLE_RATE as f32);
            let volume = db_to_linear(c.monitor_db().min(0.0));
            self.loudness.process(block, c);
            for x in block {
                *x = (*x * self.volume.next(volume) * self.fade).clamp(-1.0, 1.0);
                self.fade = (self.fade + step).clamp(0.0, 1.0);
            }
        }
    }

    /// Từ 0 dB trở xuống: giống 0.4.0 từng mẫu, kể cả lúc limiter làm việc, lúc kéo thanh, fade-in và fade-out.
    #[test]
    fn up_to_zero_every_sample_is_what_0_4_0_played() {
        for output_gain_db in [-3.0, 0.0, 12.0] {
            let c = controls(0.0);
            let mut s = DspSettings::default();
            s.output_gain_db = output_gain_db;
            c.params.store(&s);
            let mut now = MonitorStage::new(&c);
            let mut before = Before {
                loudness: Loudness::new(&c),
                volume: Smoothed::new(1.0, 15.0),
                fade: 0.0,
            };
            let mut a = voice(0.8, 96_000);
            let mut b = a.clone();
            let levels = [0.0, -12.0, -0.5, -40.0, 0.0];
            for (i, (a, b)) in a.chunks_mut(441).zip(b.chunks_mut(441)).enumerate() {
                c.set_monitor_db(levels[i / 40 % levels.len()]);
                let audible = !(150..170).contains(&i);
                now.process(a, &c, audible);
                before.process(b, &c, audible);
            }
            assert!(peak(&a) > 0.3);
            assert_eq!(a, b, "Output gain {output_gain_db}");
        }
    }

    /// Tiếng ra khi âm lượng đã đứng yên ở `volume_db`, bỏ nửa giây đầu.
    fn settled(input: &[f32], volume_db: f32, settings: &DspSettings) -> Vec<f32> {
        let c = controls(volume_db);
        c.params.store(settings);
        let mut out = input.to_vec();
        let mut stage = MonitorStage::new(&c);
        for part in out.chunks_mut(480) {
            stage.process(part, &c, true);
        }
        out.split_off(24_000)
    }

    #[test]
    fn boost_adds_exactly_that_many_db_below_the_ceiling() {
        // Mức gần với giọng đã đo trên máy thật: đỉnh khoảng -29 dBFS sau Output gain.
        let input = voice(0.05, 96_000);
        let s = DspSettings::default();
        let zero = settled(&input, 0.0, &s);
        for db in [6.0, 12.0] {
            let louder = settled(&input, db, &s);
            let rms = rms_db(&louder) - rms_db(&zero);
            let top = linear_to_db(peak(&louder)) - linear_to_db(peak(&zero));
            println!("+{db}: RMS {rms:+.3} dB, đỉnh {top:+.3} dB");
            assert!((rms - db).abs() < 0.01 && (top - db).abs() < 0.01);
            // Đúng cùng mẫu, chỉ to hơn: phần tăng không thêm độ trễ và không đổi dạng tiếng.
            let gain = db_to_linear(db);
            for (a, b) in louder.iter().zip(&zero) {
                assert!((a - b * gain).abs() < 1e-5);
            }
        }
    }

    /// Giọng to cộng nhiễu, đẩy thêm 12 dB: limiter giữ đỉnh ở trần đang đặt. Trần thấp hơn 1.0 nên lưới chặn cứng
    /// không bao giờ phải làm việc.
    #[test]
    fn boost_on_loud_sound_is_held_by_the_limiter() {
        let mut input = voice(0.8, 96_000);
        for (x, n) in input.iter_mut().zip(noise(0.05, 96_000)) {
            *x += n;
        }
        for ceiling_db in [-1.0, -6.0] {
            for output_gain_db in [-3.0, 12.0] {
                let mut s = DspSettings::default();
                (s.limiter.ceiling_db, s.output_gain_db) = (ceiling_db, output_gain_db);
                let out = settled(&input, 12.0, &s);
                let top = linear_to_db(peak(&out));
                println!("trần {ceiling_db}, Output gain {output_gain_db}: đỉnh {top:.3} dBFS");
                assert!(top <= ceiling_db + 0.001 && top > ceiling_db - 0.5, "{top}");
            }
        }
    }

    /// Phần không phải tần số gốc của một sin, so với cả tiếng.
    fn distortion(x: &[f32], freq: f64) -> f64 {
        let (mut re, mut im, mut total) = (0.0, 0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let (w, v) = (
                std::f64::consts::TAU * freq * i as f64 / 48_000.0,
                f64::from(*v),
            );
            re += v * w.cos();
            im += v * w.sin();
            total += v * v;
        }
        let fundamental = 2.0 * (re * re + im * im) / x.len() as f64;
        ((total - fundamental).max(0.0) / total).sqrt()
    }

    /// Sin 150 Hz ở -4 dBFS với +12 dB, tức vượt trần 9 dB.
    #[test]
    fn boost_does_not_sound_like_clipping() {
        let input = sine(150.0, db_to_linear(-4.0), 96_000);
        let out = settled(&input, 12.0, &DspSettings::default());
        let clipped: Vec<f32> = input[24_000..]
            .iter()
            .map(|v| (v * db_to_linear(12.0)).clamp(-1.0, 1.0))
            .collect();
        let (limited, clipped) = (distortion(&out, 150.0), distortion(&clipped, 150.0));
        println!(
            "méo: limiter {:.2}%, chặn cứng {:.1}%",
            limited * 100.0,
            clipped * 100.0
        );
        assert!(limited < 0.03 && clipped > 0.15);
    }

    /// Kéo thanh khi đang nói: -12 -> 0 -> +6 -> +12 -> 0 -> -12, mỗi khung hình của UI một nấc nhỏ.
    #[test]
    fn dragging_through_zero_is_smooth() {
        const STOPS: [f32; 6] = [-12.0, 0.0, 6.0, 12.0, 0.0, -12.0];
        const PER_LEG: usize = 30;
        const REST: usize = 60;
        let c = controls(STOPS[0]);
        let mut stage = MonitorStage::new(&c);
        // +12 dB của 0,2 vẫn dưới trần, nên mức ra tính trước được ở mọi lúc.
        let input = sine(300.0, 0.2, 480 * (20 + 5 * (PER_LEG + REST)));
        let mut out = input.clone();
        let mut blocks = out.chunks_mut(480);
        for block in blocks.by_ref().take(20) {
            stage.process(block, &c, true);
        }
        let mut last = 0.0;
        for leg in STOPS.windows(2) {
            for i in 1..=PER_LEG {
                let t = i as f32 / PER_LEG as f32;
                c.set_monitor_db(leg[0] + (leg[1] - leg[0]) * t);
                stage.process(blocks.next().unwrap(), &c, true);
            }
            for block in blocks.by_ref().take(REST) {
                stage.process(block, &c, true);
                last = rms_db(block);
            }
            let expected = rms_db(&input) + leg[1];
            assert!((last - expected).abs() < 0.05, "dừng ở {}: {last}", leg[1]);
        }
        // Sin 300 Hz ở mức to nhất đã có bước này; click là một bước lớn hơn hẳn.
        let loudest = max_step(&input) * db_to_linear(12.0);
        assert!(max_step(&out) < loudest * 1.02, "{}", max_step(&out));
        // Bước ở từng chỗ không vượt quá bước của sin có biên độ tại chỗ đó, nên không có click nhỏ bị che ở đoạn to.
        for part in out[4_800..].windows(480).step_by(240) {
            let allowed = peak(part) * std::f32::consts::TAU * 300.0 / 48_000.0;
            assert!(max_step(part) < allowed * 1.05);
        }
    }

    /// Nhảy thẳng +12 -> 0 dB trên giọng to: limiter đang giảm sâu phải nhả ra. Đo xem có nuốt chữ không.
    #[test]
    fn leaving_a_loud_boost_does_not_swallow_words() {
        let c = controls(12.0);
        let mut stage = MonitorStage::new(&c);
        let mut out = sine(300.0, db_to_linear(-4.0), 96_000);
        let (loud, rest) = out.split_at_mut(48_000);
        loud.chunks_mut(480)
            .for_each(|b| stage.process(b, &c, true));
        c.set_monitor_db(0.0);
        rest.chunks_mut(480)
            .for_each(|b| stage.process(b, &c, true));
        let steady = rms_db(&rest[36_000..]);
        assert!((steady - (-4.0 - 3.01)).abs() < 0.05, "{steady}");
        let levels: Vec<f32> = rest.chunks(480).map(|b| rms_db(b) - steady).collect();
        let deepest = levels.iter().copied().fold(0.0, f32::min);
        let quiet = levels.iter().filter(|db| **db < -1.0).count() * 10;
        println!("hụt sâu nhất {deepest:.2} dB, dưới -1 dB trong {quiet} ms");
        assert!(deepest > -0.7 && quiet == 0);
        assert!(max_step(rest) < db_to_linear(-1.0) * 0.0393 * 1.05);
    }

    /// Chu kỳ của một thiết bị phát ảo: mỗi `period` mẫu nó lấy `period` mẫu khỏi buffer dài `buffer`.
    #[derive(Clone, Copy, Debug)]
    struct Device {
        period: usize,
        buffer: usize,
        ppm: f64,
    }

    const DAC: Device = Device {
        period: 480,
        buffer: 1056,
        ppm: 0.0,
    };

    /// Nhịp đánh thức và giao hàng xấu tới đâu, µs.
    #[derive(Clone, Copy, Debug, Default)]
    struct Timing {
        /// Lệch pha giữa micro và thiết bị phát.
        phase: f64,
        /// Mỗi gói micro và mỗi lần thức dậy trễ ngẫu nhiên 0..chừng này.
        jitter: f64,
        /// Cứ mỗi giây có một gói micro trễ hẳn chừng này.
        late_packet: f64,
    }

    #[derive(Default)]
    struct Relayed {
        out: Vec<f32>,
        stats: Stats,
        /// Số lần thiết bị lấy mà không đủ mẫu.
        dry: u32,
        /// (trễ thật, trễ theo công thức) của các mẫu ra, ms, không kể phần trước điểm rẽ.
        delays: Vec<(f64, f64)>,
        raised: bool,
    }

    /// Nhánh nghe thử với ring, bộ bù drift và giới hạn hàng đợi thật; chỉ thiết bị và đồng hồ là ảo.
    /// `source(i)` là mẫu micro thứ `i`.
    fn relay(
        device: Device,
        timing: Timing,
        packet: usize,
        seconds: f64,
        source: impl Fn(u64) -> f32,
    ) -> Relayed {
        let Device {
            period,
            buffer,
            ppm,
        } = device;
        let (mut tap, reader) = link();
        tap.link.open.store(true, Relaxed);
        let clock = tap.link.clock.clone();
        let period_ms = period as f32 / 48.0;
        let target = target_frames(packet as f32 / 48.0, period_ms, None);
        let mut bridge = Bridge::resume(reader, clock.clone(), target);
        let mut limit = QueueLimit::new(period_ms, buffer as u32, 0);
        let mut r = Relayed::default();
        let mut random = 1u32;
        let mut jitter = || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(random >> 8) / f64::from(1 << 24) * timing.jitter
        };
        let packet_us = packet as f64 / 0.048;
        let tick_us = period as f64 / 0.048 / (1.0 + ppm * 1e-6);
        let first_tick = 50_000.0 + timing.phase;
        let (mut packets, mut ticks) = (0u64, 0u64);
        let (mut packet_at, mut wake_at) = (packet_us, first_tick);
        let mut queued = buffer;
        let mut pulled = false;
        let mut scratch = vec![0.0; buffer];
        while wake_at < seconds * 1e6 {
            let tick = first_tick + ticks as f64 * tick_us;
            if !pulled && tick <= packet_at.min(wake_at) {
                r.dry += u32::from(queued < period);
                queued = queued.saturating_sub(period);
                pulled = true;
            } else if packet_at <= wake_at {
                let from = packets * packet as u64;
                let block: Vec<f32> = (from..from + packet as u64).map(&source).collect();
                let n = tap.tx.push_slice(&block);
                tap.written = tap.written.wrapping_add(n as u32);
                clock.publish(tap.written, packet_at as u64 as u32);
                packets += 1;
                let late = if packets % 100 == 0 {
                    timing.late_packet
                } else {
                    jitter()
                };
                packet_at = (packets + 1) as f64 * packet_us + late;
            } else {
                limit.watch(r.stats.interruptions(), Instant::now());
                let free = limit.free(queued as u32);
                let n = if limit.is_steady(queued as u32) {
                    let now = wake_at as u64 as u32;
                    bridge.render(&mut scratch[..free], queued, period, now, &r.stats)
                } else {
                    scratch[..free].fill(0.0);
                    free
                };
                // Đồng hồ phát chạy liên tục: chu kỳ vừa lấy đang được phát dần.
                let waiting = queued as f64 + period as f64 - (wake_at - tick) * 0.048;
                if bridge.is_running() && n > 0 {
                    let plays = wake_at + waiting / 0.048;
                    // `source` là đường dốc trong test đo trễ, nên giá trị cho biết đó là mẫu nào.
                    let index = f64::from(scratch[0]) * RAMP;
                    let captured = (index + 1.0) / 0.048;
                    let fill = f64::from(r.stats.fill.load());
                    let formula = fill + RESAMPLER_DELAY as f64 + waiting;
                    r.delays.push(((plays - captured) / 1000.0, formula / 48.0));
                }
                r.out.extend_from_slice(&scratch[..n]);
                queued += n;
                ticks += 1;
                pulled = false;
                wake_at = first_tick + ticks as f64 * tick_us + jitter();
            }
        }
        r.raised = limit.is_raised();
        r
    }

    /// Một mẫu của đường dốc cao thêm bao nhiêu phần.
    const RAMP: f64 = 1_048_576.0;

    fn tone(i: u64) -> f32 {
        (0.5 * (std::f64::consts::TAU * i as f64 / 48.0).sin()) as f32
    }
    /// Bước lớn nhất giữa hai mẫu của `tone`.
    const TONE_STEP: f32 = 0.5 * 0.131;

    #[test]
    fn headphones_with_another_clock_and_period_stay_continuous() {
        let devices = [(480, 1056), (441, 1323), (240, 528), (144, 316)];
        std::thread::scope(|scope| {
            for (period, buffer) in devices {
                for ppm in [-300.0, 300.0] {
                    scope.spawn(move || {
                        let device = Device {
                            period,
                            buffer,
                            ppm,
                        };
                        let timing = Timing {
                            jitter: 2_000.0,
                            ..Timing::default()
                        };
                        // 300 ppm quét hết mọi pha giữa hai thiết bị trong 33 giây.
                        let r = relay(device, timing, 480, 300.0, tone);
                        assert_eq!(r.dry, 0, "{device:?}");
                        assert_eq!(r.stats.interruptions(), 0, "{device:?}");
                        assert_eq!(r.stats.overruns.load(Relaxed), 0, "{device:?}");
                        let step = max_step(&r.out[48_000..]);
                        assert!(step < TONE_STEP * 1.05, "{device:?}: gián đoạn {step}");
                    });
                }
            }
        });
    }

    /// Đứng yên ở từng pha, mỗi giây một gói micro trễ 5 ms ngoài jitter thường.
    #[test]
    fn every_clock_phase_survives_a_late_packet() {
        for phase in (0..10_000).step_by(250) {
            let timing = Timing {
                phase: f64::from(phase),
                jitter: 500.0,
                late_packet: 5_000.0,
            };
            let r = relay(DAC, timing, 480, 20.0, tone);
            assert_eq!((r.dry, r.stats.interruptions()), (0, 0), "pha {phase} µs");
            let step = max_step(&r.out[9_600..]);
            assert!(step < TONE_STEP * 1.05, "pha {phase} µs: {step}");
            assert!(!r.raised);
        }
    }

    /// Trễ quá mức chịu được thì tiếng ngắt êm, và nhánh tự giữ nhiều mẫu hơn để không ngắt nữa.
    #[test]
    fn repeated_dropouts_make_the_queue_longer_until_they_stop() {
        let timing = Timing {
            phase: 9_000.0,
            jitter: 200.0,
            late_packet: 11_000.0,
        };
        let r = relay(DAC, timing, 480, 60.0, tone);
        assert!(r.raised);
        let total = r.stats.interruptions();
        assert!((3..8).contains(&total), "ngắt {total} lần rồi phải hết");
        assert!(max_step(&r.out) < TONE_STEP * 1.5, "không click khi ngắt");
    }

    /// Công thức độ trễ phải bằng thời gian thật từ lúc mẫu rời micro tới lúc nó được phát.
    #[test]
    fn latency_formula_matches_what_each_sample_really_waited() {
        for phase in [0.0, 3_000.0, 7_500.0] {
            let timing = Timing {
                phase,
                ..Timing::default()
            };
            let r = relay(DAC, timing, 480, 20.0, |i| (i as f64 / RAMP) as f32);
            let tail = &r.delays[r.delays.len() / 2..];
            let mean =
                |f: fn(&(f64, f64)) -> f64| tail.iter().map(f).sum::<f64>() / tail.len() as f64;
            let (real, formula) = (mean(|d| d.0), mean(|d| d.1));
            assert!(
                (real - formula).abs() < 0.15,
                "pha {phase}: thật {real:.2}, công thức {formula:.2}"
            );
            // 23 ms buffer + 3 ms dư + chu kỳ đang phát, không còn cả buffer đầy.
            assert!((36.0..36.8).contains(&real), "pha {phase}: {real:.2} ms");
        }
    }

    /// Hai đường thật nối từ cùng một micro: DSP, điểm rẽ, hai ring, hai bộ bù drift, hai tầng ra.
    struct Duplex {
        controls: Controls,
        chain: VoiceChain,
        stats: Stats,
        main: (Producer, Bridge, Arc<WriteClock>, u32, OutputStage),
        tap: MonitorTap,
        monitor: (Bridge, MonitorStage),
        sent: Vec<f32>,
        heard: Vec<f32>,
        /// (gốc, đã xử lý) mà Ghi A/B và ghi thử nhận.
        recorded: Vec<(f32, f32)>,
        packets: u32,
    }

    impl Duplex {
        fn new(settings: &DspSettings, listening: bool) -> Self {
            let controls = Controls::new(settings, false, false);
            controls.set_monitor_db(0.0);
            let (tx, rx) = ring_buffer(12_000);
            let clock = Arc::new(WriteClock::default());
            let main = Bridge::new(rx, clock.clone(), target_frames(10.0, 5.0, None));
            let (tap, source) = link();
            tap.link.open.store(listening, Relaxed);
            let target = target_frames(10.0, 10.0, None);
            let monitor = Bridge::resume(source, tap.link.clock.clone(), target);
            Self {
                chain: VoiceChain::new(&controls),
                stats: Stats::default(),
                main: (tx, main, clock, 0, OutputStage::new(&controls)),
                monitor: (monitor, MonitorStage::new(&controls)),
                controls,
                tap,
                sent: Vec::new(),
                heard: Vec::new(),
                recorded: Vec::new(),
                packets: 0,
            }
        }

        /// Mỗi gói 10 ms: đầu ra chính thức dậy hai lần, tai nghe một lần.
        fn run(&mut self, input: &[f32]) {
            for packet in input.as_chunks::<480>().0 {
                let now = self.packets * 10_000;
                self.packets += 1;
                let mut block = *packet;
                let c = &self.controls;
                let recorded = &mut self.recorded;
                self.chain.process(&mut block, c, &self.stats, |dry, wet| {
                    recorded.extend(dry.iter().copied().zip(wet.iter().copied()));
                });
                let (tx, bridge, clock, written, stage) = &mut self.main;
                *written += tx.push_slice(&block) as u32;
                clock.publish(*written, now);
                // `push` lấy giờ thật; ở đây thay bằng giờ của mô phỏng.
                self.tap.push(&block);
                self.tap.link.clock.publish(self.tap.written, now);
                for wake in [1_000, 6_000] {
                    let mut out = [0.0; 240];
                    bridge.render(&mut out, 288, 240, now + wake, &self.stats);
                    stage.process(&mut out, c);
                    self.sent.extend(out);
                }
                if self.tap.link.open.load(Relaxed) {
                    let mut out = [0.0; 480];
                    let (bridge, stage) = &mut self.monitor;
                    let stats = Stats::default();
                    bridge.render(&mut out, 144, 480, now + 4_000, &stats);
                    stage.process(&mut out, c, bridge.is_running());
                    self.heard.extend(out);
                }
            }
        }
    }

    /// Chỉ còn EQ, Output gain và limiter, để tiếng ra tính trước được.
    fn plain() -> DspSettings {
        let mut s = DspSettings::default();
        s.denoise.enabled = false;
        s.gate.enabled = false;
        s.compressor.enabled = false;
        s.high_pass.enabled = false;
        s
    }

    #[test]
    fn listening_never_changes_a_single_sent_sample() {
        let mut s = DspSettings::default();
        s.output_gain_db = 9.0;
        let input = voice(0.5, 96_000);
        let run = |listening, volume| {
            let mut d = Duplex::new(&s, listening);
            d.controls.set_monitor_db(volume);
            d.run(&input);
            (d.sent, d.heard, d.recorded)
        };
        let (alone, silent, recorded) = run(false, 0.0);
        assert!(peak(&alone) > 0.5 && silent.is_empty());
        let mut heard = Vec::new();
        for volume in [-20.0, 0.0, 6.0, 12.0] {
            let (sent, ears, tapped) = run(true, volume);
            assert_eq!(alone, sent, "nghe ở {volume} dB không đổi tiếng gửi đi");
            assert_eq!(recorded, tapped, "nghe ở {volume} dB không đổi bản ghi");
            assert!(peak(&ears) <= db_to_linear(-1.0) * 1.0001);
            heard.push(rms_db(&ears[24_000..]));
        }
        let change = heard[1] - heard[0];
        assert!((change - 20.0).abs() < 0.05, "{change}");
        // Tiếng này đã chạm trần sẵn, nên phần tăng phần lớn bị limiter giữ lại.
        assert!(heard[3] > heard[2] && heard[2] > heard[1], "{heard:?}");
    }

    #[test]
    fn headphones_hear_the_level_that_is_sent() {
        let mut s = plain();
        s.output_gain_db = 9.0; // Đủ để limiter phải làm việc.
        let mut d = Duplex::new(&s, true);
        d.run(&sine(300.0, 0.6, 96_000));
        let (sent, heard) = (&d.sent[48_000..], &d.heard[48_000..]);
        assert!((rms_db(sent) - rms_db(heard)).abs() < 0.05);
        assert!(
            rms_db(heard) > rms_db(&sine(300.0, 0.6, 48_000)) + 2.0,
            "có Output gain"
        );
        for out in [sent, heard] {
            assert!(peak(out) <= db_to_linear(-1.0) * 1.0001, "{}", peak(out));
        }
    }

    #[test]
    fn mute_silences_discord_but_not_the_headphones() {
        for volume in [0.0, 12.0] {
            let mut d = Duplex::new(&plain(), true);
            d.controls.set_monitor_db(volume);
            d.monitor.1 = MonitorStage::new(&d.controls);
            let input = sine(300.0, 0.2, 48_000);
            d.run(&input);
            d.controls.muted.store(true, Relaxed);
            d.run(&input);
            assert!(
                d.sent[60_000..].iter().all(|v| *v == 0.0),
                "không mẫu nào lọt"
            );
            let gain = db_to_linear(volume);
            assert!(peak(&d.heard[60_000..]) > 0.195 * gain);
            assert!(
                max_step(&d.heard) < max_step(&input) * gain * 1.05,
                "tai nghe không giật khi Mute"
            );
        }
    }

    /// Nghe ở mức tăng: B là giọng đã đổi, A là giọng gốc.
    #[test]
    fn a_boosted_monitor_still_plays_the_changed_voice_and_the_original() {
        let mut s = DspSettings::default();
        (s.voice.enabled, s.voice.mode) = (true, VoiceMode::Female);
        let input = sung(0.1, 480 * 200, |_| 130.0);
        let mut d = Duplex::new(&s, true);
        d.controls.set_monitor_db(12.0);
        d.run(&input);
        let end = d.heard.len();
        let changed = frequency(&d.heard[end - 9_600..end - 4_800]).unwrap();
        let semitones = 12.0 * (changed / 130.0).log2();
        assert!((semitones - 5.0).abs() < 0.2, "{semitones}");
        d.controls.bypass.store(true, Relaxed);
        d.run(&input);
        let end = d.heard.len();
        let original = frequency(&d.heard[end - 9_600..end - 4_800]).unwrap();
        assert!((original - 130.0).abs() < 1.0, "{original}");
    }

    #[test]
    fn ab_reaches_the_headphones() {
        let mut s = plain();
        s.eq.tone.presence = 100.0;
        s.eq.enabled = true;
        let input = sine(4000.0, 0.05, 48_000);
        let mut d = Duplex::new(&s, true);
        d.run(&input);
        let processed = rms_db(&d.heard[24_000..]);
        d.controls.bypass.store(true, Relaxed);
        d.run(&input);
        let original = rms_db(&d.heard[72_000..]);
        assert!((original - rms_db(&input)).abs() < 0.1, "A là tiếng gốc");
        assert!(processed > original + 3.0, "{original} -> {processed}");
    }

    /// Mọi nút có thể kéo trong lúc nghe. Sin 300 Hz ở đúng trần có bước 0,035; click là một bước lớn hơn hẳn.
    /// Riêng việc tắt một lần cả mười band +12 dB thì chính đường gửi đi cũng có bước lớn (bộ lọc EQ đổi hệ số);
    /// ở đó chỉ đòi tai nghe không tệ hơn.
    #[test]
    fn moving_every_control_neither_clicks_nor_exceeds_the_ceiling() {
        let input: Vec<f32> = (0..24_000)
            .map(|i| 0.1 * (std::f32::consts::TAU * (i % 160) as f32 / 160.0).sin())
            .collect();
        let mut loud = plain();
        loud.output_gain_db = 12.0;
        let mut quiet = plain();
        quiet.output_gain_db = -12.0;
        let mut boosted = plain();
        let mut bands = boosted.eq.bands();
        for band in &mut bands {
            (band.enabled, band.kind, band.gain_db, band.q) = (true, BandKind::Peaking, 12.0, 0.5);
        }
        boosted.eq.enabled = true;
        boosted.eq.edit_bands(bands);
        let mut denoised = boosted;
        denoised.denoise.enabled = true;
        let mut d = Duplex::new(&plain(), true);
        let steps: [(&str, &DspSettings, bool, f32); 14] = [
            ("đầu", &plain(), false, 0.0),
            ("Output gain +12", &loud, false, 0.0),
            ("Output gain -12", &quiet, false, 0.0),
            ("EQ cực đoan", &boosted, false, 0.0),
            ("sang A", &boosted, true, 0.0),
            ("về B", &boosted, false, 0.0),
            ("bật khử noise", &denoised, false, 0.0),
            ("về phẳng", &plain(), false, 0.0),
            ("âm lượng -40", &plain(), false, -40.0),
            ("âm lượng 0", &plain(), false, 0.0),
            ("âm lượng +12", &plain(), false, 12.0),
            ("+12 và Output gain +12", &loud, false, 12.0),
            ("+12, sang A", &loud, true, 12.0),
            ("về 0", &plain(), false, 0.0),
        ];
        let (mut sent_at, mut heard_at) = (0, 0);
        for (name, settings, bypass, volume) in steps {
            d.controls.params.store(settings);
            d.controls.bypass.store(bypass, Relaxed);
            d.controls.set_monitor_db(volume);
            d.run(&input);
            let (sent, heard) = (&d.sent[sent_at..], &d.heard[heard_at..]);
            println!(
                "{name}: bước gửi đi {:.3}, tai nghe {:.3}; đỉnh {:.3}, {:.3}",
                max_step(sent),
                max_step(heard),
                peak(sent),
                peak(heard)
            );
            assert!(
                peak(heard) <= db_to_linear(-1.0) * 1.0001,
                "{name}: vượt trần"
            );
            let allowed = (max_step(sent) * 1.05).max(0.07);
            assert!(
                max_step(heard) < allowed,
                "{name}: click {}",
                max_step(heard)
            );
            (sent_at, heard_at) = (d.sent.len() - 1, d.heard.len() - 1);
        }
    }

    #[test]
    fn mono_reaches_both_ears_and_only_them() {
        let read = |bytes: &[u8]| -> Vec<f32> {
            let parts = bytes.as_chunks::<4>().0.iter();
            parts.map(|b| f32::from_le_bytes(*b)).collect()
        };
        for channels in [1usize, 2, 6, 8] {
            let mut bytes = vec![0xffu8; 2 * channels * 4];
            upmix_f32le(&[0.25, -0.5], channels, &mut bytes);
            for (frame, value) in read(&bytes).chunks(channels).zip([0.25, -0.5]) {
                for (ch, v) in frame.iter().enumerate() {
                    assert_eq!(*v, if ch < 2 { value } else { 0.0 }, "{channels} kênh");
                }
            }
        }
    }

    /// Không ai đọc ring: đường chính vẫn đẩy tiếp ngay, chỉ mẫu nghe thử bị bỏ.
    #[test]
    fn a_stuck_headphone_never_blocks_the_main_path() {
        let (mut tap, mut source) = link();
        let block = [0.3; 480];
        tap.push(&block);
        assert!(source.rx.is_empty(), "đang tắt thì không chép gì");
        tap.link.open.store(true, Relaxed);
        let started = Instant::now();
        for _ in 0..10_000 {
            tap.push(&block);
        }
        let each = started.elapsed() / 10_000;
        assert!(each < Duration::from_micros(200), "{each:?} mỗi block");
        assert!(tap.link.stats.overruns.load(Relaxed) > 9_000);
        // Ring dùng lại được ngay, và số đếm vẫn khớp nên mức buffer không sai.
        source.read += source.rx.discard(usize::MAX) as u32;
        assert_eq!(source.read, tap.written);
    }

    fn wait_for(monitor: &Monitor, what: impl Fn(&MonitorStatus) -> bool) -> MonitorStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let status = monitor.status();
            if what(&status) {
                return status;
            }
            assert!(Instant::now() < deadline, "kẹt ở {status:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_missing_device_reports_its_own_error_and_can_be_retried() {
        let (mut monitor, mut tap) = Monitor::new(Arc::new(controls(-12.0)), None);
        assert!(matches!(monitor.status(), MonitorStatus::Off));
        for _ in 0..2 {
            monitor.set(Some("{0.0.0.00000000}.{khong-co}".into()));
            let status = wait_for(&monitor, |s| !matches!(s, MonitorStatus::Opening));
            let MonitorStatus::Error(e) = status else {
                panic!("{status:?}");
            };
            assert!(e.as_str().contains("Không mở được tai nghe"), "{e}");
            tap.push(&[0.1; 480]);
            assert_eq!(tap.written, 0, "thiết bị hỏng thì không chép gì");
        }
        monitor.set(None);
        wait_for(&monitor, |s| matches!(s, MonitorStatus::Off));
        monitor.close();
        monitor.join();
    }

    #[test]
    fn a_hung_driver_cannot_hold_the_stop_button() {
        let link = link().0.link;
        let release = Arc::new(AtomicBool::new(false));
        let r = release.clone();
        let thread = spawn("treo", move || {
            while !r.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let mut monitor = Monitor {
            link,
            thread: Some(thread),
        };
        let started = Instant::now();
        monitor.close();
        monitor.join();
        assert!(started.elapsed() < JOIN_LIMIT * 2);
        release.store(true, Relaxed);
    }
}
