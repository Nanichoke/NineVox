//! Đường tiếng: luồng capture -> ring buffer -> luồng render, dưới một luồng giám sát.
//!
//! ```text
//! capture (MMCSS)                            render (MMCSS)
//! WASAPI -> downmix -> VoiceChain -> ring -> Bridge (drift) -> OutputStage -> upmix -> WASAPI
//!                                 \                                       \-> ring ghi thử -> recorder
//!                                  \-> ring nghe thử -> `monitor`
//! WASAPI -> ring soundtest -> recorder (khi đang ghi soundtest, trước downmix)
//! ```
//!
//! Trong vòng lặp thời gian thực của hai luồng âm thanh không có cấp phát, khóa, I/O hay log.
//! Lỗi chỉ được đóng gói thành chuỗi sau khi đã thoát vòng lặp.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wasapi::{
    AudioClient, AudioClientProperties, DeviceEnumerator, Direction, Handle, SampleType,
    StreamMode, StreamOption, TimingMode, WasapiError, WaveFormat,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW,
};
use windows::core::{PCWSTR, w};

use super::bridge::Bridge;
use super::devices::{ComGuard, describe_error};
use super::drift::WriteClock;
use super::latency::{GlitchMonitor, LatencyMode, PeriodRange, choose_period, target_frames};
use super::monitor::{Monitor, MonitorHandle, MonitorStatus, MonitorTap};
use super::raw_capture::RawCapture;
use super::ring_buffer::{Consumer, Producer, ring_buffer};
use super::signal::{decode_f32le, downmix_f32le, upmix_f32le};
use super::stats::{Controls, SAMPLE_RATE, Stats, db_to_linear};
use crate::dsp::chain::{OutputStage, VoiceChain};
use crate::dsp::settings::{DspSettings, ParamReader};
use crate::dsp::{FRAME, Frame};
use crate::i18n::{Text, text, tf};
use crate::logging::log;
use crate::recording::{self, RecordKind, RecordStatus};
use crate::soundtest;

pub(super) const EVENT_TIMEOUT_MS: u32 = 100;
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// Không có dữ liệu trong khoảng này thì coi như stream đã chết.
pub(super) const STALL_TIMEOUT: Duration = Duration::from_secs(2);
const LOG_INTERVAL: Duration = Duration::from_secs(10);
/// Phát im lặng trong lúc đầu ra mới mở. Driver rút nhanh hơn thời gian thật để nạp hàng đợi của
/// nó, đủ làm cạn buffer nếu nối tiếng ngay.
pub(super) const RENDER_SETTLE: Duration = Duration::from_millis(100);
/// Bỏ qua số liệu cực trị trong lúc stream vừa mở, khi nhịp của thiết bị chưa ổn định.
pub(super) const WARM_UP: Duration = Duration::from_secs(1);

#[derive(Clone, Debug)]
pub struct StreamInfo {
    pub name: String,
    pub device_rate: u32,
    pub channels: usize,
    /// Chu kỳ thật của stream sau khi mở.
    pub period_ms: f32,
    pub buffer_frames: u32,
    pub path: StreamPath,
    /// Chu kỳ mặc định và tối thiểu theo `GetDevicePeriod`. Mức tối thiểu chỉ dùng được ở
    /// exclusive mode; ghi lại để chẩn đoán.
    pub device_period_ms: (f32, f32),
    /// Khoảng chu kỳ shared mode theo `IAudioClient3`, nếu thiết bị hỗ trợ.
    pub engine_range: Option<PeriodRange>,
    /// `GetStreamLatency`; shared mode thường trả về 0.
    pub stream_latency_ms: f32,
}

/// Đường WASAPI đã chọn. Luôn là shared mode, không bao giờ chiếm độc quyền thiết bị.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamPath {
    /// `IAudioClient3` với chu kỳ ngắn hơn mặc định.
    LowLatency,
    /// Shared mode mặc định, kèm lý do nếu đã muốn chu kỳ ngắn hơn mà không được.
    Default(Option<Text>),
}

impl StreamInfo {
    pub fn describe(&self) -> String {
        let convert = if self.device_rate == SAMPLE_RATE {
            String::new()
        } else {
            tf!(
                " (Windows đổi từ {} Hz)",
                " (converted by Windows from {} Hz)",
                self.device_rate
            )
        };
        let path = match &self.path {
            StreamPath::LowLatency => "IAudioClient3",
            StreamPath::Default(_) => "shared",
        };
        tf!(
            "48 kHz float32{convert}, {} kênh, {path}, chu kỳ {:.2} ms, buffer {}",
            "48 kHz float32{convert}, {} channels, {path}, period {:.2} ms, buffer {}",
            self.channels,
            self.period_ms,
            self.buffer_frames
        )
    }

    /// Chi tiết để chẩn đoán độ trễ.
    pub fn describe_timing(&self) -> String {
        let range = self.engine_range.map_or_else(
            || tf!("không hỗ trợ IAudioClient3", "IAudioClient3 not supported"),
            |r| {
                tf!(
                    "engine mặc định {}, bội số {}, {}..{} mẫu",
                    "engine default {}, multiple of {}, {}..{} samples",
                    r.default,
                    r.fundamental,
                    r.min,
                    r.max
                )
            },
        );
        let reason = match &self.path {
            StreamPath::Default(Some(reason)) => tf!(
                "; dùng mặc định vì {reason}",
                "; using the default because {reason}"
            ),
            _ => String::new(),
        };
        tf!(
            "GetDevicePeriod mặc định {:.1} ms, tối thiểu {:.1} ms; {range}; StreamLatency {:.1} ms{reason}",
            "GetDevicePeriod default {:.1} ms, minimum {:.1} ms; {range}; StreamLatency {:.1} ms{reason}",
            self.device_period_ms.0,
            self.device_period_ms.1,
            self.stream_latency_ms
        )
    }
}

