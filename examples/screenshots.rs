//! Chụp mọi trang của giao diện ra PNG để xem lại bằng mắt.
//!
//! ```text
//! screenshots [thư mục ra] [live | soundtest | voice | ai | desk | states | peq | about | listen=<dB>] [update] [green | blue] [en]
//! ```
//!
//! Cửa sổ được ẩn khỏi màn hình trong lúc chụp. Công cụ dùng thư mục dữ liệu riêng nên không chạm
//! vào cấu hình đang dùng, không tạo tray và không đăng ký phím tắt. `live` mở đường tiếng thật với
//! Mute đang bật và nghe thử ở mức nhỏ nhất: đầu ra chính chỉ nhận im lặng, không ghi gì.
//!
//! `green` và `blue` chụp với tông màu đó, không có thì NineVox. `en` chụp bằng tiếng Anh, không có thì tiếng Việt. Tên file
//! bắt đầu bằng `en-` nếu là tiếng Anh, rồi tới tên tông.
//!
//! `soundtest` chỉ chụp trang Tổng quan qua bốn bước của một lần ghi soundtest thật, cũng với Mute. Ảnh không có tên
//! micro và tai nghe thật. File ghi được nằm trong thư mục dữ liệu tạm và bị xóa khi xong.
//!
//! `voice` chụp trang Đổi giọng khi tắt, giọng trầm, giọng nữ, và trang Tổng quan khi đang đổi giọng. Đường tiếng chạy
//! thật để có số độ trễ thật, nhưng thu từ CABLE Output đang im và phát ra Steam Streaming Speakers: micro không được
//! mở. Tên thiết bị trong ảnh được thay bằng tên chung.
//!
//! `ai` như `voice`, cho giọng nữ AI: khi chưa cấu hình, và khi chạy kênh thử qua sidecar thật. Không dùng Beatrice. Thư
//! viện trong ảnh gồm các model giả đủ cấu trúc, nằm trong thư mục dữ liệu tạm, và một thư mục không còn.
//!
//! `desk` chỉ chụp bàn phòng thu lúc chưa Start, ở ba cỡ cửa sổ. `states` chụp bàn qua các trạng thái thật: đang chạy, Mute, A,
//! nghe thử, giọng DSP, giọng AI chưa cấu hình và kênh thử qua sidecar. Tiếng cũng thu từ CABLE Output đang im như `voice`.
//!
//! `peq` chỉ chụp trang EQ ở lớp Nâng cao, cửa sổ đủ cao để thấy cả mười cột, ở ba bề ngang.
//!
//! `about` chỉ chụp trang Cài đặt đã cuộn xuống cuối, nơi có thẻ Giới thiệu.
//!
//! `update` đi kèm các kiểu trên: app thấy một bản mới giả, nên có chấm ở nút Cài đặt và thẻ Cập nhật đầy đủ. Công cụ không
//! bao giờ ra mạng.
//!
//! `listen=<dB>` chỉ chụp Tổng quan và Thiết bị với Âm lượng nghe ở mức đó; không mở thiết bị nào.
//!
//! Kính mờ do Windows ghép phía sau cửa sổ nên không có trong ảnh; phải xem trực tiếp.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, ViewportCommand};
use ninevox::ai::EngineChoice;
use ninevox::audio::engine::Status;
use ninevox::config::{AccentChoice, Config, GlassChoice, LanguageChoice, ThemeChoice};
use ninevox::dsp::settings::{
    BANDS, BandKind, DeepVoice, EqPreset, FLAT_BANDS, FemaleVoice, VoiceKind, VoiceMode,
};
use ninevox::platform::http::{Failure, Sink, Web};
use ninevox::platform::window::WindowHandle;
use ninevox::profile::ProfileList;
use ninevox::renderer::Attempt;
use ninevox::session::{MonitorView, Session, to_ref};
use ninevox::soundtest::Status as Soundtest;
use ninevox::ui::{Launch, MIN_WINDOW_SIZE, NineVoxApp, Page, WINDOW_SIZE};

const DESK_GAINS: [f32; BANDS] = [-6.0, 1.5, -2.5, 0.0, 0.0, 3.0, 4.5, 0.0, -3.2, 2.0];

