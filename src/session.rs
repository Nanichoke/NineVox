//! Trạng thái của app, tách khỏi phần vẽ: cấu hình, hoàn tác, profile, đường tiếng, tự lưu.
//! Cửa sổ, tray và phím tắt đều đi qua đây, nên mọi nơi luôn thấy cùng một trạng thái.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::ai::Problem;
use crate::ai::host::{AiHost, AiState, AiView};
use crate::ai::library::{Library, ModelVoice, VoiceModel, same_dir};
use crate::ai::model::{ModelInfo, PluginFile, read_model};
use crate::ai::scout::{self, Folder, Places, Report};
use crate::audio::devices::{
    DeviceInfo, DeviceList, DeviceService, monitor_block, suggest_input, suggest_monitor,
    suggest_output,
};
use crate::audio::engine::{Engine, EngineConfig, Status, StreamInfo};
use crate::audio::monitor::MonitorStatus;
use crate::audio::stats::{Controls, Stats, signed_whole};
use crate::config::{self, Config, DeviceRef, Snapshot};
use crate::dsp::settings::{
    Compressor, Denoise, DspSettings, Eq, Gate, HighPass, Limiter, Stage, VoiceKind, VoiceMode,
};
use crate::i18n::{Lang, Text, t, text, tf};
use crate::logging::log;
use crate::logo::LogoState;
use crate::meters::Meters;
use crate::profile::{self, Profile, ProfileList, ProfileSettings};
use crate::recording::{RecordKind, RecordStatus};
use crate::setup::{self, Alert, Facts, Fix, Level, Stream};
use crate::soundtest;
use crate::undo::Undo;

const SAVE_DELAY: Duration = Duration::from_millis(500);
/// Khoảng cách tối thiểu giữa hai bản chụp cấu hình, để vài bản chụp phủ được một khoảng dài.
const SNAPSHOT_EVERY: Duration = Duration::from_secs(600);

/// Phần cấu hình mà Hoàn tác quay lại được. Thiết bị, engine AI, Mute, A/B và cài đặt app không nằm ở đây.
#[derive(Clone, PartialEq)]
struct Edit {
    settings: ProfileSettings,
    profiles: Vec<Profile>,
    active: Option<u32>,
    library: Library,
    model_dir: String,
}

impl Edit {
    fn of(config: &Config) -> Self {
        Self {
            settings: config.profile_settings(),
            profiles: config.profiles.clone(),
            active: config.active_profile,
            library: config.library.clone(),
            model_dir: config.ai.model_dir.clone(),
        }
    }
}

/// Một lần kiểm tra thư viện đang chạy ở luồng nền.
struct Scouting {
    job: scout::Job,
    report: Receiver<Report>,
}

/// Quan hệ giữa thông số đang chạy và profile áp dụng gần nhất.
#[derive(Debug, PartialEq)]
pub enum ProfileState<'a> {
    None,
    Saved(&'a Profile),
    Modified(&'a Profile),
}

/// Phần DSP mà mỗi trang khôi phục mặc định.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetScope {
    Noise,
    Eq,
    Dynamics,
}

/// Trạng thái nghe thử mà mọi nơi trong giao diện cùng hiện.
#[derive(Clone, Debug)]
pub enum MonitorView {
    Off,
    Opening,
    Listening(Box<StreamInfo>),
    /// Đã tự tắt vì lỗi; đường gửi Discord không liên quan.
    Failed(Text),
}

impl MonitorView {
    /// Đang bật hoặc đang mở: nút bấm lúc này là để tắt.
    pub fn is_on(&self) -> bool {
        matches!(self, Self::Opening | Self::Listening(_))
    }
}

pub struct Session {
    pub config: Config,
    path: PathBuf,
    saved: Config,
    /// Cấu hình ở lần `poll` trước, để biết khi nào người dùng ngừng chỉnh.
    seen: Config,
    changed_at: Option<Instant>,
    snapshot_at: Option<Instant>,
    undo: Undo<Edit>,
    controls: Arc<Controls>,
    devices: Option<DeviceService>,
    list: DeviceList,
    engine: Option<Engine>,
    /// Cấu hình đường tiếng lúc Start, để biết khi nào cần khởi động lại.
    started_with: Option<EngineConfig>,
    pub meters: Meters,
    /// Kết quả ghi thử của phiên trước, để đường dẫn file không biến mất khi bấm Stop.
    last_record: RecordStatus,
    /// Như trên, cho soundtest.
    last_soundtest: soundtest::Status,
    pub last_error: Option<Text>,
    pub notice: Option<Text>,
    /// Người dùng đang muốn nghe thử. Không nằm trong `config` nên không bao giờ được lưu.
    monitor_on: bool,
    /// Thiết bị nghe thử đã yêu cầu ở `engine`.
    monitor_id: Option<String>,
    /// Lý do lần nghe thử gần nhất bị tắt; bật lại thì xóa.
    monitor_error: Option<Text>,
    /// Lỗi nghe thử gần nhất từ lúc mở app, cho trang Chẩn đoán.
    pub last_monitor_error: Option<Text>,
    /// Lỗi nghe thử chưa được giao diện báo.
    monitor_alert: Option<Text>,
    /// Quản lý sidecar của giọng AI. Phiên trong test không có, nên không bao giờ mở tiến trình.
    ai: Option<AiHost>,
    /// Nơi được tìm khi engine hay model đổi chỗ. `None` trong test: không kiểm tra gì ở luồng nền.
    places: Option<Box<dyn Fn() -> Places>>,
    scouting: Option<Scouting>,
    /// Lần kiểm tra gần nhất đã xong là của danh sách nào, và kết quả.
    scouted: Option<scout::Job>,
    report: Report,
    /// Chuyện vừa xảy ra với thư viện mà giao diện chưa báo.
    library_alert: Option<Text>,
    /// Profile đang dùng lưu giọng AI bật, nhưng lúc mở app thì thư mục không mở được. Tìm lại được, và người dùng chưa
    /// làm gì khác, thì bật như profile đã lưu.
    resume_ai: bool,
    last_poll: Instant,
    /// Trạng thái giả để test giao diện lúc đang chạy mà không mở thiết bị.
    #[cfg(test)]
    pub fake: Option<(Status, Stats)>,
    #[cfg(test)]
    pub fake_monitor: Option<(MonitorView, Stats)>,
    #[cfg(test)]
    pub fake_soundtest: Option<soundtest::Status>,
    #[cfg(test)]
    pub fake_ai: Option<AiView>,
}

impl Session {
    /// `on_devices` được gọi từ luồng nền mỗi khi danh sách thiết bị đổi.
    pub fn open(path: PathBuf, on_devices: impl Fn() + Send + 'static) -> Self {
        let (config, note) = Config::load(&path);
        if let Some(note) = &note {
            log(note.for_log());
        }
        let was = config.dsp.voice;
        let mut session = Self::new(config, path);
        if was.is_on() && !session.config.dsp.voice.is_on() {
            log(if session.notice.is_some() {
                "Profile đang dùng lưu giọng AI bật nhưng engine hoặc model chưa dùng được: mở app thì tắt"
            } else {
                "Đổi giọng bật lúc đóng app nhưng profile đang dùng không lưu nó bật: mở app thì tắt"
            });
        }
        session.last_error = note;
        session.ai = Some(AiHost::start(session.controls()));
        session.places = Some(Box::new(Places::here));
        session.devices = Some(DeviceService::start(on_devices));
        session
    }

    /// Phiên không theo dõi thiết bị; dùng trực tiếp trong test.
    ///
    /// Đổi giọng chỉ bật sẵn khi profile đang dùng đã lưu nó bật, để không ai vào cuộc gọi mà quên mình đang đổi giọng.
    /// Giọng AI còn cần engine và model dùng được. Các thanh vẫn giữ như lúc đóng app.
    pub fn new(mut config: Config, path: PathBuf) -> Self {
        let mut notice = None;
        let mut resume_ai = false;
        config.remember_voice();
        if !voice_is_saved(&config) {
            config.dsp.voice.set_on(false);
        } else if config.dsp.voice.ai.enabled
            && let Some(problem) = config.ai.problem()
        {
            config.dsp.voice.set_on(false);
            let gone = [Problem::EngineFolderMissing, Problem::ModelFolderMissing];
            resume_ai = gone.contains(&problem);
            notice = Some(text!(
                "Giọng nữ AI đang tắt dù profile lưu nó bật: {}.",
                "The AI female voice is off although the profile has it on: {}.",
                problem.text()
            ));
        }
        let controls = Controls::new(&config.dsp, config.muted, config.bypass);
        controls.set_monitor_db(config.monitor.volume_db);
        Self {
            controls: Arc::new(controls),
            undo: Undo::new(Edit::of(&config)),
            saved: config.clone(),
            seen: config.clone(),
            config,
            path,
            changed_at: None,
            snapshot_at: None,
            devices: None,
            list: DeviceList::default(),
            engine: None,
            started_with: None,
            meters: Meters::default(),
            last_record: RecordStatus::Idle,
            last_soundtest: soundtest::Status::Idle,
            last_error: None,
            notice,
            monitor_on: false,
            monitor_id: None,
            monitor_error: None,
            last_monitor_error: None,
            monitor_alert: None,
            ai: None,
            places: None,
            scouting: None,
            scouted: None,
            report: Report::default(),
            library_alert: None,
            resume_ai,
            last_poll: Instant::now(),
            #[cfg(test)]
            fake: None,
            #[cfg(test)]
            fake_monitor: None,
            #[cfg(test)]
            fake_soundtest: None,
            #[cfg(test)]
            fake_ai: None,
        }
    }

    pub fn controls(&self) -> Arc<Controls> {
        self.controls.clone()
    }

    pub fn status(&self) -> Status {
        #[cfg(test)]
        if let Some((status, _)) = &self.fake {
            return status.clone();
        }
        self.engine.as_ref().map_or(Status::Stopped, Engine::status)
    }

    pub fn is_active(&self) -> bool {
        matches!(self.status(), Status::Starting | Status::Running { .. })
    }

    pub fn stats(&self) -> Option<&Stats> {
        #[cfg(test)]
        if let Some((_, stats)) = &self.fake {
            return Some(stats);
        }
        self.engine.as_ref().map(Engine::stats)
    }

    pub fn devices(&self) -> &DeviceList {
        &self.list
    }

    pub fn refresh_devices(&self) {
        if let Some(devices) = &self.devices {
            devices.refresh();
        }
    }

    /// Gọi đều đặn, kể cả khi cửa sổ ẩn. `busy` khi người dùng còn đang giữ chuột.
    pub fn poll(&mut self, busy: bool) {
        self.poll_devices();
        if let Status::Error(e) = self.status() {
            self.last_error = Some(e);
        }
        self.sync_monitor();
        self.sync_scout();
        self.commit(busy);
        self.sync_ai();
        if !busy && self.changed_at.is_some_and(|t| t.elapsed() >= SAVE_DELAY) {
            self.save_now();
        }
        let dt = self.last_poll.elapsed().as_secs_f32();
        self.last_poll = Instant::now();
        match &self.engine {
            Some(engine) => self.meters.update(engine.stats(), dt),
            None => self.meters = Meters::default(),
        }
    }

    fn poll_devices(&mut self) {
        let Some(devices) = &self.devices else {
            return;
        };
        let list = devices.snapshot();
        if list.generation == self.list.generation {
            return;
        }
        if list.default_changes != self.list.default_changes {
            let text = text!(
                "Windows vừa đổi thiết bị mặc định. NineVox vẫn giữ thiết bị bạn đã chọn.",
                "Windows just changed the default device. NineVox is keeping the devices you chose."
            );
            log(text.for_log());
            self.notice = Some(text);
        }
        if list.error.is_some() {
            self.last_error.clone_from(&list.error);
        }
        self.set_devices(list);
    }

    fn set_devices(&mut self, list: DeviceList) {
        // Chỉ đề xuất khi chưa từng chọn; không bao giờ thay lựa chọn đang có.
        if self.config.input.is_none() {
            self.config.input = suggest_input(&list.inputs).map(to_ref);
        }
        if self.config.output.is_none() {
            self.config.output = suggest_output(&list.outputs).map(to_ref);
        }
        if self.config.monitor.device.is_none() {
            let output = self.config.output.as_ref().map(|d| d.id.as_str());
            self.config.monitor.device = suggest_monitor(&list.outputs, output).map(to_ref);
        }
        self.list = list;
    }