#[derive(Clone, Debug)]
pub enum Status {
    Starting,
    Running {
        input: Box<StreamInfo>,
        output: Box<StreamInfo>,
        since: Instant,
        mode: LatencyMode,
        /// Đặt khi NineVox đã tự lùi về chế độ an toàn hơn trong phiên này.
        stepped_back: bool,
    },
    Error(Text),
    Stopped,
}

#[derive(Clone)]
pub struct EngineConfig {
    pub input_id: String,
    pub output_id: String,
    pub mode: LatencyMode,
    /// Buffer chỉnh tay; `None` để tự tính theo chu kỳ thật.
    pub buffer_ms: Option<u32>,
    /// Chu kỳ đầu ra (mẫu) ghi đè `mode`. Chỉ dành cho công cụ đo.
    pub period_override: Option<u32>,
    /// Cho phép tự lùi về chế độ an toàn hơn khi tiếng bị ngắt nhiều lần.
    pub auto_step_back: bool,
}

/// Thứ mà luồng capture chép sang ring soundtest.
mod soundtest_tap {
    pub const OFF: u8 = 0;
    /// Mẫu của luồng chính, NineVox chưa xử lý gì. Micro hai kênh thì giữ cả hai, nhiều hơn thì bản trộn mono. Chỉ dùng
    /// khi không mở được luồng RAW riêng, vì hiệu ứng của Windows có thể đã đổi tiếng này.
    pub const DRY: u8 = 1;
    /// Tiếng mono sau chuỗi xử lý.
    pub const PROCESSED: u8 = 2;
}

#[derive(Default)]
struct SoundtestShared {
    tap: AtomicU8,
    /// Người dùng bấm hủy hoặc dừng.
    stop: AtomicBool,
    /// Số lần ring đầy hoặc micro phải mở lại trong lúc ghi.
    gaps: AtomicU64,
    status: Mutex<soundtest::Status>,
    /// Số kênh mà micro báo.
    input_channels: AtomicUsize,
}

/// Việc của luồng ghi.
enum Job {
    Record(RecordKind),
    Soundtest(soundtest::Request),
}

struct Shared {
    stop: AtomicBool,
    /// Bật thì luồng render sao chép tiếng ra sang ring ghi thử.
    tap: AtomicBool,
    /// Bật thì luồng capture sao chép cặp (gốc, đã xử lý) sang ring ghi A/B.
    tap_ab: AtomicBool,
    controls: Arc<Controls>,
    stats: Stats,
    status: Mutex<Status>,
    record_status: Mutex<RecordStatus>,
    soundtest: SoundtestShared,
    monitor: MonitorHandle,
}

pub struct Engine {
    shared: Arc<Shared>,
    record_tx: Option<Sender<(PathBuf, Job)>>,
    supervisor: Option<JoinHandle<()>>,
    recorder: Option<JoinHandle<()>>,
    monitor: Monitor,
}

impl Engine {
    pub fn start(config: EngineConfig, controls: Arc<Controls>) -> Self {
        let (monitor, monitor_tap) = Monitor::new(controls.clone(), config.mode.period_frames());
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            tap: AtomicBool::new(false),
            tap_ab: AtomicBool::new(false),
            controls,
            stats: Stats::default(),
            status: Mutex::new(Status::Starting),
            record_status: Mutex::new(RecordStatus::Idle),
            soundtest: SoundtestShared::default(),
            monitor: monitor.handle(),
        });
        // Ring ghi thử chứa khoảng 2,7 giây, đủ che các lần ổ đĩa phản hồi chậm.
        let (output, tap_rx) = ring_buffer(SAMPLE_RATE as usize * 2);
        let (ab, tap_ab_rx) = ring_buffer(SAMPLE_RATE as usize * 4);
        let (soundtest, soundtest_rx) = ring_buffer(SAMPLE_RATE as usize * 4);
        let taps = Taps {
            output: Some(output),
            ab: Some(ab),
            soundtest: Some(soundtest),
            monitor: Some(monitor_tap),
        };
        let (record_tx, record_rx) = mpsc::channel();

        let s = shared.clone();
        let input_id = config.input_id.clone();
        let recorder = spawn("ninevox-recorder", move || {
            record_loop(&s, &input_id, tap_rx, tap_ab_rx, soundtest_rx, &record_rx);
        });
        let s = shared.clone();
        let supervisor = spawn("ninevox-supervisor", move || {
            let result = supervise(&s, &config, taps);
            s.stop.store(true, Relaxed);
            // Không còn tiếng để nghe, kể cả khi đường chính dừng vì lỗi.
            s.monitor.turn_off();
            let status = match result {
                Ok(()) => {
                    log("Đường tiếng đã dừng");
                    Status::Stopped
                }
                Err(e) => {
                    log(&format!("LỖI: {e}"));
                    Status::Error(e)
                }
            };
            *s.status.lock().unwrap() = status;
        });
        Self {
            shared,
            record_tx: Some(record_tx),
            supervisor: Some(supervisor),
            recorder: Some(recorder),
            monitor,
        }
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap().clone()
    }

    pub fn stats(&self) -> &Stats {
        &self.shared.stats
    }

    /// Bật nghe thử ở thiết bị này, đổi sang nó, hoặc tắt (`None`). Không đụng tới đường chính.
    pub fn set_monitor(&self, device_id: Option<String>) {
        self.monitor.set(device_id);
    }

    pub fn monitor_status(&self) -> MonitorStatus {
        self.monitor.status()
    }

    /// Thống kê riêng của nhánh nghe thử, cộng dồn từ lúc Start.
    pub fn monitor_stats(&self) -> &Stats {
        self.monitor.stats()
    }

    pub fn record_status(&self) -> RecordStatus {
        self.shared.record_status.lock().unwrap().clone()
    }

    /// Bắt đầu ghi thử vào thư mục `dir`. Bỏ qua nếu đang ghi hoặc stream không chạy.
    pub fn record(&self, dir: PathBuf, kind: RecordKind) {
        if let Some(tx) = self.idle_recorder() {
            *self.shared.record_status.lock().unwrap() = RecordStatus::Recording { seconds: 0.0 };
            let _ = tx.send((dir, Job::Record(kind)));
        }
    }

    /// Kênh gửi việc cho luồng ghi, khi stream đang chạy và luồng ghi đang rảnh.
    fn idle_recorder(&self) -> Option<&Sender<(PathBuf, Job)>> {
        let running = matches!(self.status(), Status::Running { .. });
        let busy = matches!(self.record_status(), RecordStatus::Recording { .. })
            || self.soundtest_status().is_busy();
        self.record_tx.as_ref().filter(|_| running && !busy)
    }

    pub fn soundtest_status(&self) -> soundtest::Status {
        self.shared.soundtest.status.lock().unwrap().clone()
    }

    /// Đếm ngược rồi ghi soundtest vào thư mục `dir`. Bỏ qua nếu đang ghi hoặc stream không chạy.
    pub fn record_soundtest(&self, dir: PathBuf, request: soundtest::Request) {
        if let Some(tx) = self.idle_recorder() {
            let soundtest = &self.shared.soundtest;
            soundtest.stop.store(false, Relaxed);
            *soundtest.status.lock().unwrap() = soundtest::Status::Countdown {
                left: request.countdown.as_secs_f32(),
            };
            let _ = tx.send((dir, Job::Soundtest(request)));
        }
    }

    /// Hủy lúc đếm ngược, hoặc dừng sớm và giữ phần đã ghi.
    pub fn stop_soundtest(&self) {
        self.shared.soundtest.stop.store(true, Relaxed);
    }

    /// Dừng và chờ các luồng kết thúc.
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        self.monitor.close();
        self.record_tx = None;
        for thread in [self.supervisor.take(), self.recorder.take()]
            .into_iter()
            .flatten()
        {
            let _ = thread.join();
        }
        self.monitor.join();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