const PEQ_HEIGHT: f32 = 1120.0;

/// Các bước của một lần ghi soundtest.
#[derive(Clone, Copy, Debug)]
enum Moment {
    Form,
    Countdown,
    Recording,
    Done,
}

/// Trạng thái của bàn trong ảnh.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    Running,
    Muted,
    Original,
    Listening,
    ListeningMuted,
    Deep,
    AiMissing,
    AiLink,
}

impl Scene {
    const ALL: [Self; 8] = [
        Self::Running,
        Self::Muted,
        Self::Original,
        Self::Listening,
        Self::ListeningMuted,
        Self::Deep,
        Self::AiMissing,
        Self::AiLink,
    ];

    fn voice(self) -> Option<VoiceKind> {
        match self {
            Self::Deep => Some(VoiceKind::Dsp(VoiceMode::Deep)),
            Self::AiMissing | Self::AiLink => Some(VoiceKind::Ai),
            _ => None,
        }
    }
}

struct Shot {
    page: Page,
    scene: Option<Scene>,
    soundtest: Option<Moment>,
    /// Ảnh của Voice changer: tên trong file, và giọng đang bật.
    voice: Option<(&'static str, Option<VoiceKind>)>,
    theme: ThemeChoice,
    size: [f32; 2],
    advanced: bool,
    accent: AccentChoice,
    language: LanguageChoice,
}

impl Shot {
    fn file(&self) -> String {
        let theme = match self.theme {
            ThemeChoice::Light => "light",
            _ => "dark",
        };
        let peq = if self.advanced { "-peq" } else { "" };
        let [w, h] = self.size;
        let color = match self.accent {
            AccentChoice::NineVox => "ninevox-",
            AccentChoice::Green => "green-",
            AccentChoice::Blue => "blue-",
        };
        let language = match self.language {
            LanguageChoice::English => "en-",
            _ => "",
        };
        let moment = self
            .soundtest
            .map_or(String::new(), |m| format!("-soundtest-{m:?}"));
        let voice = self
            .voice
            .map_or(String::new(), |(name, _)| format!("-{name}"));
        let scene = self.scene.map_or(String::new(), |s| format!("-{s:?}"));
        format!(
            "{language}{color}{theme}-{w}x{h}-{:?}{peq}{moment}{voice}{scene}.png",
            self.page
        )
        .to_lowercase()
    }
}

/// Trả lời như GitHub khi có bản mới; không ra mạng.
struct FakeRelease;

impl Web for FakeRelease {
    fn get(&self, _url: &str, sink: Sink) -> Result<(), Failure> {
        sink(
            br#"{"tag_name":"v9.9.9","assets":[
                {"name":"NineVox-9.9.9-windows-x64.zip","size":6300000},
                {"name":"NineVox-9.9.9-windows-x64.zip.sha256","size":97}]}"#,
        );
        Ok(())
    }
}

struct Camera {
    app: NineVoxApp,
    dir: PathBuf,
    shots: Vec<Shot>,
    next: usize,
    /// Lúc đổi sang ảnh hiện tại; chờ cỡ cửa sổ và hiệu ứng ổn định rồi mới chụp.
    since: Instant,
    /// Lúc mở app, để không chờ mãi một lần ghi không tới.
    opened: Instant,
    pending: Option<mpsc::Receiver<std::sync::Arc<ColorImage>>>,
    live: bool,
    /// Cuộn trang xuống cuối trước khi chụp.
    to_end: bool,
    /// App đang thấy một bản mới giả.
    update: bool,
    /// Âm lượng nghe trong ảnh, dB.
    listen: Option<f32>,
}