    /// Đưa thay đổi của `config` tới đường tiếng, lịch sử hoàn tác và hàng chờ tự lưu.
    fn commit(&mut self, busy: bool) {
        self.config.remember_voice();
        // Khi vừa thả chuột thì `config` không đổi nữa, nhưng vẫn phải chốt bước hoàn tác.
        self.undo.track(Edit::of(&self.config), busy);
        if self.config == self.seen {
            return;
        }
        if self.config.dsp != self.seen.dsp {
            self.controls.params.store(&self.config.dsp);
            self.resume_ai &= self.config.dsp.voice == self.seen.dsp.voice;
        }
        self.controls.set_monitor_db(self.config.monitor.volume_db);
        self.seen = self.config.clone();
        self.changed_at = Some(Instant::now());
    }

    pub fn save_now(&mut self) {
        self.changed_at = None;
        if self.config == self.saved {
            return;
        }
        // Đánh dấu đã lưu cả khi lỗi để không thử lại liên tục; lần đổi sau sẽ thử tiếp.
        let previous = std::mem::replace(&mut self.saved, self.config.clone());
        if self
            .snapshot_at
            .is_none_or(|t| t.elapsed() > SNAPSHOT_EVERY)
        {
            // Chụp bản trước khi sửa: đó là bản người dùng muốn quay về khi chỉnh hỏng.
            self.snapshot_at = Some(Instant::now());
            if let Err(e) = Snapshot::take(&previous, &self.path) {
                log(&format!("Không chụp được cấu hình: {e}"));
            }
        }
        if let Err(e) = self.config.save(&self.path) {
            let text = text!(
                "Không lưu được cấu hình: {e}",
                "Could not save the configuration: {e}"
            );
            log(text.for_log());
            self.last_error = Some(text);
        }
    }

    // --- Hoàn tác ---

    pub fn can_undo(&self) -> bool {
        self.undo.can_undo()
    }

    pub fn undo(&mut self) {
        // Vừa chỉnh xong mà chưa kịp chốt thì chính nó là thứ phải quay lại.
        self.commit(false);
        if let Some(Edit {
            settings,
            profiles,
            active,
            library,
            model_dir,
        }) = self.undo.undo()
        {
            self.apply_settings(settings);
            self.config.profiles = profiles;
            self.config.active_profile = active;
            self.config.library = library;
            self.config.ai.model_dir = model_dir;
            self.commit(false);
        }
    }

    fn apply_settings(&mut self, settings: ProfileSettings) {
        self.config.dsp = settings.dsp;
        self.config.latency_mode = settings.latency_mode;
        self.config.buffer_ms = settings.buffer_ms;
    }

    // --- Mute, A/B ---

    pub fn set_muted(&mut self, muted: bool) {
        self.config.muted = muted;
        self.controls.muted.store(muted, Relaxed);
    }

    pub fn set_bypass(&mut self, bypass: bool) {
        self.config.bypass = bypass;
        self.controls.bypass.store(bypass, Relaxed);
    }

    /// Lấy lại trạng thái mà phím tắt hoặc tray đã đổi thẳng trên đường tiếng.
    pub fn sync_switches(&mut self) {
        self.config.muted = self.controls.muted.load(Relaxed);
        self.config.bypass = self.controls.bypass.load(Relaxed);
    }

    // --- Đường tiếng ---

    fn engine_config(&self) -> Option<EngineConfig> {
        let (input, output) = (self.config.input.as_ref()?, self.config.output.as_ref()?);
        Some(EngineConfig {
            input_id: input.id.clone(),
            output_id: output.id.clone(),
            mode: self.config.latency_mode,
            buffer_ms: self.config.buffer_ms,
            period_override: None,
            auto_step_back: true,
        })
    }

    pub fn can_start(&self) -> bool {
        self.config.input.is_some() && self.config.output.is_some()
    }

    pub fn start(&mut self) {
        // Dọn phiên cũ (có thể đang ở trạng thái lỗi) trước khi mở phiên mới. Sidecar thì để nguyên, vì khởi động lại
        // đường tiếng không đụng tới engine; không Start được thì lần `poll` kế tiếp sẽ đóng nó.
        self.stop_audio();
        let Some(engine_config) = self.engine_config() else {
            return;
        };
        if let (Some(input), Some(output)) = (&self.config.input, &self.config.output) {
            log(&format!("Start: \"{}\" -> \"{}\"", input.name, output.name));
        }
        self.last_error = None;
        self.notice = None;
        self.resume_ai = false;
        self.started_with = Some(engine_config.clone());
        self.engine = Some(Engine::start(engine_config, self.controls.clone()));
    }

    /// Dừng hẳn đường tiếng và sidecar của giọng AI.
    pub fn stop(&mut self) {
        self.stop_audio();
        self.sync_ai();
    }

    /// Dừng đường tiếng; giữ lại kết quả ghi thử, kể cả bản bị dừng giữa chừng.
    fn stop_audio(&mut self) {
        self.started_with = None;
        self.monitor_on = false;
        self.monitor_id = None;
        if let Some(mut engine) = self.engine.take() {
            engine.stop();
            let record = engine.record_status();
            if !matches!(record, RecordStatus::Idle) {
                self.last_record = record;
            }
            let soundtest = engine.soundtest_status();
            if !matches!(soundtest, soundtest::Status::Idle) {
                self.last_soundtest = soundtest;
            }
        }
    }

    pub fn toggle_stream(&mut self) {
        if self.is_active() {
            self.stop();
        } else {
            self.start();
        }
    }

    /// Khởi động lại để áp dụng thiết bị hay độ trễ mới; đang nghe thử thì nghe tiếp.
    pub fn restart(&mut self) {
        let listening = self.monitor_on;
        self.start();
        self.monitor_on = listening && self.engine.is_some();
    }

    // --- Nghe thử ---

    /// Vì sao lúc này không nghe thử được. Không tính việc đường tiếng chưa chạy.
    fn monitor_problem(&self) -> Option<Text> {
        let Some(chosen) = &self.config.monitor.device else {
            return Some(text!(
                "Chưa chọn tai nghe để nghe thử",
                "Choose the headphones to listen with first"
            ));
        };
        let output = self.config.output.as_ref().map(|d| d.id.as_str());
        let outputs = &self.list.outputs;
        // Chưa có danh sách thì để việc mở thiết bị tự trả lời.
        let device = outputs.iter().find(|d| d.id == chosen.id);
        if device.is_none() && self.list.generation > 0 {
            return Some(text!(
                "\"{}\" không kết nối. Cắm lại hoặc chọn thiết bị khác",
                "\"{}\" is not connected. Reconnect it or choose another device",
                chosen.name
            ));
        }
        let block = match device {
            Some(device) => monitor_block(device, output, outputs),
            None => None,
        };
        block.map(|b| {
            let reason = b.reason();
            text!(
                "\"{}\" {reason}. Hãy chọn tai nghe",
                "\"{}\" {reason}. Choose your headphones instead",
                chosen.name
            )
        })
    }

    fn fail_monitor(&mut self, error: Text) {
        self.monitor_on = false;
        log(&format!("Nghe thử đã tắt: {}", error.for_log()));
        self.last_monitor_error = Some(error.clone());
        self.monitor_alert = Some(error.clone());
        self.monitor_error = Some(error);
    }

    /// Bật hoặc tắt nghe thử. Bật khi đường tiếng đang dừng thì Start trước. Tắt không bao giờ đụng
    /// tới đường tiếng.
    pub fn set_monitor(&mut self, on: bool) {
        self.monitor_error = None;
        if !on {
            self.monitor_on = false;
        } else if let Some(problem) = self.monitor_problem() {
            self.fail_monitor(problem);
        } else {
            if !self.is_active() {
                if !self.can_start() {
                    self.fail_monitor(text!(
                        "Chọn micro và đầu ra ở trang Thiết bị trước",
                        "Select a microphone and output on the Devices page first"
                    ));
                    return;
                }
                self.start();
            }
            self.monitor_on = true;
        }
        self.sync_monitor();
    }

    /// Lỗi vừa làm nghe thử tắt; mỗi lỗi chỉ trả về một lần.
    pub fn take_monitor_alert(&mut self) -> Option<Text> {
        self.monitor_alert.take()
    }

    /// Lần mở app sau có bật sẵn đổi giọng không.
    pub fn voice_returns(&self) -> bool {
        voice_is_saved(&self.config)
    }

    /// Như công tắc ở trang Voice changer: đi qua thông số DSP nên Undo và dấu `*` của profile hoạt động như thường.
    /// Bật lại đúng giọng đang chọn, DSP hay AI.
    pub fn toggle_voice(&mut self) {
        let voice = &mut self.config.dsp.voice;
        voice.set_on(!voice.is_on());
    }

    // --- Giọng AI ---

    /// Báo cho luồng quản lý sidecar biết người dùng đang muốn gì. Không chờ gì.
    fn sync_ai(&self) {
        if let Some(ai) = &self.ai {
            let voice = &self.config.dsp.voice.ai;
            ai.set(&self.config.ai, voice, self.is_active());
        }
    }

    pub fn ai_view(&self) -> AiView {
        #[cfg(test)]
        if let Some(view) = &self.fake_ai {
            return view.clone();
        }
        self.ai.as_ref().map(AiHost::view).unwrap_or_default()
    }

    /// Kiểm tra lại engine và mọi model, và mở lại sidecar nếu nó đã bị tắt vì hỏng nhiều lần.
    pub fn retry_ai(&mut self) {
        if let Some(ai) = &self.ai {
            ai.retry();
        }
        self.scouted = None;
    }

    // --- Thư viện giọng ---

    fn scout_job(&self) -> scout::Job {
        let models = &self.config.library.models;
        scout::Job {
            engine_dir: self.config.ai.engine_dir.clone(),
            models: models
                .iter()
                .map(|m| (m.id, m.dir.clone(), m.bytes))
                .collect(),
        }
    }

    /// Nhận kết quả kiểm tra thư viện, và bắt đầu lượt mới khi danh sách đã khác. Không chờ gì.
    fn sync_scout(&mut self) {
        if let Some(scouting) = &self.scouting {
            let report = match scouting.report.try_recv() {
                Ok(report) => Some(report),
                Err(TryRecvError::Disconnected) => None,
                Err(TryRecvError::Empty) => return,
            };
            self.scouted = self.scouting.take().map(|s| s.job);
            if let Some(report) = report {
                self.learn(report);
            }
        }
        let job = self.scout_job();
        if let Some(places) = &self.places
            && self.scouted.as_ref() != Some(&job)
        {
            let report = scout::start(job.clone(), places());
            self.scouting = Some(Scouting { job, report });
        }
    }

    /// Ghi nhận dung lượng từng model, và cập nhật thư mục đã dời chỗ. Đây không phải thao tác của người dùng nên không
    /// thành bước hoàn tác, và hoàn tác cũng không đưa đường dẫn cũ trở lại.
    fn learn(&mut self, report: Report) {
        let models = report.models.iter();
        let sizes: Vec<(u32, u64)> = models
            .clone()
            .filter_map(|(id, f)| Some((*id, f.found.as_ref().ok()?.bytes)))
            .collect();
        let moves: Vec<(&str, &str)> = models
            .filter_map(|(_, f)| Some((&*f.dir, f.moved.as_deref()?)))
            .collect();
        let mut moved = Vec::new();
        for (old, new) in &moves {
            if let Some(model) = self.config.library.at_dir(old) {
                let name = model.title(None);
                let what = text!("Model \"{name}\"", "The model \"{name}\"");
                moved.push((what, (*old).to_owned(), (*new).to_owned()));
            }
        }
        let update = |library: &mut Library, model_dir: &mut String| {
            for (id, bytes) in &sizes {
                if let Some(model) = library.find_mut(*id) {
                    model.bytes = *bytes;
                }
            }
            for (old, new) in &moves {
                let dirs = library.models.iter_mut().map(|m| &mut m.dir);
                for dir in dirs.chain([&mut *model_dir]) {
                    if same_dir(dir, old) {
                        *dir = (*new).into();
                    }
                }
            }
        };
        update(&mut self.config.library, &mut self.config.ai.model_dir);
        self.undo
            .rewrite(|edit| update(&mut edit.library, &mut edit.model_dir));

        let engine = report.engine.as_ref();
        if let Some((old, new)) = engine.and_then(|f| Some((&f.dir, f.moved.as_ref()?)))
            && same_dir(&self.config.ai.engine_dir, old)
        {
            let what = text!("Engine giọng AI", "The AI voice engine");
            moved.push((what, old.clone(), new.clone()));
            self.config.ai.engine_dir.clone_from(new);
        }
        self.tell_moved(&moved);
        self.report = report;
        self.resume_saved_voice();
    }