pub(super) fn spawn<T: Send + 'static>(
    name: &str,
    f: impl FnOnce() -> T + Send + 'static,
) -> JoinHandle<T> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .expect("could not create an audio thread")
}

fn record_loop(
    shared: &Shared,
    input_id: &str,
    mut output: Consumer,
    mut ab: Consumer,
    mut soundtest: Consumer,
    commands: &Receiver<(PathBuf, Job)>,
) {
    while let Ok((dir, job)) = commands.recv() {
        let kind = match job {
            Job::Record(kind) => kind,
            Job::Soundtest(request) => {
                let status = record_soundtest(shared, input_id, &dir, &request, &mut soundtest);
                *shared.soundtest.status.lock().unwrap() = status;
                continue;
            }
        };
        let (rx, tap) = match kind {
            RecordKind::Output => (&mut output, &shared.tap),
            RecordKind::Compare => (&mut ab, &shared.tap_ab),
        };
        // A/B lấy tiếng trước tầng ra, nên áp cùng Output gain, limiter và Mute cho cả hai file.
        let mut stages = [(); 2].map(|()| OutputStage::new(&shared.controls));
        let result = recording::record(
            &dir,
            kind,
            recording::RECORD_SECONDS * SAMPLE_RATE as usize,
            rx,
            tap,
            &shared.stop,
            |channel, block| {
                if kind == RecordKind::Compare {
                    stages[channel].process(block, &shared.controls);
                }
            },
            |seconds| {
                *shared.record_status.lock().unwrap() = RecordStatus::Recording { seconds };
            },
        );
        tap.store(false, Relaxed);
        let status = match result {
            Ok(done) => {
                log(&format!(
                    "Đã ghi thử {:.2} giây: {}",
                    done.seconds,
                    done.names()
                ));
                RecordStatus::Done(done)
            }
            Err(e) => {
                log(&format!("Ghi thử thất bại: {e}"));
                RecordStatus::Failed(e)
            }
        };
        *shared.record_status.lock().unwrap() = status;
    }
}

fn record_soundtest(
    shared: &Shared,
    input_id: &str,
    dir: &std::path::Path,
    request: &soundtest::Request,
    main_rx: &mut Consumer,
) -> soundtest::Status {
    let controls = &shared.controls;
    let mut settings = DspSettings::default();
    let mut reader = ParamReader::default();
    controls.params.load(&mut reader, &mut settings);
    // Đang nghe và gửi tiếng gốc (A) thì file cũng là tiếng gốc.
    let stages = if controls.bypass.load(Relaxed) {
        Vec::new()
    } else {
        settings.coloring()
    };
    // Bản trung thực cần luồng riêng bỏ qua hiệu ứng của Windows. Không mở được thì vẫn ghi, và nói rõ trong kết quả.
    let mut raw = if stages.is_empty() {
        RawCapture::start(input_id).ok()
    } else {
        None
    };
    let device_channels = match &raw {
        Some((raw, _)) => raw.channels,
        None => shared.soundtest.input_channels.load(Relaxed),
    };
    let (tap, channels, gain) = if stages.is_empty() {
        let tap = if raw.is_some() {
            soundtest_tap::OFF
        } else {
            soundtest_tap::DRY
        };
        let channels = if device_channels == 2 { 2 } else { 1 };
        (tap, channels, db_to_linear(settings.input_gain_db))
    } else {
        (soundtest_tap::PROCESSED, 1, 1.0)
    };
    let raw_gaps = raw.as_ref().map(|(raw, _)| raw.gaps.clone());
    let gaps = || match &raw_gaps {
        Some(gaps) => gaps.load(Relaxed),
        None => shared.stats.capture_glitches.load(Relaxed) + shared.soundtest.gaps.load(Relaxed),
    };
    main_rx.discard(usize::MAX);
    shared.soundtest.tap.store(tap, Relaxed);
    let bypasses_windows = raw.is_some();
    let rx = raw.as_mut().map_or(main_rx, |(_, rx)| rx);
    let result = soundtest::record(
        dir,
        request,
        soundtest::Source {
            rx,
            channels,
            device_channels,
            gain,
            limiter: settings.limiter,
            bypasses_windows,
            stages,
            gaps: &gaps,
        },
        &shared.soundtest.stop,
        &shared.stop,
        |status| *shared.soundtest.status.lock().unwrap() = status,
    );
    shared.soundtest.tap.store(soundtest_tap::OFF, Relaxed);
    match result {
        Ok(Some(take)) => {
            log(&format!("Đã ghi soundtest: {}", take.describe()));
            soundtest::Status::Done(take.into())
        }
        Ok(None) => soundtest::Status::Idle,
        Err(e) => {
            log(&format!("Ghi soundtest thất bại: {}", e.for_log()));
            soundtest::Status::Failed(e)
        }
    }
}