/// Đưa lần ghi tới bước cần chụp. Trả về `false` khi chưa tới.
fn reach(session: &mut Session, moment: Moment, name: &str) -> bool {
    let status = session.soundtest_status();
    match (moment, status) {
        (Moment::Form, _) => {
            if !session.uses_soundtest_profile()
                && let Some(id) = session.soundtest_profile().map(|p| p.id)
            {
                let _ = session.config.profiles.rename(id, name);
                session.apply_profile(id);
            }
            // Danh sách thiết bị tới sau vài khung hình; chưa có thì chưa Start được.
            if !session.is_active() && session.can_start() {
                session.set_muted(true);
                session.start();
            }
            matches!(session.status(), Status::Running { .. })
        }
        (Moment::Countdown, Soundtest::Idle) => {
            session.record_soundtest(10, "Q1 HMX Violet");
            false
        }
        (Moment::Countdown, Soundtest::Countdown { .. }) => true,
        (Moment::Recording, Soundtest::Recording { seconds, .. }) => seconds > 4.0,
        (Moment::Done, Soundtest::Done(_)) => true,
        _ => false,
    }
}

/// Chạy đường tiếng thật mà không mở micro, rồi bật hướng cần chụp. Trả về `false` khi đường tiếng chưa chạy.
/// `connected`: dùng kênh thử, và chờ nó chạy; không thì để giọng AI ở trạng thái chưa cấu hình.
fn change_voice(
    session: &mut Session,
    kind: Option<VoiceKind>,
    connected: bool,
    english: bool,
) -> bool {
    if !session.is_active() {
        let devices = session.devices();
        let find = |list: &[ninevox::audio::devices::DeviceInfo], name: &str| {
            list.iter().find(|d| d.name.contains(name)).map(to_ref)
        };
        let input = find(&devices.inputs, "CABLE Output");
        let output = find(&devices.outputs, "Steam Streaming");
        if input.is_none() || output.is_none() {
            return false;
        }
        (session.config.input, session.config.output) = (input, output);
        session.start();
    }
    let names = if english {
        ["Microphone", "Virtual cable"]
    } else {
        ["Micro", "Cáp ảo"]
    };
    let config = &mut session.config;
    for (device, name) in [&mut config.input, &mut config.output]
        .into_iter()
        .zip(names)
    {
        if let Some(device) = device {
            device.name = name.into();
        }
    }
    config.monitor.device = None;
    config.ai.engine = if connected {
        EngineChoice::Passthrough
    } else {
        EngineChoice::Beatrice
    };
    let voice = &mut config.dsp.voice;
    voice.choose(kind.unwrap_or(VoiceKind::Dsp(VoiceMode::Deep)));
    voice.set_on(kind.is_some());
    voice.ai.dsp_fallback = false;
    voice.deep = DeepVoice::presets()[1].1;
    voice.female = FemaleVoice::presets()[1].1;
    let waiting = connected && kind == Some(VoiceKind::Ai) && !session.ai_is_heard();
    matches!(session.status(), Status::Running { .. }) && !waiting
}

/// Đưa bàn tới trạng thái cần chụp. Trả về `false` khi chưa tới.
fn set_scene(session: &mut Session, scene: Scene, english: bool) -> bool {
    let ready = change_voice(session, scene.voice(), scene == Scene::AiLink, english);
    let muted = matches!(scene, Scene::Muted | Scene::ListeningMuted);
    session.set_muted(muted);
    session.set_bypass(scene == Scene::Original);
    let listens = matches!(scene, Scene::Listening | Scene::ListeningMuted);
    let ears = session
        .devices()
        .outputs
        .iter()
        .find(|d| d.name.contains("Realtek"));
    session.config.monitor.device = ears.map(to_ref);
    session.config.monitor.volume_db = -40.0;
    if ready && listens != session.monitor().is_on() {
        session.set_monitor(listens);
    }
    ready && (!listens || matches!(session.monitor(), MonitorView::Listening(_)))
}