    /// Báo những thư mục vừa tìm lại được: tên, đường dẫn cũ và mới. Nhiều thư mục cùng đổi chỗ thì gộp thành một câu.
    /// Đường dẫn mới chỉ hiện trên màn hình; log chỉ ghi ổ đĩa.
    fn tell_moved(&mut self, moved: &[(Text, String, String)]) {
        let drive = |dir: &str| dir.chars().next().unwrap_or('?');
        for (what, old, new) in moved {
            log(&format!(
                "Tìm lại được thư mục đã đổi chỗ: {} (ổ {} -> {})",
                what.for_log(),
                drive(old),
                drive(new)
            ));
        }
        let text = match moved {
            [] => return,
            [(what, _, new)] => text!(
                "{what} đã đổi chỗ. NineVox đã cập nhật đường dẫn thành {new}.",
                "{what} has moved. NineVox updated its path to {new}."
            ),
            [(a, ..), (b, ..)] => text!(
                "{a} và {b} đã đổi chỗ. NineVox đã cập nhật cả hai đường dẫn; xem ở trang Đổi giọng.",
                "{a} and {b} have moved. NineVox updated both paths; see the Voice changer page."
            ),
            [(a, ..), (b, ..), more @ ..] => text!(
                "{a}, {b} và {} thư mục khác đã đổi chỗ. NineVox đã cập nhật các đường dẫn; xem ở trang Đổi giọng.",
                "{a}, {b}, and {} more have moved. NineVox updated the paths; see the Voice changer page.",
                more.len()
            ),
        };
        self.notice = Some(text.clone());
        self.library_alert = Some(text);
    }

    /// Xem `resume_ai`. Chỉ khi chưa Start và chưa có thay đổi nào, để không bao giờ đổi giọng của người đang nói.
    fn resume_saved_voice(&mut self) {
        let config = &self.config;
        let engine = self.engine_folder().is_some_and(|f| f.found.is_ok());
        let model = config.active_model().and_then(|m| self.model_info(m.id));
        if !self.resume_ai || !engine || model.is_none() {
            return;
        }
        self.resume_ai = false;
        if !self.is_active() && !self.undo.can_undo() && voice_is_saved_as_ai(&self.config) {
            self.config.dsp.voice.set_on(true);
            self.undo = Undo::new(Edit::of(&self.config));
            log("Đã bật lại giọng AI như profile đang dùng đã lưu");
        }
    }

    /// Chuyện vừa xảy ra với thư viện; mỗi chuyện chỉ trả về một lần.
    pub fn take_library_alert(&mut self) -> Option<Text> {
        self.library_alert.take()
    }

    /// Đặt thẳng kết quả kiểm tra, để test giao diện không cần luồng nền.
    #[cfg(test)]
    pub fn show_report(&mut self, report: Report) {
        self.report = report;
    }

    /// Lần kiểm tra gần nhất của thư mục engine. `None`: chưa chọn, hoặc đang kiểm tra.
    pub fn engine_folder(&self) -> Option<&Folder<PluginFile>> {
        let dir = &self.config.ai.engine_dir;
        self.report.engine.as_ref().filter(|f| f.dir == *dir)
    }

    /// Lần kiểm tra gần nhất của một model. `None`: đang kiểm tra.
    pub fn model_folder(&self, id: u32) -> Option<&Folder<ModelInfo>> {
        let dir = &self.config.library.find(id)?.dir;
        let mut folders = self.report.models.iter();
        let (_, folder) = folders.find(|(other, f)| *other == id && f.dir == *dir)?;
        Some(folder)
    }

    pub fn model_info(&self, id: u32) -> Option<&ModelInfo> {
        self.model_folder(id)?.found.as_ref().ok()
    }

    pub fn model_title(&self, model: &VoiceModel) -> String {
        let own = self.model_info(model.id).map(|info| &*info.name);
        model.title(own)
    }

    /// Model khác trong thư viện có cùng tên và cùng dung lượng: gần như chắc là hai bản của một model.
    pub fn twin_of(&self, id: u32) -> Option<&VoiceModel> {
        let mine = self.model_info(id)?;
        let mut others = self.config.library.models.iter().filter(|m| m.id != id);
        others.find(|m| {
            self.model_info(m.id)
                .is_some_and(|info| (&info.name, info.bytes) == (&mine.name, mine.bytes))
        })
    }

    /// Kiểm tra thư mục vừa chọn. Trả về thông tin model, hoặc lý do không nhận.
    fn read_picked(&self, dir: &str, except: Option<u32>) -> Result<ModelInfo, Text> {
        let refuse = |problem: Problem| {
            text!(
                "Không thêm được model: {}",
                "The model was not added: {}",
                problem.text()
            )
        };
        let info = read_model(dir).map_err(refuse)?;
        // So cả đường dẫn đã giải liên kết, để một thư mục không vào thư viện hai lần dưới hai cách viết.
        let real = info.path.parent();
        let known = self.config.library.models.iter().find(|m| {
            let folder = self.model_info(m.id).and_then(|i| i.path.parent());
            same_dir(&m.dir, dir) || (folder.is_some() && folder == real)
        });
        match known.filter(|m| Some(m.id) != except) {
            Some(known) => Err(text!(
                "Thư mục này đã có trong thư viện: \"{}\"",
                "This folder is already in the library: \"{}\"",
                self.model_title(known)
            )),
            None => Ok(info),
        }
    }

    /// Thêm model ở `dir` vào thư viện; không chép file nào. Model đầu tiên được chọn luôn, còn lại thì giọng đang dùng
    /// không đổi. Trả về câu thông báo.
    pub fn add_model(&mut self, dir: &str) -> Result<Text, Text> {
        let info = self.read_picked(dir, None)?;
        let library = &self.config.library.models;
        let titles: Vec<String> = library.iter().map(|m| self.model_title(m)).collect();
        let same = |m: &&VoiceModel| {
            let own = self.model_info(m.id).map(|i| &*i.name);
            m.bytes == info.bytes && own.is_none_or(|own| own == info.name)
        };
        let twin = library.iter().find(same).map(|m| self.model_title(m));
        // Hai model cùng tên thì tên thứ hai có thêm số, để nhìn vào danh sách là phân biệt được.
        let numbered = (2..).map(|n| format!("{} ({n})", info.name));
        let name = numbered.into_iter().find(|name| !titles.contains(name));
        let name = name.filter(|_| titles.contains(&info.name));

        let profiles = &self.config.profiles;
        let mentioned = profiles.iter().filter_map(|p| p.settings.ai_model);
        let model = self.config.library.add(dir, mentioned)?;
        model.bytes = info.bytes;
        model.voice.fit(&info.voices);
        model.name = name.unwrap_or_default();
        model.sanitize();
        let (id, title) = (model.id, model.title(Some(&info.name)));
        if self.config.active_model().is_none() {
            self.select_model(id);
        }
        Ok(match twin {
            Some(twin) => text!(
                "Đã thêm \"{title}\". Tên và dung lượng giống hệt \"{twin}\": có thể là cùng một model ở hai chỗ.",
                "Added \"{title}\". Its name and size match \"{twin}\", so it may be the same model in two places."
            ),
            None => text!("Đã thêm \"{title}\".", "Added \"{title}\"."),
        })
    }

    /// Trỏ một mục của thư viện tới thư mục khác, giữ tên, ghi chú và các thanh của nó.
    pub fn relink_model(&mut self, id: u32, dir: &str) -> Result<Text, Text> {
        let info = self.read_picked(dir, Some(id))?;
        let active = self.config.active_model().map(|m| m.id);
        let gone = || {
            text!(
                "Model không còn trong thư viện",
                "The model is no longer in the library"
            )
        };
        let model = self.config.library.find_mut(id).ok_or_else(gone)?;
        model.dir = dir.trim().into();
        model.bytes = info.bytes;
        let title = model.title(Some(&info.name));
        if active == Some(id) {
            self.config.ai.model_dir.clone_from(&model.dir);
        }
        Ok(text!(
            "Đã cập nhật thư mục của \"{title}\".",
            "Updated the folder of \"{title}\"."
        ))
    }

    /// Dùng model này, với đúng giọng và các thanh của lần dùng trước.
    pub fn select_model(&mut self, id: u32) {
        self.config.remember_voice();
        let Some(model) = self.config.library.find(id) else {
            return;
        };
        let (dir, mut voice) = (model.dir.clone(), model.voice);
        if let Some(info) = self.model_info(id) {
            voice.fit(&info.voices);
        }
        voice.apply(&mut self.config.dsp.voice.ai);
        self.config.ai.model_dir = dir;
    }

    pub fn edit_model(&mut self, id: u32, name: &str, source: &str) {
        if let Some(model) = self.config.library.find_mut(id) {
            (model.name, model.source) = (name.into(), source.into());
            model.sanitize();
        }
    }

    pub fn toggle_favorite(&mut self, id: u32) {
        if let Some(model) = self.config.library.find_mut(id) {
            model.favorite = !model.favorite;
        }
    }

    /// Chỉ bỏ khỏi danh sách; không đụng tới file nào trên đĩa.
    pub fn remove_model(&mut self, id: u32) {
        if self.config.active_model().is_some_and(|m| m.id == id) {
            self.config.ai.model_dir.clear();
        }
        self.config.library.models.retain(|m| m.id != id);
    }

    /// Ở B, người nghe đang nhận giọng của AI chứ không phải tiếng dự phòng.
    pub fn ai_is_heard(&self) -> bool {
        self.controls.ai.heard.load(Relaxed)
    }