type AudioThread = JoinHandle<Result<(), Text>>;

/// Một lần mở cả hai stream. Khi lùi chế độ, phiên cũ dừng và phiên mới mở trong cùng engine.
struct Session {
    stop: AtomicBool,
    /// Đầu ghi của các ring ghi thử; luồng âm thanh mượn khi chạy và trả lại khi thoát.
    taps: Mutex<Taps>,
}

struct Taps {
    /// Tiếng ra thật, luồng render ghi.
    output: Option<Producer>,
    /// Cặp mẫu (gốc, đã xử lý) xen kẽ, luồng capture ghi.
    ab: Option<Producer>,
    /// Tiếng cho soundtest, luồng capture ghi; xem `soundtest_tap`.
    soundtest: Option<Producer>,
    /// Tiếng sau DSP và A/B cho tai nghe nghe thử, luồng capture ghi.
    monitor: Option<MonitorTap>,
}

#[derive(PartialEq)]
enum SessionEnd {
    Stopped,
    TooManyGlitches,
}

fn supervise(shared: &Arc<Shared>, config: &EngineConfig, taps: Taps) -> Result<(), Text> {
    let mut config = config.clone();
    let mut taps = Some(taps);
    let mut stepped_back = false;
    loop {
        let session = Arc::new(Session {
            stop: AtomicBool::new(false),
            taps: Mutex::new(taps.take().expect("đã trả lại sau phiên trước")),
        });
        let mut threads: Vec<AudioThread> = Vec::new();
        let mut result = run_streams(shared, &session, &config, stepped_back, &mut threads);
        session.stop.store(true, Relaxed);
        for thread in threads {
            let outcome = thread.join().unwrap_or_else(|_| {
                Err(text!(
                    "Luồng âm thanh gặp lỗi nội bộ (panic)",
                    "An audio thread hit an internal error (panic)"
                ))
            });
            // Lỗi của chính luồng âm thanh cụ thể hơn thông báo chung của luồng giám sát.
            if let Err(e) = outcome {
                result = Err(e);
            }
        }
        log_stats(&shared.stats, "tổng kết");
        if result? == SessionEnd::Stopped {
            return Ok(());
        }
        let Some(safer) = config.mode.safer() else {
            return Ok(());
        };
        log(&format!(
            "Tiếng bị ngắt nhiều lần: tự lùi từ \"{}\" về \"{}\", buffer tự động",
            config.mode.label(),
            safer.label()
        ));
        config.mode = safer;
        config.buffer_ms = None;
        stepped_back = true;
        shared.stats.min_headroom.reset();
        *shared.status.lock().unwrap() = Status::Starting;
        let mut returned = session.taps.lock().unwrap();
        taps = Some(Taps {
            output: returned.output.take(),
            ab: returned.ab.take(),
            soundtest: returned.soundtest.take(),
            monitor: returned.monitor.take(),
        });
    }
}

fn run_streams(
    shared: &Arc<Shared>,
    session: &Arc<Session>,
    config: &EngineConfig,
    stepped_back: bool,
    threads: &mut Vec<AudioThread>,
) -> Result<SessionEnd, Text> {
    let (ring_tx, ring_rx) = ring_buffer(SAMPLE_RATE as usize / 4);
    let clock = Arc::new(WriteClock::default());
    let epoch = Instant::now();
    let wanted = config.period_override.or(config.mode.period_frames());

    let (opened_tx, opened_rx) = mpsc::channel::<StreamInfo>();
    let (s, ss, c, id) = (
        shared.clone(),
        session.clone(),
        clock.clone(),
        config.input_id.clone(),
    );
    threads.push(spawn("ninevox-capture", move || {
        capture_thread(&s, &ss, &id, wanted, ring_tx, &c, epoch, &opened_tx)
    }));
    let input = wait_open(
        shared,
        &opened_rx,
        threads,
        &text!("micro", "the microphone"),
    )?;

    // Buffer mục tiêu phụ thuộc chu kỳ thật của đầu ra, nên chỉ tính được sau khi mở nó.
    let (opened_tx, opened_rx) = mpsc::channel::<StreamInfo>();
    let (s, ss, id) = (shared.clone(), session.clone(), config.output_id.clone());
    let (capture_ms, manual_ms) = (input.period_ms, config.buffer_ms);
    threads.push(spawn("ninevox-render", move || {
        let make_bridge = |render_ms: f32| {
            let target = target_frames(capture_ms, render_ms, manual_ms);
            s.stats.target.store(target, Relaxed);
            Bridge::new(ring_rx, clock, target)
        };
        render_thread(&s, &ss, &id, wanted, make_bridge, epoch, &opened_tx)
    }));
    let output = wait_open(shared, &opened_rx, threads, &text!("đầu ra", "the output"))?;

    let target = shared.stats.target.load(Relaxed);
    let mode = config.mode;
    for (label, info) in [("Vào", &input), ("Ra", &output)] {
        log(&format!("{label}: {} | {}", info.name, info.describe()));
        log(&format!("{label}: {}", info.describe_timing()));
    }
    log(&format!(
        "Chế độ {}, buffer mục tiêu {target} mẫu ({:.1} ms, {})",
        mode.label(),
        target as f32 * 1000.0 / SAMPLE_RATE as f32,
        if manual_ms.is_some() {
            "chỉnh tay"
        } else {
            "tự động"
        }
    ));
    *shared.status.lock().unwrap() = Status::Running {
        input: input.into(),
        output: output.into(),
        since: Instant::now(),
        mode,
        stepped_back,
    };
    let may_step_back = config.auto_step_back && mode.safer().is_some();
    watch(shared, threads, may_step_back)
}