impl eframe::App for Camera {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.app.logic(ctx, frame);
        ctx.request_repaint_after(Duration::from_millis(15));
        let Some(shot) = self.shots.get(self.next) else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };
        if let Some(pending) = &self.pending {
            if let Ok(image) = pending.try_recv() {
                let mut file = shot.file();
                if self.to_end {
                    file = file.replace(".png", "-about.png");
                }
                if self.update {
                    file = file.replace(".png", "-update.png");
                }
                save(&self.dir.join(file), &image);
                self.pending = None;
                self.next += 1;
                self.since = Instant::now();
            }
            return;
        }
        let session = self.app.session_mut();
        session.config.app.theme = shot.theme;
        session.config.app.accent = shot.accent;
        session.config.app.language = shot.language;
        session.config.app.glass = GlassChoice::Off;
        session.config.advanced_eq = shot.advanced;
        // Trang EQ chụp với một preset có đủ mọi thanh, để thấy đường EQ và số dB.
        let preset = if shot.page == Page::Eq {
            EqPreset::Podcast
        } else {
            EqPreset::Natural
        };
        session.config.dsp.eq.select(preset);
        // Ảnh tĩnh của bàn chụp với PEQ chỉnh tay, để thấy các cần gạt ở nhiều mức khác nhau.
        if (shot.page == Page::Desk && shot.scene.is_none()) || shot.size[1] == PEQ_HEIGHT {
            let mut bands = FLAT_BANDS;
            for (band, gain_db) in bands.iter_mut().zip(DESK_GAINS) {
                band.gain_db = gain_db;
            }
            if shot.page == Page::Eq {
                // Một band đang tắt và một band không có Gain.
                bands[8].enabled = false;
                bands[0].kind = BandKind::HighPass;
            }
            session.config.dsp.eq.edit_bands(bands);
        }
        if let Some(db) = self.listen {
            session.config.monitor.volume_db = db;
        }
        if self.live && self.next == 0 && !session.is_active() && session.can_start() {
            session.set_muted(true);
            session.config.monitor.volume_db = -40.0;
            session.set_monitor(true);
        }
        if let Some((name, kind)) = shot.voice
            && !change_voice(
                session,
                kind,
                name == "ai-kenh-thu",
                shot.language == LanguageChoice::English,
            )
        {
            self.since = Instant::now();
            if self.opened.elapsed() > Duration::from_secs(20) {
                println!("Đường tiếng không chạy: {:?}", session.status());
                self.next = self.shots.len();
                return;
            }
        }
        if let Some(scene) = shot.scene
            && !set_scene(session, scene, shot.language == LanguageChoice::English)
        {
            self.since = Instant::now();
            if self.opened.elapsed() > Duration::from_secs(60) {
                println!("Không tới được {scene:?}: {:?}", session.status());
                self.next = self.shots.len();
                return;
            }
        }
        if let Some(moment) = shot.soundtest {
            let [profile, microphone] = if shot.language == LanguageChoice::English {
                ["Keyboard Sound Test", "Microphone"]
            } else {
                ["Soundtest bàn phím", "Micro"]
            };
            let config = &mut session.config;
            if let Some(device) = &mut config.input {
                device.name = microphone.into();
            }
            config.monitor.device = None;
            if !reach(session, moment, profile) {
                self.since = Instant::now();
                if self.opened.elapsed() > Duration::from_secs(40) {
                    println!("Không tới được bước {moment:?}: {:?}", session.status());
                    self.next = self.shots.len();
                    return;
                }
            }
        }
        self.app.open_page(shot.page);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(shot.size.into()));
        // Ảnh đầu chờ lâu hơn để danh sách thiết bị và số liệu kịp có.
        let wait = match shot.voice.map(|_| ()).or(shot.scene.map(|_| ())) {
            // Đủ để độ trễ trượt xong và số trên trang đứng yên.
            Some(()) => 1200,
            None if self.next == 0 => 3000,
            None => 450,
        };
        if self.since.elapsed() > Duration::from_millis(wait) {
            let (send, receive) = mpsc::channel();
            ctx.request_screenshot(move |image| _ = send.send(image));
            self.pending = Some(receive);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        if self.to_end
            && let Some(screen) = input.screen_rect
        {
            input.events.extend([
                egui::Event::PointerMoved(screen.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Page,
                    delta: egui::vec2(0.0, -5.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    }

    fn on_exit(&mut self) {
        self.app.on_exit();
    }
}

/// Cấu hình tạm có ba model: hai cái giả đủ file, một cái đã mất thư mục.
fn fake_library(data: &Path) -> std::io::Result<Config> {
    let mut config = Config::fresh();
    for (folder, name, voices, source) in [
        ("giong-sang", "Giọng sáng", 12, "tự thu, dùng riêng"),
        ("giong-am", "Giọng ấm", 3, ""),
    ] {
        let dir = data.join("model").join(folder);
        std::fs::create_dir_all(&dir)?;
        let mut toml = format!("[model]\nversion = \"2.0.0\"\nname = \"{name}\"\n");
        for i in 0..voices {
            toml += &format!("[voice.{i}]\nname = \"giọng {i}\"\naverage_pitch = 57.0\n");
        }
        std::fs::write(dir.join("model.toml"), toml)?;
        for part in [
            "phone_extractor",
            "pitch_estimator",
            "speaker_embeddings",
            "waveform_generator",
        ] {
            std::fs::write(dir.join(format!("{part}.bin")), vec![1; 300_000 * voices])?;
        }
        if let Ok(model) = config.library.add(&dir.to_string_lossy(), [].into_iter()) {
            model.source = source.into();
        }
    }
    config.library.models[1].favorite = true;
    config.ai.model_dir = config.library.models[0].dir.clone();
    let gone = data.join("da-chuyen-di");
    if let Ok(model) = config.library.add(&gone.to_string_lossy(), [].into_iter()) {
        model.name = "Giọng đã dời".into();
    }
    Ok(config)
}

fn save(path: &Path, image: &ColorImage) {
    let rgb: Vec<u8> = image
        .pixels()
        .iter()
        .flat_map(|p| [p.r(), p.g(), p.b()])
        .collect();
    let file = std::fs::File::create(path).expect("không tạo được file ảnh");
    let mut encoder = png::Encoder::new(file, image.width() as u32, image.height() as u32);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().expect("không ghi được PNG");
    writer.write_image_data(&rgb).expect("không ghi được PNG");
    println!("{}", path.display());
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let live = has("live");
    let accent = if has("green") {
        AccentChoice::Green
    } else if has("blue") {
        AccentChoice::Blue
    } else {
        AccentChoice::NineVox
    };
    let language = if has("en") {
        LanguageChoice::English
    } else {
        LanguageChoice::Vietnamese
    };
    let listen: Option<f32> = args
        .iter()
        .find_map(|a| a.strip_prefix("listen="))
        .map(|db| db.parse().expect("listen=<dB>"));
    let dir = args.iter().find(|a| {
        ![
            "live",
            "soundtest",
            "voice",
            "ai",
            "desk",
            "states",
            "peq",
            "about",
            "update",
            "green",
            "blue",
            "en",
        ]
        .contains(&a.as_str())
            && !a.starts_with("listen=")
    });
    let dir = PathBuf::from(dir.map_or("screenshots", String::as_str));
    std::fs::create_dir_all(&dir).expect("không tạo được thư mục ảnh");
    let data = std::env::temp_dir().join(format!("ninevox-shots-{}", std::process::id()));
    std::fs::create_dir_all(&data).expect("không tạo được thư mục dữ liệu tạm");
    // SAFETY: chưa có luồng nào khác chạy lúc này.
    unsafe { std::env::set_var("NINEVOX_DATA_DIR", &data) };

    let mut shots = Vec::new();
    for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
        for size in [WINDOW_SIZE, MIN_WINDOW_SIZE] {
            for page in Page::ALL {
                for advanced in [false, true] {
                    if !advanced || page == Page::Eq {
                        shots.push(Shot {
                            page,
                            scene: None,
                            soundtest: None,
                            voice: None,
                            theme,
                            size,
                            advanced,
                            accent,
                            language,
                        });
                    }
                }
            }
        }
    }
    if has("soundtest") {
        let moments = [
            Moment::Form,
            Moment::Countdown,
            Moment::Recording,
            Moment::Done,
        ];
        shots = moments
            .map(|moment| Shot {
                page: Page::Overview,
                scene: None,
                soundtest: Some(moment),
                voice: None,
                theme: ThemeChoice::Dark,
                size: [1120.0, 1000.0],
                advanced: false,
                accent,
                language,
            })
            .into();
    }
    if has("voice") || has("ai") {
        const TALL: [f32; 2] = [1120.0, 1000.0];
        const TALLER: [f32; 2] = [1120.0, 1350.0];
        let deep = ("tram", Some(VoiceKind::Dsp(VoiceMode::Deep)));
        let female = ("nu", Some(VoiceKind::Dsp(VoiceMode::Female)));
        let missing = ("ai-chua-cau-hinh", Some(VoiceKind::Ai));
        let connected = ("ai-kenh-thu", Some(VoiceKind::Ai));
        let list = if has("ai") {
            vec![
                (Page::Voice, TALLER, missing),
                (Page::Voice, TALLER, connected),
                (Page::Voice, MIN_WINDOW_SIZE, connected),
                (Page::Overview, WINDOW_SIZE, connected),
                (Page::Overview, WINDOW_SIZE, missing),
                (Page::Diagnostics, TALLER, connected),
            ]
        } else {
            vec![
                (Page::Voice, TALL, ("tat", None)),
                (Page::Voice, TALL, deep),
                (Page::Voice, TALL, female),
                (Page::Voice, MIN_WINDOW_SIZE, deep),
                (Page::Overview, WINDOW_SIZE, female),
            ]
        };
        shots.clear();
        for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
            for (page, size, voice) in list.iter().copied() {
                shots.push(Shot {
                    page,
                    scene: None,
                    soundtest: None,
                    voice: Some(voice),
                    theme,
                    size,
                    advanced: false,
                    accent,
                    language,
                });
            }
        }
    }
    if has("desk") || has("states") {
        let whole: &[Option<Scene>] = &[None];
        let states = Scene::ALL.map(Some);
        let (sizes, scenes): (&[[f32; 2]], _) = if has("states") {
            (&[WINDOW_SIZE], &states[..])
        } else {
            (&[WINDOW_SIZE, MIN_WINDOW_SIZE, [1900.0, 1000.0]], whole)
        };
        shots.clear();
        for theme in [ThemeChoice::Dark, ThemeChoice::Light] {
            for size in sizes {
                for scene in scenes {
                    shots.push(Shot {
                        page: Page::Desk,
                        scene: *scene,
                        soundtest: None,
                        voice: None,
                        theme,
                        size: *size,
                        advanced: false,
                        accent,
                        language,
                    });
                }
            }
        }
    }
    if has("peq") {
        shots.retain(|s| s.page == Page::Eq && s.advanced && s.size == WINDOW_SIZE);
        let widths = [WINDOW_SIZE[0], 940.0, MIN_WINDOW_SIZE[0]];
        let wide = |shot: &Shot| {
            widths.map(|width| Shot {
                size: [width, PEQ_HEIGHT],
                ..*shot
            })
        };
        shots = shots.iter().flat_map(wide).collect();
    }
    let update = has("update");
    let to_end = has("about");
    if to_end {
        shots.retain(|s| s.page == Page::Settings);
    }
    if listen.is_some() {
        shots.retain(|s| matches!(s.page, Page::Overview | Page::Devices));
        for shot in &mut shots {
            shot.size[1] = 1000.0;
        }
    }
    let config_path = data.join("config.json");
    if has("ai") {
        let config = fake_library(&data).and_then(|config| config.save(&config_path));
        config.expect("không tạo được thư viện tạm");
    }
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(WINDOW_SIZE)
            .with_active(false)
            .with_taskbar(false),
        ..Default::default()
    };
    let alpha = Attempt::plan(true)[0].apply(&mut options);
    let result = eframe::run_native(
        "NineVox screenshots",
        options,
        Box::new(move |cc| {
            if let Some(window) = WindowHandle::of(cc) {
                window.set_cloaked(true);
            }
            let launch = Launch {
                config_path,
                shell: false,
                hidden: false,
                opaque: true,
                alpha,
                web: update.then(|| Arc::new(FakeRelease) as Arc<dyn Web>),
            };
            Ok(Box::new(Camera {
                app: NineVoxApp::new(cc, launch),
                dir,
                shots,
                next: 0,
                since: Instant::now(),
                opened: Instant::now(),
                pending: None,
                live,
                to_end,
                update,
                listen,
            }))
        }),
    );
    let _ = std::fs::remove_dir_all(&data);
    result
}
