//! Luồng `ninevox-ai` của NineVox: mở, theo dõi, khởi động lại và đóng sidecar.
//!
//! Không việc gì ở đây làm đường tiếng phải chờ. Luồng này chỉ đổi `AiLink::phase`; luồng âm thanh tự quyết định phát
//! giọng nào ở từng khung. Sidecar chết thì luồng âm thanh đã tự về tiếng dự phòng trước khi luồng này kịp biết.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetProcessTimes};

use super::engine::Info;
use super::link::{AiLink, Phase};
use super::model::{ModelInfo, PluginFile, find_plugin, read_model};
use super::sidecar::{Event, Load, MAX_LINE};
use super::{AiSetup, EngineChoice, Problem, SIDECAR_EXE};
use crate::audio::stats::{Controls, FrameTime, SAMPLE_RATE};
use crate::dsp::settings::AiVoice;
use crate::logging::log;

const TICK: Duration = Duration::from_millis(20);
/// Beatrice đọc hơn 40 MB trọng số; ổ cứng nguội có thể mất vài giây.
const LOAD_LIMIT: Duration = Duration::from_secs(20);
/// Khi tắt giọng AI hoặc đổi model: để crossfade về tiếng thường xong rồi mới đóng sidecar.
const CLOSING: Duration = Duration::from_millis(150);
/// Chờ trước mỗi lần mở lại. Hỏng quá số lần này trong `FORGET` thì thôi, tới khi người dùng bấm thử lại.
const BACKOFF: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];
const FORGET: Duration = Duration::from_secs(60);
/// Số khung NineVox đã gửi mà sidecar không trả khung nào: nó bị treo.
const HUNG_FRAMES: u64 = 50;
/// Số khung đã gửi mà vẫn chưa nghe được giọng AI: báo đang dùng dự phòng, rồi coi là hỏng.
const QUIET_FRAMES: u64 = 500;
const TOO_SLOW_FRAMES: u64 = 1000;
const LOG_EVERY: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiState {
    /// Người dùng không bật giọng AI, hoặc đường tiếng chưa chạy.
    #[default]
    Off,
    /// Còn thiếu engine, model hoặc sidecar.
    NotConfigured(Problem),
    Loading,
    /// Engine chạy và theo kịp. `AiLink::heard` cho biết người nghe đã nhận giọng AI chưa.
    Ready,
    /// Đang phát tiếng dự phòng trong lúc mở lại, hoặc vì engine chưa theo kịp.
    Fallback(Problem),
    /// Đã thôi thử trong phiên này. Bấm thử lại, hoặc tắt rồi bật, để bắt đầu lại.
    Failed(Problem),
}

/// Kết quả kiểm tra hai thư mục và sidecar.
#[derive(Clone, Debug, PartialEq)]
pub struct Survey {
    pub plugin: Result<PluginFile, Problem>,
    pub model: Result<ModelInfo, Problem>,
    /// Dung lượng của sidecar; `None` nếu không có file.
    pub sidecar: Option<u64>,
}

impl Default for Survey {
    fn default() -> Self {
        Self {
            plugin: Err(Problem::EngineNotChosen),
            model: Err(Problem::ModelNotChosen),
            sidecar: None,
        }
    }
}

impl Survey {
    fn of(setup: &AiSetup, exe: &Path) -> Self {
        Self {
            plugin: find_plugin(&setup.engine_dir),
            model: read_model(&setup.model_dir),
            sidecar: std::fs::metadata(exe).ok().map(|m| m.len()),
        }
    }

    /// Thứ còn thiếu để chạy `engine`, nếu có.
    pub fn problem(&self, engine: EngineChoice) -> Option<Problem> {
        if self.sidecar.is_none() {
            return Some(Problem::SidecarMissing);
        }
        if engine == EngineChoice::Passthrough {
            return None;
        }
        let plugin = self.plugin.as_ref().err();
        plugin.or(self.model.as_ref().err()).copied()
    }
}

/// Tài nguyên sidecar đang dùng, đo mỗi giây.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// Phần trăm của một nhân CPU.
    pub cpu_percent: f32,
    pub private_mb: f32,
    pub working_set_mb: f32,
}