fn wait_open(
    shared: &Shared,
    opened: &Receiver<StreamInfo>,
    threads: &[AudioThread],
    what: &Text,
) -> Result<StreamInfo, Text> {
    let deadline = Instant::now() + OPEN_TIMEOUT;
    loop {
        match opened.recv_timeout(Duration::from_millis(50)) {
            Ok(info) => return Ok(info),
            // Luồng đã thoát: lỗi thật sẽ được lấy khi join.
            Err(RecvTimeoutError::Disconnected) => {
                return Err(text!("Không mở được {what}", "Could not open {what}"));
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if shared.stop.load(Relaxed) || threads.iter().any(JoinHandle::is_finished) {
            return Err(text!(
                "Dừng khi đang mở {what}",
                "Stopped while opening {what}"
            ));
        }
        if Instant::now() > deadline {
            return Err(text!(
                "Quá thời gian chờ khi mở {what}",
                "Timed out while opening {what}"
            ));
        }
    }
}

/// Giám sát khi đang chạy: luồng chết, stream đứng, ghi log định kỳ.
fn watch(
    shared: &Shared,
    threads: &[AudioThread],
    may_step_back: bool,
) -> Result<SessionEnd, Text> {
    let stats = &shared.stats;
    let counters = [
        (
            &stats.captured_frames,
            text!("Micro ngừng gửi dữ liệu", "The microphone sent no data"),
        ),
        (
            &stats.rendered_frames,
            text!(
                "Thiết bị đầu ra ngừng nhận dữ liệu",
                "The output device accepted no data"
            ),
        ),
    ];
    let mut last = [(0u64, Instant::now()); 2];
    let mut next_log = Instant::now() + LOG_INTERVAL;
    let started = Instant::now();
    let mut monitor = GlitchMonitor::new(stats.interruptions());
    while !shared.stop.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(50));
        // Đọc cờ `stop` sau khi thấy luồng đã thoát, để không nhầm Stop bình thường là lỗi.
        if threads.iter().any(JoinHandle::is_finished) && !shared.stop.load(Relaxed) {
            return Err(text!(
                "Luồng âm thanh dừng bất ngờ",
                "An audio thread stopped unexpectedly"
            ));
        }
        for ((counter, message), (value, at)) in counters.iter().zip(&mut last) {
            let now = counter.load(Relaxed);
            if now != *value {
                (*value, *at) = (now, Instant::now());
            } else if at.elapsed() > STALL_TIMEOUT {
                return Err(text!(
                    "{message} quá {} giây. Kiểm tra thiết bị rồi bấm Start để thử lại.",
                    "{message} for over {} seconds. Check the device, then press Start to try again.",
                    STALL_TIMEOUT.as_secs()
                ));
            }
        }
        if started.elapsed() < WARM_UP {
            monitor = GlitchMonitor::new(stats.interruptions());
        } else if monitor.should_step_back(stats.interruptions(), Instant::now()) && may_step_back {
            return Ok(SessionEnd::TooManyGlitches);
        }
        if Instant::now() >= next_log {
            next_log += LOG_INTERVAL;
            log_stats(stats, "đang chạy");
            if let Some(line) = shared.monitor.log_line() {
                log(&line);
            }
        }
    }
    Ok(SessionEnd::Stopped)
}

fn log_stats(stats: &Stats, label: &str) {
    let (l, t) = (stats.latency(), stats.dsp_time.get());
    let (v, a) = (stats.voice_time.get(), stats.ai_time.get());
    log(&format!(
        "Thống kê ({label}): trễ ~{:.1} ms = NineVox/WASAPI {:.1} (micro {:.1} + buffer {:.1} + \
         resampler {:.1} + hàng đợi ra {:.1}) + DSP {:.1} (ghép khung {:.1} + RNNoise {:.1} + \
         đổi giọng {:.1} + giọng AI {:.1} + limiter {:.1}); \
         DSP mỗi khung TB {:.0} µs, p50 {:.0}, p95 {:.0}, p99 {:.0}, lớn nhất {:.0} \
         (riêng đổi giọng TB {:.0}, p99 {:.0}, lớn nhất {:.0}; riêng nối giọng AI TB {:.0}, p99 {:.0}, lớn nhất {:.0}); \
         fill {:.0}/{} mẫu, hiệu chỉnh {:+.0} ppm, drift {:+.0} ppm, \
         underrun {}, đầu ra cạn {}, overrun {}, bỏ {} mẫu, mic mất gói {}, chặn đỉnh {} mẫu; \
         biên nhỏ nhất {} mẫu, ghi một phần {}, padding ra {:.0} mẫu, \
         gói micro {} mẫu cách {:.1} ms (lớn nhất {:.1})",
        l.total(),
        l.transport(),
        l.capture_age,
        l.fill,
        l.resampler,
        l.render_queue,
        l.dsp(),
        l.framing,
        l.rnnoise,
        l.voice,
        l.ai,
        l.limiter,
        t.mean,
        t.p50,
        t.p95,
        t.p99,
        t.max,
        v.mean,
        v.p99,
        v.max,
        a.mean,
        a.p99,
        a.max,
        stats.fill.load(),
        stats.target.load(Relaxed),
        stats.correction_ppm.load(),
        stats.drift_ppm.load(),
        stats.underruns.load(Relaxed),
        stats.device_dry.load(Relaxed),
        stats.overruns.load(Relaxed),
        stats.dropped_samples.load(Relaxed),
        stats.capture_glitches.load(Relaxed),
        stats.clipped_samples.load(Relaxed),
        stats
            .min_headroom
            .get()
            .map_or("?".to_owned(), |v| v.to_string()),
        stats.partial_writes.load(Relaxed),
        stats.render_padding.load(),
        stats.packet_frames.load(Relaxed),
        stats.packet_gap_ms.load(),
        stats.max_packet_gap_ms.load(),
    ));
}