    /// Một cụm ngắn cho đầu trang và tray khi giọng AI đang bật lúc tiếng đang chạy.
    pub fn ai_brief(&self) -> Option<&'static str> {
        if !self.config.dsp.voice.ai.enabled || !matches!(self.status(), Status::Running { .. }) {
            return None;
        }
        let view = self.ai_view();
        let real = view.info.is_none_or(|info| info.real);
        Some(match view.state {
            AiState::Ready if !real => t!("AI chưa kết nối", "AI not connected"),
            AiState::Ready if self.ai_is_heard() => t!("giọng nữ AI", "AI voice"),
            AiState::Off | AiState::Loading | AiState::Ready => t!("AI đang nạp", "AI loading"),
            AiState::Fallback(_) if self.config.dsp.voice.ai.dsp_fallback => {
                t!("dự phòng DSP", "DSP fallback")
            }
            AiState::Fallback(_) => t!("AI dự phòng", "AI fallback"),
            AiState::NotConfigured(p) if p.is_choice() => t!("AI chưa cài", "AI not set up"),
            AiState::NotConfigured(_) => t!("AI thiếu file", "AI files missing"),
            AiState::Failed(_) => t!("AI lỗi", "AI error"),
        })
    }

    /// Giọng AI đang bật mà người nghe không nhận được nó, và chờ thêm cũng không tự có.
    pub fn ai_needs_care(&self) -> bool {
        let view = self.ai_view();
        self.ai_brief().is_some()
            && match view.state {
                AiState::Off | AiState::Loading => false,
                AiState::Ready => view.info.is_some_and(|info| !info.real),
                AiState::Fallback(_) | AiState::NotConfigured(_) | AiState::Failed(_) => true,
            }
    }

    /// Tiếng ở B khi giọng AI không chạy được.
    pub fn ai_fallback(&self) -> &'static str {
        let voice = &self.config.dsp.voice;
        match voice.mode {
            _ if !voice.ai.dsp_fallback => t!("giọng của bạn đã xử lý", "your processed voice"),
            VoiceMode::Deep => t!("giọng trầm DSP", "the DSP deep voice"),
            VoiceMode::Female => t!("giọng nữ DSP", "the DSP female voice"),
        }
    }

    fn ai_alert(&self) -> Option<Alert> {
        if !self.config.dsp.voice.ai.enabled || !self.is_active() {
            return None;
        }
        let (level, problem) = match self.ai_view().state {
            AiState::Off | AiState::Loading | AiState::Ready => return None,
            AiState::Fallback(problem) => (Level::Warning, problem),
            AiState::NotConfigured(problem) | AiState::Failed(problem) => (Level::Error, problem),
        };
        let text = tf!(
            "Giọng nữ AI không chạy: {}. Người nghe đang nhận {}.",
            "The AI female voice is not running: {}. Listeners are getting {}.",
            problem.text(),
            self.ai_fallback()
        );
        Some(Alert::new(level, Fix::OpenVoice, text))
    }

    pub fn toggle_monitor(&mut self) {
        self.set_monitor(!self.monitor_on);
    }

    /// Đưa mong muốn của người dùng tới `engine`, và lấy lỗi của nó về. Chỉ gửi khi có thay đổi.
    fn sync_monitor(&mut self) {
        let status = self.status();
        if self.monitor_on {
            match &status {
                Status::Starting => return,
                Status::Running { .. } => {}
                Status::Error(e) => self.fail_monitor(text!(
                    "Đường tiếng không chạy được: {e}",
                    "The audio could not run: {e}"
                )),
                Status::Stopped => self.monitor_on = false,
            }
        }
        if self.monitor_on && self.monitor_id.is_some() {
            let status = self.engine.as_ref().map(Engine::monitor_status);
            let same = self.monitor_id == self.config.monitor.device.as_ref().map(|d| d.id.clone());
            if let Some(MonitorStatus::Error(e)) = status
                && same
            {
                self.fail_monitor(e);
            }
        }
        // Đổi sang thiết bị không dùng được: tắt kèm lý do, không quay về thiết bị cũ.
        if self.monitor_on
            && self.monitor_id != self.config.monitor.device.as_ref().map(|d| d.id.clone())
            && let Some(problem) = self.monitor_problem()
        {
            self.fail_monitor(problem);
        }
        let device = &self.config.monitor.device;
        let wanted = device
            .as_ref()
            .filter(|_| self.monitor_on)
            .map(|d| d.id.clone());
        if wanted == self.monitor_id {
            return;
        }
        if let Some(engine) = &self.engine {
            match device.as_ref().filter(|_| self.monitor_on) {
                Some(d) => log(&format!(
                    "Bật nghe thử: \"{}\", {} dB",
                    d.name,
                    signed_whole(self.config.monitor.volume_db.into())
                )),
                None => log("Tắt nghe thử"),
            }
            engine.set_monitor(wanted.clone());
            self.monitor_id = wanted;
        }
    }

    pub fn monitor(&self) -> MonitorView {
        #[cfg(test)]
        if let Some((view, _)) = &self.fake_monitor {
            return view.clone();
        }
        if !self.monitor_on {
            return match &self.monitor_error {
                Some(e) => MonitorView::Failed(e.clone()),
                None => MonitorView::Off,
            };
        }
        match self.engine.as_ref().map(Engine::monitor_status) {
            Some(MonitorStatus::Listening(info)) => MonitorView::Listening(info),
            // Lỗi sẽ được `sync_monitor` nhận ở lần `poll` kế tiếp.
            _ => MonitorView::Opening,
        }
    }

    /// Thống kê riêng của nhánh nghe thử.
    pub fn monitor_stats(&self) -> Option<&Stats> {
        #[cfg(test)]
        if let Some((_, stats)) = &self.fake_monitor {
            return Some(stats);
        }
        self.engine.as_ref().map(Engine::monitor_stats)
    }

    /// Thiết bị hoặc độ trễ đã đổi so với lúc Start; chỉ có hiệu lực khi khởi động lại.
    pub fn needs_restart(&self) -> bool {
        let (Some(old), Some(new)) = (&self.started_with, self.engine_config()) else {
            return false;
        };
        self.is_active()
            && (old.input_id != new.input_id
                || old.output_id != new.output_id
                || old.mode != new.mode
                || old.buffer_ms != new.buffer_ms)
    }

    pub fn record_status(&self) -> RecordStatus {
        match self.engine.as_ref().map(Engine::record_status) {
            None | Some(RecordStatus::Idle) => self.last_record.clone(),
            Some(current) => current,
        }
    }

    pub fn record(&self, kind: RecordKind) {
        if let Some(engine) = &self.engine {
            engine.record(config::recordings_dir(), kind);
        }
    }

    // --- Soundtest bàn phím ---

    pub fn soundtest_status(&self) -> soundtest::Status {
        #[cfg(test)]
        if let Some(status) = &self.fake_soundtest {
            return status.clone();
        }
        match self.engine.as_ref().map(Engine::soundtest_status) {
            None | Some(soundtest::Status::Idle) => self.last_soundtest.clone(),
            Some(current) => current,
        }
    }

    /// Đếm ngược rồi ghi. Mute không ảnh hưởng tới file.
    pub fn record_soundtest(&self, seconds: u32, label: &str) {
        // Luồng ghi chốt thông số ngay khi nhận việc, nên thứ vừa đổi phải tới trước, không đợi lần `poll` kế tiếp.
        self.controls.params.store(&self.config.dsp);
        if let Some(engine) = &self.engine {
            let request = soundtest::Request {
                seconds,
                countdown: soundtest::COUNTDOWN,
                label: label.into(),
            };
            engine.record_soundtest(config::recordings_dir(), request);
        }
    }

    pub fn stop_soundtest(&self) {
        if let Some(engine) = &self.engine {
            engine.stop_soundtest();
        }
    }

    /// Các khâu sẽ xử lý tiếng trong file nếu ghi soundtest lúc này. Rỗng: file là bản trung thực.
    pub fn soundtest_stages(&self) -> Vec<Stage> {
        if self.config.bypass {
            Vec::new()
        } else {
            self.config.dsp.coloring()
        }
    }

    /// Profile đang dùng là loại để thu tiếng nguyên bản, kể cả khi thông số đã bị chỉnh khác bản đã lưu.
    pub fn uses_soundtest_profile(&self) -> bool {
        match self.profile_state() {
            ProfileState::Saved(p) | ProfileState::Modified(p) => p.settings.is_faithful(),
            ProfileState::None => false,
        }
    }

    /// Profile để thu tiếng nguyên bản, nếu còn giữ.
    pub fn soundtest_profile(&self) -> Option<&Profile> {
        let mut profiles = self.config.profiles.iter();
        profiles.find(|p| p.settings.is_faithful())
    }

    // --- Profile ---

    pub fn profile_state(&self) -> ProfileState<'_> {
        let active = self.config.active_profile;
        match active.and_then(|id| self.config.profiles.find(id)) {
            None => ProfileState::None,
            Some(p) if p.settings.matches(&self.config.profile_settings()) => {
                ProfileState::Saved(p)
            }
            Some(p) => ProfileState::Modified(p),
        }
    }

    pub fn apply_profile(&mut self, id: u32) -> Option<String> {
        let profile = self.config.profiles.find(id)?;
        let (name, mut settings) = (profile.name.clone(), profile.settings);
        self.config.remember_voice();
        let mine = ModelVoice::of(&self.config.dsp.voice.ai);
        let known = settings.ai_model.map(|id| self.config.library.find(id));
        match known {
            // Các thanh AI trong profile không dùng AI không có nghĩa gì: model đang chọn giữ thanh của nó.
            _ if !settings.dsp.voice.ai.chosen => mine.apply(&mut settings.dsp.voice.ai),
            Some(Some(model)) => self.config.ai.model_dir.clone_from(&model.dir),
            Some(None) => {
                // Giọng số 5 của model đã mất không phải giọng số 5 của model đang chọn.
                mine.apply(&mut settings.dsp.voice.ai);
                self.library_alert = Some(text!(
                    "Model mà profile \"{name}\" dùng không còn trong thư viện, nên giọng AI giữ model đang chọn. Lưu lại profile để dùng model này.",
                    "The model used by the profile \"{name}\" is no longer in the library, so the AI voice keeps the current model. Save the profile again to use this one."
                ));
            }
            None => {}
        }
        self.apply_settings(settings);
        self.config.active_profile = Some(id);
        Some(name)
    }

    pub fn next_profile(&mut self) -> Option<String> {
        let id = self
            .config
            .profiles
            .next_after(self.config.active_profile)?;
        self.apply_profile(id)
    }

    /// Lưu thông số đang chạy thành profile mới và dùng luôn profile đó.
    pub fn create_profile(&mut self, name: &str) -> Result<(), Text> {
        let settings = self.config.profile_settings();
        self.config.active_profile = Some(self.config.profiles.create(name, settings)?);
        Ok(())
    }

    /// Ghi thông số đang chạy đè lên profile đang dùng.
    pub fn save_to_active(&mut self) {
        let settings = self.config.profile_settings();
        let active = self.config.active_profile;
        let mut profiles = self.config.profiles.iter_mut();
        if let Some(p) = profiles.find(|p| Some(p.id) == active) {
            p.settings = settings;
        }
    }

    pub fn delete_profile(&mut self, id: u32) {
        self.config.profiles.delete(id);
        if self.config.active_profile == Some(id) {
            // Thông số đang chạy giữ nguyên; chỉ không còn gắn với profile nào.
            self.config.active_profile = None;
        }
    }

    /// Thêm profile từ JSON, chưa áp dụng. Trả về câu thông báo.
    pub fn import_profile(&mut self, json: &str) -> Result<Text, Text> {
        let file = profile::import(json)?;
        let name = self.config.profiles.free_name(&file.name);
        self.config.profiles.create(&name, file.settings)?;
        let note = if file.adjusted {
            text!(
                " Vài số ngoài khoảng đã được đưa về mức hợp lệ.",
                " Some out-of-range values were adjusted."
            )
        } else {
            Text::default()
        };
        Ok(text!(
            "Đã nhập profile \"{name}\".{note}",
            "Imported the profile \"{name}\".{note}"
        ))
    }

    /// Thêm lại profile khởi đầu nào đang thiếu, với tên theo ngôn ngữ đang dùng. Profile mang tên ở
    /// ngôn ngữ kia vẫn tính là đang có. Trả về số profile đã thêm.
    pub fn restore_starters(&mut self) -> usize {
        let mut added = 0;
        for (name, settings) in profile::starters(&self.config.dsp) {
            let profiles = &mut self.config.profiles;
            let taken = |lang| profiles.check_name(name.get(lang), None).is_err();
            if !taken(Lang::Vi) && !taken(Lang::En) {
                added += usize::from(profiles.create(name.as_str(), settings).is_ok());
            }
        }
        added
    }

    // --- Khôi phục ---

    pub fn reset(&mut self, scope: ResetScope) {
        let dsp: &mut DspSettings = &mut self.config.dsp;
        match scope {
            ResetScope::Noise => {
                dsp.denoise = Denoise::default();
                dsp.high_pass = HighPass::default();
                dsp.gate = Gate::default();
            }
            ResetScope::Eq => dsp.eq = Eq::default(),
            ResetScope::Dynamics => {
                dsp.compressor = Compressor::default();
                dsp.limiter = Limiter::default();
            }
        }
    }

    pub fn snapshots(&self) -> Vec<Snapshot> {
        Snapshot::list(&self.path)
    }

    /// Lấy lại thông số, profile và thiết bị từ bản chụp. Mute, A/B, nghe thử và cài đặt app giữ nguyên.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), Text> {
        let mut old = snapshot.read().ok_or_else(|| {
            text!(
                "Bản chụp này không đọc được",
                "This snapshot could not be read"
            )
        })?;
        // Bản hiện tại cũng được chụp lại, nên khôi phục nhầm vẫn quay về được.
        let _ = Snapshot::take(&self.config, &self.path);
        self.config.remember_voice();
        self.keep_library(&mut old);
        self.config = Config {
            muted: self.config.muted,
            bypass: self.config.bypass,
            app: self.config.app.clone(),
            // Có thể đang nghe: không tự đổi chỗ phát hay làm tiếng to lên đột ngột.
            monitor: self.config.monitor.clone(),
            // Thuộc về máy này, và đổi nó là nạp lại engine ngay lúc đang nói.
            ai: self.config.ai.clone(),
            library: self.config.library.clone(),
            ..old
        };
        Ok(())
    }

    /// Bản chụp có thư viện riêng của nó. Thư viện hiện tại được giữ, nên đổi các số model trong `old` thành số hiện tại
    /// của đúng thư mục đó, và chỉ lấy các thanh giọng AI cũ khi chúng thuộc về model đang chọn.
    fn keep_library(&self, old: &mut Config) {
        let now = &self.config;
        let ids: Vec<(u32, u32)> = old
            .library
            .models
            .iter()
            .filter_map(|m| Some((m.id, now.library.at_place(&m.dir)?.id)))
            .collect();
        let current = |id: u32| ids.iter().find(|(old, _)| *old == id).map(|(_, now)| *now);
        for profile in &mut old.profiles {
            let model = &mut profile.settings.ai_model;
            // Không còn: số 0 không thuộc về model nào, nên áp profile sẽ báo chứ không lấy nhầm model.
            *model = model.map(|id| current(id).unwrap_or(0));
        }
        let was = old.active_model().and_then(|m| current(m.id));
        if was.is_none() || was != now.active_model().map(|m| m.id) {
            ModelVoice::of(&now.dsp.voice.ai).apply(&mut old.dsp.voice.ai);
        }
    }

    // --- Tóm tắt trạng thái ---

    pub fn logo_state(&self) -> LogoState {
        match self.status() {
            Status::Error(_) => LogoState::Error,
            Status::Stopped | Status::Starting => LogoState::Stopped,
            Status::Running { .. } if self.config.muted => LogoState::Muted,
            Status::Running { .. } if self.config.bypass => LogoState::Bypass,
            Status::Running { .. } => LogoState::Running,
        }
    }

    /// Trạng thái bằng chữ cạnh logo. Giọng đang bị đổi thì luôn nói rõ, dù đang mở trang nào.
    pub fn state_text(&self) -> String {
        let state = self.logo_state();
        let voice = &self.config.dsp.voice;
        if state != LogoState::Running || !voice.is_on() {
            return state.label().into();
        }
        let name = match voice.kind() {
            VoiceKind::Dsp(VoiceMode::Deep) => t!("giọng trầm", "deep voice"),
            VoiceKind::Dsp(VoiceMode::Female) => t!("giọng nữ DSP", "female voice"),
            VoiceKind::Ai => self.ai_brief().unwrap_or_default(),
        };
        format!("{} · {name}", state.label())
    }

    pub fn facts(&self) -> Facts<'_> {
        Facts {
            list: &self.list,
            input: self.config.input.as_ref(),
            output: self.config.output.as_ref(),
            stream: match self.status() {
                Status::Stopped => Stream::Stopped,
                Status::Starting => Stream::Starting,
                Status::Running { .. } => Stream::Running,
                Status::Error(_) => Stream::Failed,
            },
            signal: self.meters.has_signal(),
        }
    }

    /// Mọi việc cần người dùng để ý, quan trọng nhất trước.
    pub fn alerts(&self) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let status = self.status();
        if let Status::Error(e) = &status {
            alerts.push(Alert::new(Level::Error, Fix::OpenDevices, e.clone()));
        } else if let Some(e) = &self.last_error {
            alerts.push(Alert::new(Level::Error, Fix::OpenSettings, e.clone()));
        }
        alerts.extend(setup::device_alerts(&self.facts()));
        alerts.extend(self.ai_alert());
        if self.needs_restart() {
            alerts.push(Alert::new(
                Level::Warning,
                Fix::Restart,
                t!(
                    "Thiết bị hoặc độ trễ đã đổi. Khởi động lại đường tiếng để áp dụng.",
                    "The devices or latency changed. Restart the audio to apply."
                ),
            ));
        }
        if let Status::Running {
            stepped_back: true,
            mode,
            ..
        } = &status
        {
            alerts.push(Alert::new(
                Level::Warning,
                Fix::OpenDevices,
                tf!(
                    "Tiếng bị ngắt nhiều lần nên NineVox đã tự lùi về \"{}\" cho phiên này.",
                    "The audio kept dropping out, so NineVox switched to \"{}\" for this session.",
                    mode.label()
                ),
            ));
        }
        if self.meters.output_clipping() {
            alerts.push(Alert::new(
                Level::Error,
                Fix::OpenOverview,
                t!(
                    "Đầu ra vừa bị chặn cứng (clipping). Hãy giảm Output gain.",
                    "The output just clipped. Lower the output gain."
                ),
            ));
        }
        if self.meters.input_too_loud() {
            alerts.push(Alert::new(
                Level::Warning,
                Fix::OpenOverview,
                t!(
                    "Đầu vào quá lớn: giảm Input gain hoặc nói xa micro hơn.",
                    "The input is too loud: lower the input gain or move away from the mic."
                ),
            ));
        } else if self.meters.speech_too_quiet()
            && (self.config.dsp.denoise.enabled || self.config.dsp.gate.enabled)
        {
            alerts.push(Alert::new(
                Level::Warning,
                Fix::OpenOverview,
                t!(
                    "Giọng vào đang nhỏ: tăng Input gain để khử noise và gate nhận giọng tốt hơn.",
                    "Your voice is quiet: raise the input gain so noise reduction and the gate detect it better."
                ),
            ));
        }
        alerts
    }

    /// Dừng tiếng, đóng sidecar và lưu cấu hình trước khi thoát.
    pub fn close(&mut self) {
        self.stop();
        if let Some(ai) = &mut self.ai {
            ai.close();
        }
        self.commit(false);
        self.save_now();
    }
}