#[derive(Clone, Debug, Default)]
pub struct AiView {
    pub state: AiState,
    pub survey: Arc<Survey>,
    /// Engine của lần nạp gần nhất.
    pub info: Option<Info>,
    pub usage: Usage,
    pub pid: Option<u32>,
    /// Số lần sidecar hỏng kể từ khi mở app.
    pub failures: u32,
}

/// Mong muốn của người dùng, do `Session` đặt.
#[derive(Clone, Debug, Default, PartialEq)]
struct Wish {
    setup: AiSetup,
    /// Đi cùng `setup` trong một lần đặt: số giọng của model mới không bao giờ tới model cũ.
    voice: AiVoice,
    streaming: bool,
    /// Tăng mỗi lần bấm kiểm tra hoặc thử lại.
    retries: u32,
    quit: bool,
}

struct Shared {
    controls: Arc<Controls>,
    exe: PathBuf,
    test_plugin: bool,
    wish: Mutex<Wish>,
    changed: Condvar,
    view: Mutex<AiView>,
}

pub struct AiHost {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

/// Nơi tìm sidecar: cạnh file đang chạy. Công cụ trong `target/<bản>/examples` thì tìm thêm một tầng trên.
pub fn sidecar_path() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    let folders = exe.ancestors().skip(1).take(2);
    let mut paths = folders.map(|dir| dir.join(SIDECAR_EXE));
    let first = paths.next().unwrap_or_default();
    if first.is_file() {
        return first;
    }
    paths.find(|p| p.is_file()).unwrap_or(first)
}

impl AiHost {
    pub fn start(controls: Arc<Controls>) -> Self {
        Self::start_with(controls, sidecar_path(), false)
    }

    /// `test_plugin`: xem `engine::load`.
    pub fn start_with(controls: Arc<Controls>, exe: PathBuf, test_plugin: bool) -> Self {
        let shared = Arc::new(Shared {
            controls,
            exe,
            test_plugin,
            wish: Mutex::default(),
            changed: Condvar::new(),
            view: Mutex::default(),
        });
        let s = shared.clone();
        let thread = std::thread::Builder::new()
            .name("ninevox-ai".into())
            .spawn(move || Keeper::new(&s).run())
            .map_err(|e| log(&format!("Không tạo được luồng quản lý giọng AI: {e}")));
        Self {
            shared,
            thread: thread.ok(),
        }
    }

    fn update(&self, change: impl FnOnce(&mut Wish)) {
        let mut wish = self.shared.wish.lock().unwrap();
        let before = wish.clone();
        change(&mut wish);
        if *wish != before {
            self.shared.changed.notify_all();
        }
    }

    /// `voice`: giọng AI có bật không, và các thanh của nó. `streaming`: đường tiếng đang chạy. Gọi bao nhiêu lần cũng được.
    pub fn set(&self, setup: &AiSetup, voice: &AiVoice, streaming: bool) {
        self.update(|wish| {
            if wish.setup != *setup {
                wish.setup = setup.clone();
            }
            (wish.voice, wish.streaming) = (*voice, streaming);
        });
    }

    /// Kiểm tra lại hai thư mục, và bắt đầu lại nếu đã thôi thử.
    pub fn retry(&self) {
        self.update(|wish| wish.retries += 1);
    }

    pub fn view(&self) -> AiView {
        self.shared.view.lock().unwrap().clone()
    }

    /// Đóng sidecar và chờ nó thoát, tối đa một giây. Quá hạn thì job object vẫn dọn nó khi NineVox kết thúc.
    pub fn close(&mut self) {
        self.update(|wish| wish.quit = true);
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        }
    }
}

impl Drop for AiHost {
    fn drop(&mut self) {
        self.close();
    }
}

/// Job làm Windows tự kết thúc sidecar khi handle này đóng, kể cả khi NineVox crash, và cấm nó mở tiến trình khác.
struct Job(HANDLE);

// SAFETY: handle của Windows dùng được từ mọi luồng.
unsafe impl Send for Job {}