/// Xin Windows ưu tiên luồng theo một lớp MMCSS; tự trả lại khi thoát.
pub(crate) struct ThreadPriority(Option<HANDLE>);

impl ThreadPriority {
    /// `class` là chuỗi tĩnh, như `w!("Pro Audio")`.
    pub(crate) fn acquire(class: PCWSTR) -> Self {
        let mut task_index = 0;
        // SAFETY: tên lớp là chuỗi tĩnh kết thúc bằng NUL, `task_index` sống suốt lệnh gọi.
        let handle = unsafe { AvSetMmThreadCharacteristicsW(class, &raw mut task_index) };
        if let Err(e) = &handle {
            log(&format!("Không nâng được ưu tiên MMCSS: {e}"));
        }
        Self(handle.ok())
    }
}

impl Drop for ThreadPriority {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            // SAFETY: handle lấy từ AvSetMmThreadCharacteristicsW trên cùng luồng.
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

/// Mở thiết bị theo ID ở shared mode, 48 kHz float32, giữ nguyên số kênh của thiết bị.
/// Nếu thiết bị chạy tần số khác, bộ chuyển đổi của Windows resample; không bao giờ chạy lệch
/// sample rate âm thầm.
///
/// `wanted`: chu kỳ ngắn muốn xin qua `IAudioClient3`. Nếu thiết bị không hỗ trợ hoặc từ chối thì
/// dùng shared mode mặc định. `IAudioClient::Initialize` không có đường nào khác để rút chu kỳ ở
/// shared mode: xin buffer nhỏ hơn vẫn nhận chu kỳ 10 ms.
///
/// `what`: câu mở đầu của thông báo lỗi.
pub(super) fn open(
    id: &str,
    direction: Direction,
    wanted: Option<u32>,
    what: &Text,
) -> Result<(AudioClient, Handle, StreamInfo), Text> {
    open_stream(id, direction, wanted, false, what)
}

/// Như `open` cho micro, nhưng ở chế độ RAW: bỏ qua hiệu ứng của Windows. Lỗi nếu micro không hỗ trợ.
pub(super) fn open_raw_capture(
    id: &str,
    what: &Text,
) -> Result<(AudioClient, Handle, StreamInfo), Text> {
    open_stream(id, Direction::Capture, None, true, what)
}

fn open_stream(
    id: &str,
    direction: Direction,
    wanted: Option<u32>,
    raw: bool,
    what: &Text,
) -> Result<(AudioClient, Handle, StreamInfo), Text> {
    let open = || -> Result<_, WasapiError> {
        let device = DeviceEnumerator::new()?.get_device(id)?;
        let mut client = device.get_iaudioclient()?;
        if raw {
            // Trước khi hỏi định dạng: mỗi chế độ có thể có định dạng riêng.
            client.set_properties(AudioClientProperties::new().set_option(StreamOption::Raw))?;
        }
        let mix = client.get_mixformat()?;
        let channels = usize::from(mix.get_nchannels());
        let format = WaveFormat::new(
            32,
            32,
            SampleType::Float,
            SAMPLE_RATE as usize,
            channels,
            Some(mix.get_dwchannelmask()),
        );
        let native = mix.get_samplespersec() == SAMPLE_RATE
            && mix.get_bitspersample() == 32
            && matches!(mix.get_subformat(), Ok(SampleType::Float));
        let (default_hns, min_hns) = client.get_device_period()?;
        let ms = |hns: i64| hns as f32 / 10_000.0;
        let engine_range = client
            .get_shared_mode_engine_period(&mix)
            .ok()
            .map(|r| PeriodRange {
                default: r.default,
                fundamental: r.fundamental,
                min: r.min,
                max: r.max,
            });
        let mut period_ms = ms(default_hns);
        let mut path = StreamPath::Default(None);
        if let Some(wanted) = wanted {
            let period = engine_range.and_then(|r| choose_period(r, wanted));
            path = match period {
                _ if !native => StreamPath::Default(Some(text!(
                    "thiết bị không chạy 48 kHz float32",
                    "the device does not run at 48 kHz float32"
                ))),
                None => StreamPath::Default(Some(text!(
                    "driver không cho chu kỳ ngắn hơn",
                    "the driver does not allow a shorter period"
                ))),
                Some(period) => {
                    match client.initialize_shared_audio_stream(&format, TimingMode::Events, period)
                    {
                        Ok(()) => {
                            period_ms = period as f32 * 1000.0 / SAMPLE_RATE as f32;
                            StreamPath::LowLatency
                        }
                        Err(e) => {
                            // Client đã thử Initialize hỏng thì không dùng lại được.
                            client = device.get_iaudioclient()?;
                            StreamPath::Default(Some(text!(
                                "Windows từ chối {period} mẫu ({e})",
                                "Windows refused {period} samples ({e})"
                            )))
                        }
                    }
                }
            };
        }
        if path != StreamPath::LowLatency {
            client.initialize_client(
                &format,
                direction,
                StreamMode::EventsShared {
                    autoconvert: !native,
                    buffer_duration_hns: default_hns,
                },
                None,
            )?;
        }
        let event = client.set_get_eventhandle()?;
        let info = StreamInfo {
            name: device.get_friendlyname()?,
            device_rate: mix.get_samplespersec(),
            channels,
            period_ms,
            buffer_frames: client.get_buffer_size()?,
            path,
            device_period_ms: (ms(default_hns), ms(min_hns)),
            engine_range,
            stream_latency_ms: ms(client.get_stream_latency()?),
        };
        Ok((client, event, info))
    };
    open().map_err(|e| describe_error(what, &e))
}

fn now_us(epoch: Instant) -> u32 {
    epoch.elapsed().as_micros() as u32
}

/// Đồng hồ QPC theo đơn vị 100 ns, cùng gốc với timestamp của WASAPI.
pub(super) struct Qpc(i64);

impl Qpc {
    pub(super) fn new() -> Self {
        let mut frequency = 0;
        // SAFETY: con trỏ tới biến cục bộ hợp lệ. Từ Windows XP hàm này không bao giờ lỗi.
        let _ = unsafe { QueryPerformanceFrequency(&raw mut frequency) };
        Self(frequency.max(1))
    }