/// Profile đang dùng có lưu loại đổi giọng đang bật, DSP hay AI, ở trạng thái bật không.
fn voice_is_saved(config: &Config) -> bool {
    let now = &config.dsp.voice;
    (now.enabled && active_settings(config).is_some_and(|s| s.dsp.voice.enabled))
        || (now.ai.enabled && voice_is_saved_as_ai(config))
}

fn voice_is_saved_as_ai(config: &Config) -> bool {
    active_settings(config).is_some_and(|s| s.dsp.voice.ai.enabled)
}

fn active_settings(config: &Config) -> Option<&ProfileSettings> {
    let profile = config.profiles.find(config.active_profile?)?;
    Some(&profile.settings)
}

pub fn to_ref(device: &DeviceInfo) -> DeviceRef {
    DeviceRef {
        id: device.id.clone(),
        name: device.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::engine::Info;
    use crate::ai::model::fixtures;
    use crate::ai::{AiSetup, EngineChoice};
    use crate::audio::latency::LatencyMode;
    use crate::audio::stats::Controls;
    use crate::dsp::settings::{DeepVoice, EqPreset, ParamReader, export_bands, import_bands};
    use crate::i18n::set_lang;
    use crate::test_util::TempDir;

    fn session(name: &str) -> (Session, TempDir) {
        let dir = TempDir::new(name);
        let path = dir.0.join("config.json");
        (Session::new(Config::fresh(), path), dir)
    }

    fn heard(controls: &Controls) -> DspSettings {
        let mut s = DspSettings::default();
        controls.params.load(&mut ParamReader::default(), &mut s);
        s
    }

    #[test]
    fn undo_covers_sliders_imports_and_reset() {
        let (mut s, _dir) = session("ses-undo");
        let start = s.config.dsp;

        // Kéo thanh: nhiều khung hình, một bước.
        for db in [-1.0, -2.0, -3.0] {
            s.config.dsp.output_gain_db = db;
            s.poll(true);
        }
        s.poll(false);
        let dragged = s.config.dsp;

        let bands = import_bands(&export_bands(&EqPreset::Gaming.tone().bands())).unwrap();
        s.config.dsp.eq.edit_bands(bands);
        s.poll(false);
        let imported = s.config.dsp;

        s.config.dsp.gate.threshold_db = -33.0;
        s.poll(false);
        let gate = s.config.dsp;
        s.reset(ResetScope::Noise);
        s.poll(false);
        assert_eq!(s.config.dsp.gate, Gate::default());
        assert_eq!(s.config.dsp.eq, imported.eq, "chỉ đổi trang được chọn");

        for expected in [gate, imported, dragged, start] {
            s.undo();
            assert_eq!(s.config.dsp, expected);
            assert_eq!(heard(&s.controls), expected, "đường tiếng nhận ngay");
        }
        assert!(!s.can_undo());
    }

    #[test]
    fn undo_covers_presets_simple_sliders_and_the_manual_peq() {
        let (mut s, _dir) = session("ses-undo-eq");
        let mut steps = vec![s.config.dsp];
        let mut change = |s: &mut Session, edit: &dyn Fn(&mut Eq)| {
            edit(&mut s.config.dsp.eq);
            s.poll(false);
            steps.push(s.config.dsp);
        };
        change(&mut s, &|eq| eq.select(EqPreset::Gaming));
        change(&mut s, &|eq| eq.tone.warmth = 50.0);
        change(&mut s, &|eq| eq.select(EqPreset::Bright));
        change(&mut s, &|eq| {
            let mut bands = eq.bands();
            bands[3].gain_db = 12.0;
            eq.edit_bands(bands);
        });
        change(&mut s, &|eq| eq.select(EqPreset::Warm));
        steps.pop();
        for expected in steps.into_iter().rev() {
            s.undo();
            assert_eq!(s.config.dsp, expected);
            assert_eq!(heard(&s.controls).eq.bands(), expected.eq.bands());
        }
        assert!(!s.can_undo());
    }

    /// Bật, đổi hướng, chọn preset, kéo thanh: tới đường tiếng ngay, và mỗi thao tác là một bước hoàn tác.
    #[test]
    fn undo_covers_the_voice_changer() {
        let (mut s, _dir) = session("ses-voice");
        assert!(!s.config.dsp.voice.enabled, "bản mới cài phải tắt");
        let mut steps = vec![s.config.dsp];
        let mut change = |s: &mut Session, edit: &dyn Fn(&mut Session)| {
            edit(s);
            s.poll(false);
            assert_eq!(heard(&s.controls), s.config.dsp, "đường tiếng nhận ngay");
            steps.push(s.config.dsp);
        };
        change(&mut s, &Session::toggle_voice);
        change(&mut s, &|s| {
            s.config.dsp.voice.deep = DeepVoice::presets()[2].1
        });
        change(&mut s, &|s| s.config.dsp.voice.mode = VoiceMode::Female);
        change(&mut s, &|s| s.config.dsp.voice.female.pitch = 9.5);
        change(&mut s, &Session::toggle_voice);
        assert_eq!(steps.pop(), Some(s.config.dsp));
        for expected in steps.into_iter().rev() {
            s.undo();
            assert_eq!(s.config.dsp, expected);
            assert_eq!(heard(&s.controls), expected);
        }
        assert!(!s.can_undo());
    }

    /// Voice changer đi theo profile: sang Game thì tắt, về profile đã lưu lúc bật thì bật lại đúng giọng.
    #[test]
    fn profiles_carry_the_voice_changer() {
        let (mut s, _dir) = session("ses-voice-prof");
        s.toggle_voice();
        s.config.dsp.voice.deep.depth = 80.0;
        s.poll(false);
        s.create_profile("Giọng trầm").unwrap();
        let mine = s.config.active_profile.unwrap();
        for id in s.config.profiles.iter().map(|p| p.id).collect::<Vec<_>>() {
            s.apply_profile(id).unwrap();
            s.poll(false);
            assert_eq!(heard(&s.controls).voice.enabled, id == mine, "{id}");
        }
        s.apply_profile(mine).unwrap();
        s.poll(false);
        assert_eq!(heard(&s.controls).voice.deep.depth, 80.0);

        // Đóng rồi mở lại: đúng như lúc đóng, và trạng thái hiện ra ngay khi chạy.
        s.close();
        let mut again = Session::new(Config::load(&s.path).0, s.path.clone());
        assert!(again.config.dsp.voice.enabled);
        assert_eq!(again.state_text(), again.logo_state().label());
        again.fake = Some(crate::ui::tests::running("Mic"));
        assert!(again.state_text().ends_with("· giọng trầm"));
        again.config.bypass = true;
        assert!(!again.state_text().contains("giọng trầm"), "A là giọng gốc");
    }

    /// Mở app không tự bật đổi giọng, trừ khi profile đang dùng đã lưu nó bật.
    #[test]
    fn opening_the_app_never_turns_the_voice_on_by_itself() {
        let (mut s, _dir) = session("ses-voice-open");
        let game = s.config.profiles[0].id;
        for active in [None, Some(game)] {
            s.config.active_profile = active;
            s.config.dsp.voice.enabled = true;
            s.config.dsp.voice.deep.depth = 85.0;
            s.poll(false);
            assert!(!s.voice_returns());
            s.close();
            let again = Session::new(Config::load(&s.path).0, s.path.clone());
            assert!(!again.config.dsp.voice.enabled, "{active:?}");
            assert!(!heard(&again.controls).voice.enabled);
            assert_eq!(again.config.dsp.voice.deep.depth, 85.0, "thanh giữ nguyên");
            assert!(!again.can_undo());
        }
        s.save_to_active();
        assert!(s.voice_returns());
        s.close();
        let again = Session::new(Config::load(&s.path).0, s.path.clone());
        assert!(again.config.dsp.voice.enabled);
    }

    /// Giọng AI chỉ bật sẵn khi profile đã lưu chính nó, và engine với model còn dùng được.
    #[test]
    fn opening_the_app_never_starts_a_broken_or_unsaved_ai_voice() {
        let (mut s, dir) = session("ses-ai-open");
        let model = dir.0.join("model");
        s.config.ai.engine_dir = fixtures::plugin(&dir.0.join("engine"));
        s.config.ai.model_dir = fixtures::model(&model);
        let reopen = |s: &mut Session| {
            s.poll(false);
            s.close();
            Session::new(Config::load(&s.path).0, s.path.clone())
        };
        let voice = |s: &Session| (heard(&s.controls).voice.is_on(), s.notice.is_some());

        s.toggle_voice();
        s.create_profile("Trầm").unwrap();
        s.config.dsp.voice.choose(VoiceKind::Ai);
        assert!(s.config.dsp.voice.ai.enabled && !s.config.dsp.voice.enabled);
        assert_eq!(
            voice(&reopen(&mut s)),
            (false, false),
            "profile lưu giọng trầm, không phải AI"
        );
        s.save_to_active();
        assert!(s.voice_returns());
        let mut again = reopen(&mut s);
        assert_eq!(voice(&again), (true, false));
        assert!(heard(&again.controls).voice.ai.enabled);

        std::fs::remove_file(model.join("pitch_estimator.bin")).unwrap();
        let again = reopen(&mut again);
        assert_eq!(
            voice(&again),
            (false, true),
            "model hỏng: giọng thường, và nói lý do"
        );
        assert_eq!(
            again.config.dsp.voice.kind(),
            VoiceKind::Ai,
            "lựa chọn vẫn giữ"
        );
        assert!(again.voice_returns() || !again.config.dsp.voice.is_on());

        // Kênh thử không cần file nào.
        s.config.ai = AiSetup {
            engine: EngineChoice::Passthrough,
            ..Default::default()
        };
        assert_eq!(voice(&reopen(&mut s)), (true, false));
    }

    #[test]
    fn undo_and_profiles_cover_the_ai_voice_but_not_its_engine() {
        let (mut s, _dir) = session("ses-ai-undo");
        let start = s.config.dsp;
        let mut change = |edit: &dyn Fn(&mut Session)| {
            edit(&mut s);
            s.poll(false);
            assert_eq!(heard(&s.controls), s.config.dsp, "tới đường tiếng ngay");
        };
        change(&|s| s.config.dsp.voice.choose(VoiceKind::Ai));
        change(&Session::toggle_voice);
        change(&|s| s.config.dsp.voice.ai.pitch = 13.0);
        change(&|s| s.config.dsp.voice.ai.speaker = 7);
        change(&|s| s.config.ai.engine_dir = "E:/engine".into());
        s.undo();
        assert_eq!(
            (s.config.dsp.voice.ai.speaker, s.config.dsp.voice.ai.pitch),
            (1, 13.0)
        );
        assert_eq!(s.config.ai.engine_dir, "E:/engine");
        s.create_profile("AI").unwrap();
        let mine = s.config.active_profile.unwrap();
        for id in s.config.profiles.iter().map(|p| p.id).collect::<Vec<_>>() {
            s.apply_profile(id).unwrap();
            s.poll(false);
            assert_eq!(heard(&s.controls).voice.is_on(), id == mine, "{id}");
        }
        s.undo();
        while s.can_undo() {
            s.undo();
        }
        assert_eq!(s.config.dsp, start);
    }

    #[test]
    fn restoring_a_snapshot_keeps_the_ai_folders() {
        let (mut s, _dir) = session("ses-ai-snap");
        s.poll(false);
        Snapshot::take(&s.config, &s.path).unwrap();
        s.config.ai.model_dir = "E:/model".into();
        s.config.dsp.output_gain_db = 2.0;
        let old = s.snapshots()[0].clone();
        s.restore(&old).unwrap();
        assert_eq!(s.config.dsp.output_gain_db, 0.0);
        assert_eq!(s.config.ai.model_dir, "E:/model");
    }

    /// Hai model hợp lệ, khác tên và khác dung lượng.
    fn two_models(dir: &TempDir) -> (String, String) {
        let (a, b) = (dir.0.join("a"), dir.0.join("b"));
        let dirs = (fixtures::model(&a), fixtures::model(&b));
        let toml = fixtures::TOML.replace("Model thử", "Model hai");
        std::fs::write(b.join("thu.toml"), toml + "\n[voice.7]\nname = \"bảy\"\n").unwrap();
        dirs
    }

    /// Chờ luồng nền kiểm tra xong đúng danh sách hiện tại.
    fn scout(s: &mut Session, places: Places) {
        s.places = Some(Box::new(move || places.clone()));
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.scouted.as_ref() != Some(&s.scout_job()) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
            s.poll(false);
        }
    }

    fn ids(s: &Session) -> Vec<u32> {
        s.config.library.models.iter().map(|m| m.id).collect()
    }

    #[test]
    fn library_actions_never_touch_the_model_files() {
        let (mut s, dir) = session("ses-lib");
        let (a, b) = two_models(&dir);
        let files = || {
            let read = |dir: &str| std::fs::read_dir(dir).unwrap().flatten().count();
            (read(&a), read(&b))
        };
        let before = files();
        assert!(s.add_model(&a).unwrap().as_str().contains("Model thử"));
        assert_eq!(s.config.ai.model_dir, a, "model đầu tiên được chọn luôn");
        s.add_model(&b).unwrap();
        assert_eq!(
            s.config.ai.model_dir, a,
            "model sau không đổi giọng đang dùng"
        );
        s.poll(false);

        // Cùng thư mục, viết kiểu khác: không thêm bản ghi trùng.
        scout(&mut s, Places::default());
        let again = a.to_uppercase().replace('\\', "/") + "/";
        assert!(s.add_model(&again).unwrap_err().as_str().contains("đã có"));
        // Thư mục hỏng, thiếu, hay trỏ ra ngoài máy: từ chối kèm lý do, danh sách không đổi.
        let broken = dir.0.join("hong");
        fixtures::model(&broken);
        std::fs::write(broken.join("pitch_estimator.bin"), "").unwrap();
        let broken = broken.to_str().unwrap();
        for bad in [broken, r"\\may-khac\model", r"..\model", r"Z:\khong\co", ""] {
            let before = s.config.clone();
            assert!(s.add_model(bad).is_err(), "{bad}");
            assert_eq!(s.config, before);
        }
        assert_eq!(ids(&s), [1, 2]);

        s.edit_model(2, "  Giọng   sáng ", "https://example.com, CC BY-NC");
        s.toggle_favorite(2);
        s.select_model(2);
        s.poll(false);
        let model = s.config.active_model().unwrap();
        assert_eq!(s.model_title(model), "Giọng sáng");
        assert_eq!(model.source(), "https://example.com, CC BY-NC");
        assert!(model.favorite);
        let reopened = Config::parse(&serde_json::to_string(&s.config).unwrap()).unwrap();
        assert_eq!(reopened, (s.config.clone(), vec![]));

        s.remove_model(2);
        s.poll(false);
        assert_eq!((ids(&s), &*s.config.ai.model_dir), (vec![1], ""));
        assert_eq!(files(), before, "bỏ khỏi thư viện không xóa file");
        s.undo();
        assert_eq!((ids(&s), &*s.config.ai.model_dir), (vec![1, 2], &*b));
        assert_eq!(
            s.model_title(s.config.active_model().unwrap()),
            "Giọng sáng"
        );
    }

    #[test]
    fn the_same_model_in_two_places_is_allowed_with_a_warning() {
        let (mut s, dir) = session("ses-lib-doi");
        let (one, two) = (dir.0.join("mot"), dir.0.join("hai"));
        s.add_model(&fixtures::model(&one)).unwrap();
        scout(&mut s, Places::default());
        let told = s.add_model(&fixtures::model(&two)).unwrap();
        assert!(told.as_str().contains("cùng một model"), "{told}");
        scout(&mut s, Places::default());
        let titles = s.config.library.models.iter().map(|m| s.model_title(m));
        assert_eq!(titles.collect::<Vec<_>>(), ["Model thử", "Model thử (2)"]);
        assert_eq!(s.twin_of(1).unwrap().id, 2);
        assert_eq!(
            s.model_folder(1).unwrap().bytes,
            Some(s.config.library.models[0].bytes)
        );
    }

    /// Mỗi model giữ giọng và các thanh riêng: đổi qua lại, hoàn tác, đổi profile và mở lại app đều ra đúng.
    #[test]
    fn every_model_keeps_its_own_settings() {
        let (mut s, dir) = session("ses-lib-thanh");
        let (a, b) = two_models(&dir);
        s.add_model(&a).unwrap();
        s.add_model(&b).unwrap();
        s.config.dsp.voice.choose(VoiceKind::Ai);
        s.poll(false);
        let set = |s: &mut Session, speaker, pitch, formant| {
            let ai = &mut s.config.dsp.voice.ai;
            (ai.speaker, ai.pitch, ai.formant) = (speaker, pitch, formant);
            (ai.intonation, ai.neighbors) = (0.5, speaker);
            s.poll(false);
        };
        let get = |s: &Session| {
            let ai = &s.config.dsp.voice.ai;
            assert_eq!(heard(&s.controls).voice.ai, *ai, "tới đường tiếng ngay");
            (
                ai.speaker,
                ai.pitch,
                ai.formant,
                ai.intonation,
                ai.neighbors,
            )
        };
        set(&mut s, 0, 11.5, -0.5);
        s.select_model(2);
        s.poll(false);
        assert_eq!(
            get(&s),
            (1, 10.0, 0.0, 1.0, 0),
            "model chưa chỉnh thì ở mặc định"
        );
        set(&mut s, 7, 4.0, 1.5);
        for _ in 0..3 {
            s.select_model(1);
            s.poll(false);
            assert_eq!(get(&s), (0, 11.5, -0.5, 0.5, 0));
            s.select_model(2);
            s.poll(false);
            assert_eq!(get(&s), (7, 4.0, 1.5, 0.5, 7));
        }
        // Chọn lại chính nó không đổi gì. Hoàn tác việc chọn thì cả model lẫn các thanh cùng quay lại.
        let before = s.config.clone();
        s.select_model(2);
        assert_eq!(s.config, before);
        s.undo();
        assert_eq!(
            (&*s.config.ai.model_dir, get(&s)),
            (&*a, (0, 11.5, -0.5, 0.5, 0))
        );

        s.close();
        let mut again = Session::new(Config::load(&s.path).0, s.path.clone());
        assert_eq!(again.config, s.config);
        again.select_model(2);
        again.poll(false);
        assert_eq!(get(&again), (7, 4.0, 1.5, 0.5, 7));
    }

    /// Profile nhớ model và các thanh của nó. Profile không dùng AI thì không đụng tới chúng, và model đã mất thì nói ra
    /// chứ không lấy nhầm model khác.
    #[test]
    fn profiles_refer_to_library_models_safely() {
        let (mut s, dir) = session("ses-lib-profile");
        let (a, b) = two_models(&dir);
        s.add_model(&a).unwrap();
        s.add_model(&b).unwrap();
        s.config.dsp.voice.choose(VoiceKind::Ai);
        s.config.dsp.voice.set_on(true);
        s.config.dsp.voice.ai.pitch = 12.0;
        s.create_profile("Model một").unwrap();
        let mine = s.config.active_profile.unwrap();
        s.select_model(2);
        s.config.dsp.voice.ai.pitch = 5.0;
        s.poll(false);
        assert!(matches!(s.profile_state(), ProfileState::Modified(_)));

        let game = s.config.profiles[0].id;
        s.apply_profile(game).unwrap();
        s.poll(false);
        assert!(!s.config.dsp.voice.is_on(), "Game luôn tắt đổi giọng");
        assert_eq!(
            (&*s.config.ai.model_dir, s.config.dsp.voice.ai.pitch),
            (&*b, 5.0)
        );
        assert!(matches!(s.profile_state(), ProfileState::Saved(_)));

        s.apply_profile(mine).unwrap();
        s.poll(false);
        assert_eq!(
            (&*s.config.ai.model_dir, s.config.dsp.voice.ai.pitch),
            (&*a, 12.0)
        );
        assert!(s.config.dsp.voice.ai.enabled);
        assert!(matches!(s.profile_state(), ProfileState::Saved(_)));
        assert_eq!(s.config.library.find(2).unwrap().voice.pitch, 5.0);

        s.select_model(2);
        s.remove_model(1);
        s.poll(false);
        assert_eq!(s.take_library_alert(), None);
        s.apply_profile(mine).unwrap();
        s.poll(false);
        let told = s.take_library_alert().unwrap();
        assert!(told.as_str().contains("không còn trong thư viện"), "{told}");
        assert_eq!(
            (&*s.config.ai.model_dir, s.config.dsp.voice.ai.pitch),
            (&*b, 5.0)
        );
        // Model mới không nhận lại số cũ, nên profile kia không bỗng trỏ sang nó.
        s.add_model(&a).unwrap();
        assert_eq!(ids(&s), [2, 3]);
    }

    /// Ổ `E:` giả đã thành ổ khác. Tên thư mục không có thật nên không phụ thuộc máy chạy test.
    const LOST: &str = r"E:\ninevox-test-khong-co-that";
    const LOST_TAIL: &str = "ninevox-test-khong-co-that";

    /// Cấu hình của người dùng 0.5.0 mà cả engine lẫn model đã sang ổ khác, và profile đang dùng lưu AI bật.
    fn moved_drive(name: &str) -> (Session, TempDir) {
        let (mut s, dir) = session(name);
        s.config.ai.engine_dir = format!(r"{LOST}\engine");
        s.config.ai.model_dir = format!(r"{LOST}\model\jvs");
        s.config.dsp.voice.choose(VoiceKind::Ai);
        s.config.dsp.voice.set_on(true);
        s.config.dsp.voice.ai.pitch = 12.0;
        s.create_profile("AI").unwrap();
        s.close();
        let config = Config::load(&s.path).0;
        assert_eq!(config.library.models.len(), 1);
        (Session::new(config, s.path.clone()), dir)
    }

    fn drive(dir: &TempDir, name: &str) -> PathBuf {
        let drive = dir.0.join(name);
        fixtures::plugin(&drive.join(LOST_TAIL).join("engine"));
        fixtures::model(&drive.join(LOST_TAIL).join(r"model\jvs"));
        drive
    }

    #[test]
    fn folders_that_changed_drives_are_updated_without_asking() {
        let (mut s, dir) = moved_drive("ses-lib-doi-o");
        assert!(!s.config.dsp.voice.is_on() && s.notice.is_some());
        let new = drive(&dir, "D").join(LOST_TAIL);
        let places = Places {
            drives: vec![dir.0.join("D")],
            near: vec![],
        };
        scout(&mut s, places.clone());
        let text = |path: PathBuf| path.to_str().unwrap().to_owned();
        assert_eq!(s.config.ai.engine_dir, text(new.join("engine")));
        assert_eq!(s.config.ai.model_dir, text(new.join(r"model\jvs")));
        assert_eq!(s.config.library.models[0].dir, s.config.ai.model_dir);
        assert!(s.config.library.models[0].bytes > 0);
        let told = s.take_library_alert().unwrap();
        for what in ["Model \"jvs\"", "Engine giọng AI", "cả hai"] {
            assert!(told.as_str().contains(what), "một câu cho cả hai: {told}");
        }
        assert!(s.take_library_alert().is_none());
        assert!(!s.can_undo(), "không phải thao tác của người dùng");
        assert!(s.config.dsp.voice.ai.enabled, "profile đã lưu nó bật");
        assert_eq!(s.config.dsp.voice.ai.pitch, 12.0);

        // Chỉ một thư mục đổi chỗ thì nói luôn đường dẫn mới.
        s.config.ai.engine_dir = format!(r"{LOST}\engine");
        scout(&mut s, places.clone());
        let told = s.take_library_alert().unwrap();
        assert!(told.as_str().contains(LOST_TAIL), "{told}");

        // Đã chỉnh gì đó trước khi tìm ra thì hoàn tác vẫn chạy, nhưng không đưa đường dẫn chết trở lại, và không tự bật.
        let (mut s, _old) = moved_drive("ses-lib-doi-o-2");
        s.config.dsp.output_gain_db = 2.0;
        s.poll(false);
        scout(&mut s, places);
        assert!(!s.config.dsp.voice.is_on());
        let model_dir = s.config.ai.model_dir.clone();
        assert!(!model_dir.starts_with(LOST));
        s.undo();
        assert_eq!(s.config.dsp.output_gain_db, 0.0);
        assert_eq!(s.config.ai.model_dir, model_dir);
        assert_eq!(s.config.library.models[0].dir, model_dir);
        s.close();
        let saved = std::fs::read_to_string(&s.path).unwrap();
        assert!(!saved.contains(r"E:\\ninevox-test"), "đã lưu đường dẫn mới");
    }

    #[test]
    fn several_possible_folders_wait_for_the_user() {
        let (mut s, dir) = moved_drive("ses-lib-nhieu");
        let places = Places {
            drives: vec![drive(&dir, "D"), drive(&dir, "F")],
            near: vec![],
        };
        let before = s.config.clone();
        scout(&mut s, places);
        assert_eq!(s.config, before, "không đoán");
        assert!(s.take_library_alert().is_none() && !s.config.dsp.voice.is_on());
        assert_eq!(s.engine_folder().unwrap().candidates.len(), 2);
        let found = s.model_folder(1).unwrap().candidates.clone();
        assert_eq!(found.len(), 2);
        assert!(s.model_info(1).is_none());

        // Người dùng tự chọn một gợi ý: mục cũ giữ tên, số và các thanh.
        s.edit_model(1, "Của tôi", "");
        s.relink_model(1, &found[1]).unwrap();
        s.poll(false);
        let model = s.config.active_model().unwrap();
        assert_eq!(
            (model.id, &*model.name, &*model.dir),
            (1, "Của tôi", &*found[1])
        );
        assert_eq!(model.voice.pitch, 12.0);
        assert!(s.relink_model(1, r"Z:\khong\co").is_err());
    }

    /// Bản chụp ghi model bằng số của thư viện hồi đó: đổi sang số hiện tại của đúng thư mục, kể cả khi đã dời ổ.
    #[test]
    fn restoring_a_snapshot_keeps_the_library_and_remaps_its_models() {
        let (mut s, dir) = session("ses-lib-snap");
        let mut old = Config::fresh_for(Lang::Vi);
        old.library.add(r"E:\m\mot", [].into_iter()).unwrap();
        old.library.add(r"E:\m\da-xoa", [].into_iter()).unwrap();
        old.ai.model_dir = r"E:\m\mot".into();
        old.dsp.voice.choose(VoiceKind::Ai);
        old.dsp.voice.ai.pitch = 3.0;
        for (name, id) in [("một", 1), ("đã xóa", 2)] {
            let mut settings = old.profile_settings();
            settings.ai_model = Some(id);
            old.profiles.create(name, settings).unwrap();
        }
        // Tên có giờ cũ, để bản chụp mà mỗi lần khôi phục tự tạo không đè lên nó.
        let file = dir.0.join("snapshots").join("config-20261229-214545.json");
        old.save(&file).unwrap();
        let snapshot = s.snapshots().remove(0);

        s.config.library.add(r"D:\m\khac", [].into_iter()).unwrap();
        s.config.library.add(r"D:\m\mot", [].into_iter()).unwrap();
        s.config.ai.model_dir = r"D:\m\khac".into();
        s.config.dsp.voice.ai.pitch = 9.0;
        s.poll(false);
        let library = s.config.library.clone();
        s.restore(&snapshot).unwrap();
        s.poll(false);
        assert_eq!(s.config.library, library);
        assert_eq!(s.config.ai.model_dir, r"D:\m\khac");
        assert_eq!(
            s.config.dsp.voice.ai.pitch, 9.0,
            "thanh cũ là của model khác"
        );
        let used: Vec<_> = s.config.profiles[4..]
            .iter()
            .map(|p| p.settings.ai_model)
            .collect();
        assert_eq!(used, [Some(2), Some(0)]);

        s.select_model(2);
        s.restore(&snapshot).unwrap();
        s.poll(false);
        assert_eq!(
            s.config.dsp.voice.ai.pitch, 3.0,
            "đúng model đó thì lấy lại thanh cũ"
        );
    }

    /// Đầu trang, tray và cảnh báo nói đúng thứ người nghe đang nhận, và không gọi kênh thử là giọng AI.
    #[test]
    fn the_ai_state_is_told_as_it_is() {
        let (mut s, _dir) = session("ses-ai-state");
        s.config.dsp.voice.choose(VoiceKind::Ai);
        s.toggle_voice();
        assert_eq!(s.ai_brief(), None, "chưa Start");
        s.fake = Some(crate::ui::tests::running("Mic"));
        let info = |real| Info {
            name: "thử".into(),
            real,
            latency: 1800,
            latency_reported: true,
        };
        let crashed = Problem::Crashed;
        for (state, real, heard, brief, alerts) in [
            (AiState::Loading, true, false, "AI đang nạp", 0),
            (AiState::Ready, true, false, "AI đang nạp", 0),
            (AiState::Ready, true, true, "giọng nữ AI", 0),
            (AiState::Ready, false, true, "AI chưa kết nối", 0),
            (AiState::Fallback(crashed), true, false, "AI dự phòng", 1),
            (AiState::Failed(crashed), true, false, "AI lỗi", 1),
            (
                AiState::NotConfigured(Problem::ModelNotChosen),
                true,
                false,
                "AI chưa cài",
                1,
            ),
            (
                AiState::NotConfigured(Problem::ModelFolderMissing),
                true,
                false,
                "AI thiếu file",
                1,
            ),
        ] {
            s.controls.ai.heard.store(heard, Relaxed);
            s.fake_ai = Some(AiView {
                state,
                info: Some(info(real)),
                ..Default::default()
            });
            assert_eq!(s.ai_brief(), Some(brief), "{state:?}");
            assert!(s.state_text().ends_with(brief), "{}", s.state_text());
            let alert = s.ai_alert();
            assert_eq!(usize::from(alert.is_some()), alerts, "{state:?}");
            assert_eq!(s.ai_needs_care(), alerts == 1 || !real, "{state:?}");
            if let Some(alert) = alert {
                assert!(
                    alert.text.contains("giọng của bạn đã xử lý"),
                    "{}",
                    alert.text
                );
                s.config.dsp.voice.ai.dsp_fallback = true;
                assert!(s.ai_alert().unwrap().text.contains("giọng trầm DSP"));
                if state == AiState::Fallback(crashed) {
                    assert_eq!(s.ai_brief(), Some("dự phòng DSP"));
                }
                s.config.dsp.voice.ai.dsp_fallback = false;
            }
        }
        s.set_bypass(true);
        assert!(!s.state_text().contains("AI"), "A là giọng gốc");
        s.set_bypass(false);
        s.toggle_voice();
        assert_eq!((s.ai_brief(), s.ai_alert()), (None, None));
        assert!(!s.ai_needs_care(), "đang tắt thì không có gì phải lo");
    }

    /// Bản chụp của 0.3.1 được quy đổi đúng một lần dù khôi phục, lưu, chụp lại rồi mở lại.
    #[test]
    fn old_snapshots_restore_without_converting_twice() {
        let (mut s, dir) = session("ses-snap-v4");
        let old = include_str!("../tests/data/config-0.3.1.json");
        let snapshots = dir.0.join("snapshots");
        std::fs::create_dir_all(&snapshots).unwrap();
        std::fs::write(snapshots.join("config-20261229-214545.json"), old).unwrap();
        s.poll(false);
        let before = s.config.dsp;

        let snapshot = s.snapshots().pop().unwrap();
        s.restore(&snapshot).unwrap();
        s.poll(false);
        let restored = s.config.clone();
        assert_eq!(restored.dsp.eq.tone, EqPreset::Warm.tone());
        let edited = restored.profiles[0].settings.dsp.eq.tone;
        assert_eq!((edited.clarity, edited.presence), (25.0, 28.0));
        s.close();
        assert_eq!(Config::load(&s.path), (restored.clone(), None));

        // Khôi phục lại đúng bản đó lần nữa cũng ra cùng kết quả, và vẫn hoàn tác được.
        s.restore(&snapshot).unwrap();
        s.poll(false);
        assert_eq!(s.config, restored);
        s.undo();
        assert_eq!(s.config.dsp, before);
        assert_eq!(
            std::fs::read_to_string(snapshots.join("config-20261229-214545.json")).unwrap(),
            old
        );
    }

    #[test]
    fn undo_covers_profile_actions() {
        let (mut s, _dir) = session("ses-prof");
        s.config.dsp.input_gain_db = 7.0;
        s.poll(false);
        s.create_profile("Đêm khuya").unwrap();
        s.poll(false);
        let mine = s.config.active_profile.unwrap();
        assert!(matches!(s.profile_state(), ProfileState::Saved(p) if p.name == "Đêm khuya"));

        assert_eq!(s.next_profile().as_deref(), Some("Game"));
        s.poll(false);
        assert_eq!(s.config.dsp.eq.preset, EqPreset::Gaming);
        s.undo();
        assert_eq!(s.config.active_profile, Some(mine));
        assert_eq!(s.config.dsp.input_gain_db, 7.0);

        s.delete_profile(mine);
        s.poll(false);
        assert_eq!(s.profile_state(), ProfileState::None);
        assert_eq!(s.config.dsp.input_gain_db, 7.0, "xóa không đổi tiếng");
        s.undo();
        assert_eq!(s.config.profiles.find(mine).unwrap().name, "Đêm khuya");
        assert_eq!(s.config.active_profile, Some(mine));

        let json = profile::export(s.config.profiles.find(mine).unwrap());
        let count = s.config.profiles.len();
        let done = s.import_profile(&json).unwrap();
        assert!(done.as_str().contains("Đêm khuya (2)"));
        s.poll(false);
        assert_eq!(s.config.profiles.len(), count + 1);
        assert!(s.import_profile("{").is_err());
        s.undo();
        assert_eq!(s.config.profiles.len(), count);
    }

    #[test]
    fn editing_after_applying_marks_profile_as_modified() {
        let (mut s, _dir) = session("ses-dirty");
        let id = s.config.profiles[0].id;
        s.apply_profile(id).unwrap();
        let stored = s.config.profiles[0].settings;
        assert!(matches!(s.profile_state(), ProfileState::Saved(_)));
        s.config.dsp.eq.tone.air = 12.0;
        assert!(matches!(s.profile_state(), ProfileState::Modified(p) if p.id == id));
        assert_eq!(
            s.config.profiles[0].settings, stored,
            "sửa không ghi đè profile"
        );
        s.save_to_active();
        assert!(matches!(s.profile_state(), ProfileState::Saved(_)));
        assert_eq!(s.config.profiles[0].settings.dsp.eq.tone.air, 12.0);
    }

    #[test]
    fn profile_never_touches_mute_bypass_or_devices() {
        let (mut s, _dir) = session("ses-mute");
        s.set_muted(true);
        s.set_bypass(true);
        let mic = DeviceRef {
            id: "a".into(),
            name: "mic".into(),
        };
        s.config.input = Some(mic.clone());
        for _ in 0..4 {
            s.next_profile().unwrap();
            s.poll(false);
        }
        s.undo();
        assert!(s.config.muted && s.config.bypass);
        assert!(s.controls.muted.load(Relaxed) && s.controls.bypass.load(Relaxed));
        assert_eq!(s.config.input, Some(mic));
    }

    #[test]
    fn soundtest_profile_behaves_like_any_other_and_says_what_is_on() {
        let (mut s, _dir) = session("ses-soundtest");
        s.apply_profile(1).unwrap();
        let mut bands = s.config.dsp.eq.bands();
        bands[2].gain_db = 9.0;
        s.config.dsp.eq.edit_bands(bands);
        s.config.dsp.input_gain_db = 5.0;
        s.poll(false);
        let before = s.config.clone();
        assert!(!s.uses_soundtest_profile());
        let all = [Stage::HighPass, Stage::Denoise, Stage::Gate, Stage::Eq];
        assert_eq!(s.soundtest_stages()[..4], all);
        s.set_bypass(true);
        assert_eq!(s.soundtest_stages(), [], "đang nghe tiếng gốc (A)");
        s.set_bypass(false);

        let id = s.soundtest_profile().unwrap().id;
        s.config.profiles.rename(id, "Bàn phím của tôi").unwrap();
        s.apply_profile(id).unwrap();
        s.poll(false);
        assert!(s.uses_soundtest_profile() && s.soundtest_stages().is_empty());
        assert_eq!(s.controls.muted.load(Relaxed), before.muted);
        assert_eq!(s.config.monitor, before.monitor);

        // Bật lại một khâu: thành "đã sửa", vẫn là profile soundtest, và nói rõ khâu nào đang bật.
        s.config.dsp.denoise.enabled = true;
        s.poll(false);
        assert!(matches!(s.profile_state(), ProfileState::Modified(p) if p.id == id));
        assert!(s.uses_soundtest_profile());
        assert_eq!(s.soundtest_stages(), [Stage::Denoise]);
        s.undo();
        assert!(matches!(s.profile_state(), ProfileState::Saved(_)));
        s.undo();
        assert_eq!(s.config.dsp, before.dsp, "PEQ và gain quay lại nguyên vẹn");

        // Đường tiếng chưa chạy thì không ghi gì. Áp profile rồi ghi ngay thì luồng ghi đã phải thấy thông số mới.
        s.apply_profile(id).unwrap();
        s.record_soundtest(10, "");
        let mut seen = DspSettings::default();
        s.controls
            .params
            .load(&mut ParamReader::default(), &mut seen);
        assert_eq!(seen, s.config.dsp);
        assert!(seen.coloring().is_empty());
        s.stop_soundtest();
        assert!(matches!(s.soundtest_status(), soundtest::Status::Idle));
    }

    #[test]
    fn switches_changed_by_hotkey_are_kept_not_overwritten() {
        let (mut s, _dir) = session("ses-hotkey");
        let controls = s.controls();
        assert!(!controls.muted.fetch_not(Relaxed)); // Phím tắt đổi thẳng trên đường tiếng.
        s.poll(false);
        assert!(controls.muted.load(Relaxed), "UI không được ghi đè");
        s.sync_switches();
        assert!(s.config.muted);
    }

    #[test]
    fn changes_are_saved_and_the_previous_version_is_kept() {
        let (mut s, _dir) = session("ses-save");
        s.config.latency_mode = LatencyMode::Safe;
        s.config.app.status_sound = true;
        s.poll(false);
        assert!(!s.path.exists(), "chờ ngừng chỉnh mới ghi");
        s.close();
        assert_eq!(Config::load(&s.path), (s.config.clone(), None));

        let snapshots = s.snapshots();
        assert_eq!(snapshots.len(), 1);
        s.set_muted(true);
        s.restore(&snapshots[0]).unwrap();
        s.poll(false);
        assert_eq!(s.config.latency_mode, LatencyMode::default());
        assert!(s.config.muted && s.config.app.status_sound);
        s.undo();
        assert_eq!(s.config.latency_mode, LatencyMode::Safe);
    }

    #[test]
    fn deleted_starters_can_be_added_back_once() {
        let (mut s, _dir) = session("ses-start");
        let game = s.config.profiles[0].id;
        s.delete_profile(game);
        assert_eq!(s.restore_starters(), 1);
        assert_eq!(s.restore_starters(), 0);
        // Đổi ngôn ngữ không làm "Họp" và "Meeting" cùng xuất hiện.
        for lang in [Lang::En, Lang::Vi] {
            set_lang(lang);
            assert_eq!(s.restore_starters(), 0);
        }
    }

    fn choice(id: &str) -> Option<DeviceRef> {
        Some(DeviceRef {
            id: id.into(),
            name: id.into(),
        })
    }

    const CABLE: &str = "CABLE Input (VB-Audio Virtual Cable)";

    /// Đang chạy, không mở thiết bị thật; có tai nghe, loa và cáp.
    fn running(name: &str) -> (Session, TempDir) {
        let (mut s, dir) = session(name);
        (s.config.input, s.config.output) = (choice("mic"), choice(CABLE));
        let device = |name: &str, is_default| DeviceInfo {
            id: name.into(),
            name: name.into(),
            is_default,
            ..Default::default()
        };
        s.set_devices(DeviceList {
            inputs: vec![device("mic", true)],
            outputs: vec![
                device("tai nghe", true),
                device("loa", false),
                device(CABLE, false),
            ],
            generation: 1,
            ..Default::default()
        });
        s.fake = Some(crate::ui::tests::running("mic"));
        (s, dir)
    }

    fn failure(s: &Session) -> String {
        match s.monitor() {
            MonitorView::Failed(e) => e.to_string(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn monitor_starts_off_every_time_and_only_its_settings_are_saved() {
        let (mut s, _dir) = running("ses-mon-save");
        assert_eq!(
            s.config.monitor.device,
            choice("tai nghe"),
            "mặc định an toàn"
        );
        assert!(matches!(s.monitor(), MonitorView::Off));
        s.config.monitor.device = choice("loa");
        s.config.monitor.volume_db = -25.0;
        s.set_monitor(true);
        s.poll(false);
        assert!(s.monitor().is_on());
        assert_eq!(s.controls.monitor_db(), -25.0);
        assert!(!s.can_undo(), "không lẫn vào Hoàn tác");
        s.close();

        let again = Session::open(s.path.clone(), || {});
        assert!(matches!(again.monitor(), MonitorView::Off));
        assert_eq!(again.config.monitor, s.config.monitor);
        assert_eq!(again.controls.monitor_db(), -25.0);
        s.config.monitor.volume_db = 12.0;
        s.poll(false);
        assert_eq!(s.controls.monitor_db(), 12.0, "không còn bị kẹp ở 0 dB");
        assert!(!s.can_undo());
    }

    #[test]
    fn mute_ab_and_profiles_do_not_touch_the_monitor() {
        let (mut s, _dir) = running("ses-mon-mute");
        s.set_monitor(true);
        let before = s.config.monitor.clone();
        s.set_muted(true);
        s.set_bypass(true);
        s.next_profile().unwrap();
        s.poll(false);
        assert!(s.monitor().is_on() && s.config.muted);
        assert_eq!(s.config.monitor, before);
        s.set_monitor(false);
        assert!(s.is_active(), "tắt nghe thử không dừng đường chính");
        assert!(s.config.muted, "và không tự mở mic");
    }

    #[test]
    fn cable_main_output_and_missing_devices_are_refused_with_a_reason() {
        let (mut s, _dir) = running("ses-mon-block");
        for (id, reason) in [(CABLE, "đầu ra gửi Discord"), ("đã rút", "không kết nối")]
        {
            s.config.monitor.device = choice(id);
            s.set_monitor(true);
            assert!(failure(&s).contains(reason), "{}", failure(&s));
            assert!(s.is_active() && !s.monitor_on);
            assert!(s.take_monitor_alert().is_some() && s.take_monitor_alert().is_none());
        }
        // Đang nghe mà chọn sang thiết bị không dùng được cũng vậy.
        s.config.monitor.device = choice("tai nghe");
        s.set_monitor(true);
        assert!(s.monitor().is_on());
        s.config.output = choice("loa");
        s.config.monitor.device = choice(CABLE);
        s.poll(false);
        assert!(failure(&s).contains("cáp ảo"));
        s.config.monitor.device = None;
        s.set_monitor(true);
        assert!(failure(&s).contains("Chưa chọn tai nghe"));
        s.set_monitor(false);
        assert!(matches!(s.monitor(), MonitorView::Off));
        assert!(s.last_monitor_error.is_some(), "Chẩn đoán vẫn còn lỗi");
    }

    /// Mic và đầu ra không mở được: không bao giờ còn trạng thái "đang nghe" giả.
    #[test]
    fn monitor_turns_itself_off_when_the_audio_cannot_start() {
        let (mut s, _dir) = running("ses-mon-fail");
        s.fake = None;
        s.set_monitor(true);
        assert!(
            s.is_active() || matches!(s.status(), Status::Error(_)),
            "đã tự Start"
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.monitor().is_on() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
            s.poll(false);
        }
        assert!(failure(&s).contains("Đường tiếng không chạy được"));

        s.stop();
        s.config.input = None;
        s.set_monitor(true);
        assert!(failure(&s).contains("Chọn micro"));
        assert!(!s.is_active());
    }

    #[test]
    fn restoring_a_snapshot_keeps_the_listening_setup() {
        let (mut s, _dir) = running("ses-mon-snap");
        Snapshot::take(&Config::fresh(), &s.path).unwrap();
        s.config.monitor.volume_db = -30.0;
        let snapshot = s.snapshots().remove(0);
        s.restore(&snapshot).unwrap();
        assert_eq!(s.config.monitor.volume_db, -30.0);
        assert_eq!(s.config.monitor.device, choice("tai nghe"));
    }

    #[test]
    fn suggestions_never_replace_a_choice() {
        let (mut s, _dir) = session("ses-dev");
        let device = |name: &str| DeviceInfo {
            id: name.into(),
            name: name.into(),
            format: Text::raw("48000 Hz, 2 kênh, float32"),
            is_default: true,
            ..Default::default()
        };
        let list = |mic: &str, generation| DeviceList {
            inputs: vec![device(mic)],
            outputs: vec![device("CABLE Input (VB-Audio Virtual Cable)")],
            generation,
            ..Default::default()
        };
        s.set_devices(list("Micro A", 1));
        assert_eq!(s.config.input.as_ref().unwrap().name, "Micro A");
        assert!(s.alerts().is_empty());
        s.set_devices(list("Micro B", 2));
        assert_eq!(s.config.input.as_ref().unwrap().name, "Micro A");
        assert!(s.alerts()[0].text.contains("không kết nối"));
        assert_eq!(s.logo_state(), LogoState::Stopped);
    }
}