impl Job {
    fn around(child: &Child) -> windows::core::Result<Self> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        // SAFETY: `limits` đúng kiểu và kích thước của lớp thông tin này; handle tiến trình còn mở vì `child` còn sống.
        unsafe {
            let job = Self(CreateJobObjectW(None, None)?);
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle()))?;
            Ok(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: handle do CreateJobObjectW trả về, chỉ đóng một lần.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Sidecar đang chạy. Bỏ giá trị này là tiến trình bị kết thúc.
struct Process {
    child: Child,
    /// Đóng lại là bảo sidecar tự thoát.
    stdin: Option<ChildStdin>,
    events: Receiver<Event>,
    _job: Option<Job>,
    started: Instant,
    cpu_at: (Instant, u64),
}

impl Process {
    fn spawn(exe: &Path, channel: &str, load: &Load) -> Result<Self, Problem> {
        let mut command = Command::new(exe);
        command
            .arg(channel)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0);
        if let Some(dir) = exe.parent() {
            command.current_dir(dir);
        }
        let mut child = command.spawn().map_err(|_| Problem::SidecarNotStarted)?;
        let job = Job::around(&child)
            .map_err(|e| log(&format!("Không đặt được job cho sidecar: {}", e.message())))
            .ok();
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (tx, events) = mpsc::channel();
        if let Some(stdout) = stdout {
            // Luồng này tự kết thúc khi sidecar thoát và đầu kia của pipe đóng.
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stdout);
                let mut line = String::new();
                while (&mut lines)
                    .take(MAX_LINE)
                    .read_line(&mut line)
                    .is_ok_and(|n| n > 0)
                {
                    if let Ok(event) = serde_json::from_str(&line)
                        && tx.send(event).is_err()
                    {
                        return;
                    }
                    line.clear();
                }
            });
        }
        let mut process = Self {
            child,
            stdin,
            events,
            _job: job,
            started: Instant::now(),
            cpu_at: (Instant::now(), 0),
        };
        // Một dòng ngắn hơn bộ đệm của pipe nhiều lần, nên lệnh ghi này không chờ sidecar đọc.
        let line = serde_json::to_string(load).unwrap_or_default() + "\n";
        let sent = process.stdin.as_mut().map(|p| p.write_all(line.as_bytes()));
        match sent {
            Some(Ok(())) => Ok(process),
            _ => Err(Problem::Crashed),
        }
    }

    fn has_exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    fn wait(&mut self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while !self.has_exited() {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }

    /// Bảo sidecar tự thoát; không nghe thì kết thúc nó.
    fn stop(mut self) {
        self.stdin = None;
        self.wait(Duration::from_millis(300));
    }

    fn usage(&mut self) -> Usage {
        let handle = HANDLE(self.child.as_raw_handle());
        let mut times = [FILETIME::default(); 4];
        let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = size_of_val(&memory) as u32;
        // SAFETY: handle còn mở vì `child` còn sống; các con trỏ trỏ tới biến cục bộ đúng kiểu, và cấu trúc bộ nhớ đi kèm
        // kích thước thật của nó.
        unsafe {
            let [created, ended, kernel, user] = &mut times;
            let _ = GetProcessTimes(handle, created, ended, kernel, user);
            let counters = (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>();
            let _ = GetProcessMemoryInfo(handle, counters, size);
        }
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        let used = ticks(times[2]) + ticks(times[3]);
        let (at, before) = std::mem::replace(&mut self.cpu_at, (Instant::now(), used));
        let passed = at.elapsed().as_secs_f32().max(0.001);
        let mb = |bytes: usize| bytes as f32 / (1024.0 * 1024.0);
        Usage {
            cpu_percent: used.saturating_sub(before) as f32 / 1e5 / passed,
            private_mb: mb(memory.PrivateUsage),
            working_set_mb: mb(memory.WorkingSetSize),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !self.has_exited() {
            let _ = self.child.kill();
            self.wait(Duration::from_millis(500));
        }
    }
}

/// Mức tiến triển của lượt chạy hiện tại, tính bằng khung NineVox đã gửi chứ không bằng giờ: micro đứng thì không ai bị
/// coi là treo.
#[derive(Default)]
struct Pulse {
    returned: u64,
    sent_at_return: u64,
    sent_at_heard: u64,
    was_heard: bool,
}

impl Pulse {
    fn new(link: &AiLink) -> Self {
        let sent = link.sent.load(Relaxed);
        Self {
            returned: link.channel().map_or(0, |c| c.progress().1),
            sent_at_return: sent,
            sent_at_heard: sent,
            was_heard: false,
        }
    }

    /// Trạng thái nhìn thấy được, hoặc lỗi khiến sidecar phải mở lại.
    fn check(&mut self, link: &AiLink) -> Result<AiState, Problem> {
        let sent = link.sent.load(Relaxed);
        let returned = link.channel().map_or(0, |c| c.progress().1);
        if returned != self.returned {
            (self.returned, self.sent_at_return) = (returned, sent);
        }
        if link.heard.load(Relaxed) {
            (self.sent_at_heard, self.was_heard) = (sent, true);
        }
        if sent - self.sent_at_return > HUNG_FRAMES {
            return Err(Problem::Hung);
        }
        let quiet = sent - self.sent_at_heard;
        if quiet > TOO_SLOW_FRAMES {
            return Err(Problem::TooSlow);
        }
        let patience = if self.was_heard { 10 } else { QUIET_FRAMES };
        Ok(if quiet > patience {
            AiState::Fallback(Problem::TooSlow)
        } else {
            AiState::Ready
        })
    }
}

/// Trạng thái của luồng quản lý.
struct Keeper<'a> {
    shared: &'a Shared,
    /// Mong muốn mà `survey` và `process` hiện tại ứng với.
    done: Wish,
    surveyed: bool,
    process: Option<Process>,
    pulse: Option<Pulse>,
    /// Lúc giọng AI bị tắt, hoặc lúc đổi sang model khác, trong khi chờ crossfade.
    closing: Option<Instant>,
    swapping: Option<Instant>,
    failures: Vec<Instant>,
    retry_at: Option<Instant>,
    gave_up: Option<Problem>,
    sent_voice: Option<AiVoice>,
    next_usage: Instant,
    next_log: Instant,
}

impl<'a> Keeper<'a> {
    fn new(shared: &'a Shared) -> Self {
        Self {
            shared,
            done: Wish::default(),
            surveyed: false,
            process: None,
            pulse: None,
            closing: None,
            swapping: None,
            failures: Vec::new(),
            retry_at: None,
            gave_up: None,
            sent_voice: None,
            next_usage: Instant::now(),
            next_log: Instant::now(),
        }
    }

    fn link(&self) -> &'a AiLink {
        &self.shared.controls.ai
    }

    fn show(&self, change: impl FnOnce(&mut AiView)) {
        change(&mut self.shared.view.lock().unwrap());
    }

    fn state(&self, state: AiState) {
        let old = {
            let mut view = self.shared.view.lock().unwrap();
            std::mem::replace(&mut view.state, state)
        };
        if old != state {
            log(&format!("Giọng AI: {}", describe(state)));
        }
    }

    fn run(mut self) {
        loop {
            let wish = {
                let mut wish = self.shared.wish.lock().unwrap();
                let idle = self.process.is_none() && self.retry_at.is_none();
                while idle && self.surveyed && *wish == self.done {
                    wish = self.shared.changed.wait(wish).unwrap();
                }
                if !idle && *wish == self.done {
                    wish = self.shared.changed.wait_timeout(wish, TICK).unwrap().0;
                }
                wish.clone()
            };
            if wish.quit {
                self.link().set_phase(Phase::Off);
                if let Some(process) = self.process.take() {
                    process.stop();
                }
                return;
            }
            self.step(wish);
        }
    }

    /// Đóng sidecar và quên mọi lần hỏng.
    fn rest(&mut self) {
        self.link().set_phase(Phase::Off);
        self.link().heard.store(false, Relaxed);
        self.end_process();
        self.forget_failures();
    }

    fn forget_failures(&mut self) {
        self.failures.clear();
        self.retry_at = None;
        self.gave_up = None;
    }

    /// Bỏ engine hoặc model cũ để nạp cái mới. Đang phát thì đóng êm; xem `finish_swap`.
    fn leave_engine(&mut self) {
        match self.link().phase() {
            Phase::Swapping(_) => {}
            Phase::Ready(latency) if self.process.is_some() => {
                self.link().set_phase(Phase::Swapping(latency));
                self.swapping = Some(Instant::now());
                self.state(AiState::Loading);
            }
            _ => self.rest(),
        }
        self.forget_failures();
    }

    /// Crossfade đã xong: đóng sidecar cũ nhưng giữ độ trễ, để model mới vào mà tiếng không phải trượt lại từ đầu.
    fn finish_swap(&mut self) {
        self.link().set_phase(Phase::Returning);
        self.link().heard.store(false, Relaxed);
        self.end_process();
    }

    fn end_process(&mut self) {
        self.pulse = None;
        self.closing = None;
        self.swapping = None;
        if let Some(process) = self.process.take() {
            process.stop();
            log("Đã đóng sidecar giọng AI");
        }
        self.show(|view| (view.pid, view.usage) = (None, Usage::default()));
    }

    fn step(&mut self, wish: Wish) {
        let other_engine = wish.setup != self.done.setup;
        if !self.surveyed || other_engine || wish.retries != self.done.retries {
            if other_engine {
                self.leave_engine();
            } else if self.gave_up.is_some() {
                self.rest();
            }
            let survey = Arc::new(Survey::of(&wish.setup, &self.shared.exe));
            self.show(|view| view.survey = survey);
            self.surveyed = true;
        }
        let wanted = wish.voice.enabled && wish.streaming;
        let engine = wish.setup.engine;
        self.done = wish;
        if !wanted {
            // Giữ sidecar thêm một chút để crossfade có tiếng AI mà dùng. Đường tiếng đã dừng thì không cần.
            let since = *self.closing.get_or_insert_with(Instant::now);
            if self.process.is_none() || !self.done.streaming || since.elapsed() > CLOSING {
                self.rest();
                self.state(AiState::Off);
            }
            return;
        }
        self.closing = None;
        if let Some(since) = self.swapping {
            if since.elapsed() <= CLOSING {
                return;
            }
            self.finish_swap();
        }
        let problem = self.shared.view.lock().unwrap().survey.problem(engine);
        if let Some(problem) = problem {
            self.rest();
            self.state(AiState::NotConfigured(problem));
            return;
        }
        if self.gave_up.is_some() {
            return;
        }
        match self.process {
            Some(_) => {
                if let Err(problem) = self.watch() {
                    self.fail(problem);
                }
            }
            None if self.retry_at.is_none_or(|at| Instant::now() >= at) => {
                self.retry_at = None;
                if let Err(problem) = self.launch() {
                    self.fail(problem);
                }
            }
            None => {}
        }
    }

    fn launch(&mut self) -> Result<(), Problem> {
        if self.failures.is_empty() {
            self.state(AiState::Loading);
        }
        let channel = self.link().open().map_err(|e| {
            log(&format!("Không tạo được kênh tiếng AI: {}", e.message()));
            Problem::SidecarNotStarted
        })?;
        let voice = self.done.voice;
        channel.set_voice(&voice);
        self.sent_voice = Some(voice);
        let timing = channel.timing();
        for histogram in [&timing.wake, &timing.work, &timing.round_trip] {
            histogram.reset();
        }
        timing.skipped.store(0, Relaxed);
        let load = Load {
            setup: self.done.setup.clone(),
            voice,
            test_plugin: self.shared.test_plugin,
        };
        let process = Process::spawn(&self.shared.exe, channel.name(), &load)?;
        self.show(|view| view.pid = Some(process.child.id()));
        self.process = Some(process);
        Ok(())
    }

    /// Một nhịp theo dõi sidecar đang chạy.
    fn watch(&mut self) -> Result<(), Problem> {
        let link = self.link();
        let Some(process) = &mut self.process else {
            return Ok(());
        };
        loop {
            match process.events.try_recv() {
                Ok(Event::Hello { version }) if version == env!("CARGO_PKG_VERSION") => {}
                Ok(Event::Hello { .. }) => return Err(Problem::SidecarMismatch),
                Ok(Event::Failed { problem }) => return Err(problem),
                Ok(Event::Ready { info, rehearsal_us }) => {
                    log(&format!(
                        "Engine AI sẵn sàng sau {:.1} giây: {}, trễ riêng {:.1} ms ({}), chạy thử {rehearsal_us:.0} µs/khung",
                        process.started.elapsed().as_secs_f32(),
                        label(&info),
                        info.latency as f32 * 1000.0 / SAMPLE_RATE as f32,
                        if info.latency_reported {
                            "engine tự báo"
                        } else {
                            "theo tài liệu"
                        },
                    ));
                    self.pulse = Some(Pulse::new(link));
                    link.set_phase(Phase::Ready(info.latency));
                    self.shared.view.lock().unwrap().info = Some(info);
                    self.next_log = Instant::now() + LOG_EVERY;
                }
                Err(TryRecvError::Empty) => break,
                // Pipe đóng nghĩa là tiến trình đã hoặc sắp thoát.
                Err(TryRecvError::Disconnected) => return Err(Problem::Crashed),
            }
        }
        if process.has_exited() {
            return Err(Problem::Crashed);
        }
        let Some(pulse) = &mut self.pulse else {
            return if process.started.elapsed() > LOAD_LIMIT {
                Err(Problem::LoadTimeout)
            } else {
                Ok(())
            };
        };
        let state = pulse.check(link)?;
        self.failures.retain(|at| at.elapsed() < FORGET);

        let voice = self.done.voice;
        if self.sent_voice != Some(voice)
            && let Some(channel) = link.channel()
        {
            channel.set_voice(&voice);
            self.sent_voice = Some(voice);
        }
        if Instant::now() >= self.next_usage {
            self.next_usage = Instant::now() + Duration::from_secs(1);
            let usage = process.usage();
            self.shared.view.lock().unwrap().usage = usage;
        }
        self.state(state);
        if Instant::now() >= self.next_log {
            self.next_log = Instant::now() + LOG_EVERY;
            log(&self.log_line());
        }
        Ok(())
    }

    fn log_line(&self) -> String {
        let link = self.link();
        let [sent, late, gaps, fallbacks] = link.counters();
        let usage = self.shared.view.lock().unwrap().usage;
        let times = |t: FrameTime| format!("{:.0}/{:.0}/{:.0}/{:.0}", t.p50, t.p95, t.p99, t.max);
        let timing = link.channel().map(|c| c.timing());
        let get = |f: fn(&super::ipc::Timing) -> FrameTime| timing.map(f).unwrap_or_default();
        format!(
            "Giọng AI (µs p50/p95/p99/lớn nhất): engine {}, đánh thức {}, cả vòng {}; \
             gửi {sent} khung, trễ hẹn {late}, hụt tiếng {gaps}, chuyển dự phòng {fallbacks}, bỏ {}; \
             CPU {:.1}% một nhân, RAM riêng {:.0} MB, đang dùng {:.0} MB",
            times(get(|t| t.work.get())),
            times(get(|t| t.wake.get())),
            times(get(|t| t.round_trip.get())),
            timing.map_or(0, |t| t.skipped.load(Relaxed)),
            usage.cpu_percent,
            usage.private_mb,
            usage.working_set_mb,
        )
    }

    fn fail(&mut self, problem: Problem) {
        let was_ready = self.pulse.is_some() || self.link().phase() == Phase::Returning;
        if self.pulse.is_some() {
            log(&self.log_line());
        }
        self.pulse = None;
        self.process = None;
        self.failures.retain(|at| at.elapsed() < FORGET);
        self.failures.push(Instant::now());
        self.show(|view| {
            (view.pid, view.usage) = (None, Usage::default());
            view.failures += 1;
        });
        // Thiếu file hay plugin lạ thì mở lại cũng vậy.
        let passing = matches!(
            problem,
            Problem::Crashed | Problem::Hung | Problem::TooSlow | Problem::LoadTimeout
        );
        let delay = BACKOFF.get(self.failures.len() - 1).filter(|_| passing);
        if let Some(delay) = delay {
            // Độ trễ chỉ đáng giữ khi trước đó đã có tiếng AI.
            let phase = if was_ready {
                Phase::Returning
            } else {
                Phase::Off
            };
            self.link().set_phase(phase);
            self.retry_at = Some(Instant::now() + *delay);
            self.state(AiState::Fallback(problem));
        } else {
            self.link().set_phase(Phase::Off);
            self.retry_at = None;
            self.gave_up = Some(problem);
            self.state(AiState::Failed(problem));
        }
    }
}

/// Tên engine kèm việc nó có phải Beatrice thật không; mọi nơi trong log và giao diện đều đi qua đây.
pub fn label(info: &Info) -> String {
    if info.real {
        info.name.clone()
    } else {
        format!("AI engine chưa kết nối ({})", info.name)
    }
}

fn describe(state: AiState) -> String {
    let because = |text: &str, problem: Problem| format!("{text}: {}", problem.text().for_log());
    match state {
        AiState::Off => "tắt".into(),
        AiState::Loading => "đang nạp engine".into(),
        AiState::Ready => "engine chạy và theo kịp".into(),
        AiState::NotConfigured(p) => because("chưa cấu hình", p),
        AiState::Fallback(p) => because("đang dùng tiếng dự phòng", p),
        AiState::Failed(p) => because("đã thôi thử trong phiên này", p),
    }
}