    /// Số mẫu 48 kHz đã trôi qua kể từ mốc `then` (100 ns); âm nếu mốc ở tương lai.
    pub(super) fn samples_since(&self, then: u64) -> f32 {
        let mut now = 0;
        // SAFETY: như trên.
        let _ = unsafe { QueryPerformanceCounter(&raw mut now) };
        let now = i128::from(now) * 10_000_000 / i128::from(self.0);
        (now - i128::from(then)) as f32 * SAMPLE_RATE as f32 / 1e7
    }
}

/// Trung bình trượt cho số liệu hiển thị; mẫu đầu tiên được lấy nguyên.
#[derive(Default)]
pub(super) struct Average(Option<f32>);

impl Average {
    pub(super) fn add(&mut self, value: f32) -> f32 {
        let mean = self.0.map_or(value, |m| m + (value - m) * 0.02);
        self.0 = Some(mean);
        mean
    }
}

#[allow(clippy::too_many_arguments)]
fn capture_thread(
    shared: &Shared,
    session: &Session,
    id: &str,
    wanted: Option<u32>,
    mut ring: Producer,
    clock: &WriteClock,
    epoch: Instant,
    opened: &Sender<StreamInfo>,
) -> Result<(), Text> {
    let _com = ComGuard::new()?;
    let _priority = ThreadPriority::acquire(w!("Pro Audio"));
    let what = text!("Không mở được micro", "Could not open the microphone");
    let (client, event, info) = open(id, Direction::Capture, wanted, &what)?;
    let channels = info.channels;
    let frames = info.buffer_frames as usize;
    let mut bytes = vec![0u8; frames * channels * 4];
    let mut mono = vec![0f32; frames];
    let mut stereo = vec![0f32; frames * 2];
    let mut chain = VoiceChain::new(&shared.controls);
    let (mut tap, mut soundtest, mut monitor) = {
        let mut taps = session.taps.lock().unwrap();
        (taps.ab.take(), taps.soundtest.take(), taps.monitor.take())
    };
    shared.soundtest.input_channels.store(channels, Relaxed);
    // Mở lại micro giữa lúc đang ghi soundtest là một chỗ hở trong file.
    shared.soundtest.gaps.fetch_add(1, Relaxed);
    let mut to_soundtest = |samples: &[f32]| {
        if let Some(tap) = &mut soundtest
            && tap.push_slice(samples) < samples.len()
        {
            shared.soundtest.gaps.fetch_add(1, Relaxed);
        }
    };
    if let Some(monitor) = &monitor {
        monitor.set_source_period(info.period_ms);
    }
    let mut pairs = [0.0; FRAME * 2];
    let _ = opened.send(info);

    let mut run = || -> Result<(), WasapiError> {
        let capture = client.get_audiocaptureclient()?;
        client.start_stream()?;
        let (controls, stats) = (&shared.controls, &shared.stats);
        let (qpc, mut age) = (Qpc::new(), Average::default());
        let started = Instant::now();
        let (mut last_packet, mut gap) = (None, Average::default());
        let mut written = 0u32;
        let mut first = true;
        while !shared.stop.load(Relaxed) && !session.stop.load(Relaxed) {
            // Hết thời gian chờ vẫn thử đọc: thiết bị bị rút có thể không báo event nữa,
            // nhưng lệnh đọc sẽ trả về DEVICE_INVALIDATED.
            let _ = event.wait_for_event(EVENT_TIMEOUT_MS);
            while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
                let (n, packet) = capture.read_from_device(&mut bytes)?;
                let packet_bytes = &bytes[..n as usize * channels * 4];
                let n = downmix_f32le(packet_bytes, channels, &mut mono);
                let block = &mut mono[..n];
                let source = shared.soundtest.tap.load(Relaxed);
                if source == soundtest_tap::DRY {
                    if channels == 2 {
                        let n = decode_f32le(packet_bytes, &mut stereo);
                        to_soundtest(&stereo[..n]);
                    } else {
                        to_soundtest(block);
                    }
                }
                if packet.flags.data_discontinuity && !first {
                    stats.capture_glitches.fetch_add(1, Relaxed);
                }
                first = false;
                chain.process(block, controls, stats, |dry: &Frame, wet: &Frame| {
                    if shared.tap_ab.load(Relaxed)
                        && let Some(tap) = &mut tap
                    {
                        for (pair, (dry, wet)) in pairs
                            .as_chunks_mut::<2>()
                            .0
                            .iter_mut()
                            .zip(dry.iter().zip(wet))
                        {
                            *pair = [*dry, *wet];
                        }
                        tap.push_slice(&pairs);
                    }
                    if source == soundtest_tap::PROCESSED {
                        to_soundtest(wet);
                    }
                });
                let pushed = ring.push_slice(block);
                if pushed < n {
                    stats.overruns.fetch_add(1, Relaxed);
                    stats
                        .dropped_samples
                        .fetch_add((n - pushed) as u64, Relaxed);
                }
                written = written.wrapping_add(pushed as u32);
                clock.publish(written, now_us(epoch));
                // Sau khi đường chính đã có phần của nó.
                if let Some(monitor) = &mut monitor {
                    monitor.push(block);
                }
                if !packet.flags.timestamp_error {
                    // Timestamp là của mẫu đầu gói; trừ độ dài gói để ra tuổi của mẫu cuối.
                    let newest = qpc.samples_since(packet.timestamp) - n as f32;
                    stats.capture_age.store(age.add(newest));
                }
                let now = Instant::now();
                if let Some(last) = last_packet.replace(now)
                    && started.elapsed() > WARM_UP
                {
                    let ms = now.duration_since(last).as_secs_f32() * 1000.0;
                    stats.packet_gap_ms.store(gap.add(ms));
                    let max = &stats.max_packet_gap_ms;
                    max.store(max.load().max(ms));
                }
                stats.packet_frames.store(n as u32, Relaxed);
                stats.captured_frames.fetch_add(n as u64, Relaxed);
            }
        }
        client.stop_stream()
    };
    let result = run().map_err(|e| {
        describe_error(
            &text!("Micro bị ngắt", "The microphone was interrupted"),
            &e,
        )
    });
    let mut taps = session.taps.lock().unwrap();
    (taps.ab, taps.soundtest, taps.monitor) = (tap, soundtest, monitor);
    result
}

fn render_thread(
    shared: &Shared,
    session: &Session,
    id: &str,
    wanted: Option<u32>,
    make_bridge: impl FnOnce(f32) -> Bridge,
    epoch: Instant,
    opened: &Sender<StreamInfo>,
) -> Result<(), Text> {
    let _com = ComGuard::new()?;
    let _priority = ThreadPriority::acquire(w!("Pro Audio"));
    let what = text!("Không mở được đầu ra", "Could not open the output");
    let (client, event, info) = open(id, Direction::Render, wanted, &what)?;
    let channels = info.channels;
    let buffer_frames = info.buffer_frames;
    let mut bridge = make_bridge(info.period_ms);
    let mut tap = session.taps.lock().unwrap().output.take();
    let period_frames = (info.period_ms * SAMPLE_RATE as f32 / 1000.0).ceil() as usize;
    let mut bytes = vec![0u8; buffer_frames as usize * channels * 4];
    let mut mono = vec![0f32; buffer_frames as usize];
    let (controls, stats) = (&shared.controls, &shared.stats);
    let mut stage = OutputStage::new(controls);
    let _ = opened.send(info);

    let mut run = || -> Result<(), WasapiError> {
        let render = client.get_audiorenderclient()?;
        // Nạp đầy im lặng trước khi chạy, theo khuyến nghị của WASAPI.
        render.write_to_device(&bytes, None)?;
        client.start_stream()?;
        let position = client.get_audioclock()?;
        let ticks_per_second = position.get_frequency()?.max(1) as f64;
        let (qpc, mut queue) = (Qpc::new(), Average::default());
        let mut written = u64::from(buffer_frames);
        let mut mean_padding = Average::default();
        let started = Instant::now();
        while !shared.stop.load(Relaxed) && !session.stop.load(Relaxed) {
            let _ = event.wait_for_event(EVENT_TIMEOUT_MS);
            let padding = client.get_current_padding()?;
            stats.render_padding.store(mean_padding.add(padding as f32));
            if padding == 0 && started.elapsed() > WARM_UP {
                stats.device_dry.fetch_add(1, Relaxed);
            }
            if let Ok((ticks, at)) = position.get_position() {
                let played = ticks as f64 / ticks_per_second * f64::from(SAMPLE_RATE);
                let waiting = (written as f64 - played) as f32 - qpc.samples_since(at);
                stats.render_queue.store(queue.add(waiting));
            }
            let free = buffer_frames.saturating_sub(padding) as usize;
            let n = if started.elapsed() < RENDER_SETTLE {
                mono[..free].fill(0.0);
                free
            } else {
                bridge.render(
                    &mut mono[..free],
                    padding as usize,
                    period_frames,
                    now_us(epoch),
                    stats,
                )
            };
            if n == 0 {
                continue;
            }
            let block = &mut mono[..n];
            let report = stage.process(block, controls);
            stats.clipped_samples.fetch_add(report.clipped, Relaxed);
            stats.limiter_reduction.set_max(report.limiter_db);
            stats.output_peak.update(block);
            stats.output_rms.update(block);
            if shared.tap.load(Relaxed)
                && let Some(tap) = &mut tap
            {
                tap.push_slice(block);
            }
            let out = &mut bytes[..n * channels * 4];
            upmix_f32le(block, channels, out);
            render.write_to_device(out, None)?;
            written += n as u64;
            stats.rendered_frames.fetch_add(n as u64, Relaxed);
        }
        client.stop_stream()
    };
    let result = run()
        .map_err(|e| describe_error(&text!("Đầu ra bị ngắt", "The output was interrupted"), &e));
    session.taps.lock().unwrap().output = tap;
    result
}
