//! Cửa sổ chính: nối `Session` với tray, phím tắt, theme và các trang trong `ui/`.

mod ai;
mod chrome;
mod console;
mod controls;
mod desk;
mod devices;
mod diagnostics;
mod dynamics;
mod eq;
mod hotkey_capture;
mod icons;
mod library;
mod monitor;
mod noise;
mod overview;
mod profiles;
mod settings;
mod soundtest;
pub mod theme;
mod updates;
mod voice;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align2, Frame, Id, Key, Margin, Modifiers, Stroke, ViewportCommand, vec2,
};

use crate::audio::devices::looks_like_virtual_cable;
use crate::config::{AccentChoice, OnClose, Snapshot, ThemeChoice, updates_dir};
use crate::hotkey::{HotkeyAction, Hotkeys};
use crate::i18n::{self, Text, t, text, tf};
use crate::logging::log;
use crate::logo::{self, BarColors};
use crate::platform::dialog::{Answer, FileDialog, show_error};
use crate::platform::http::Web;
use crate::platform::shell::{Shell, ShellEvent, TrayView};
use crate::platform::system::{self, Autostart, SystemLook};
use crate::platform::window::{WindowHandle, WindowIcons};
use crate::platform::{clipboard, sound};
use crate::profile::{self, ProfileList};
use crate::renderer::{self, AlphaSupport};
use crate::session::Session;
use crate::setup::{CABLE_URL, Fix};
use crate::update::{self, Updates};
use hotkey_capture::Capture;
use icons::Icon;
use theme::pal;
use widgets::{Look, button, hint, strong};

pub const WINDOW_SIZE: [f32; 2] = [1120.0, 780.0];
pub const MIN_WINDOW_SIZE: [f32; 2] = [640.0, 480.0];
/// Thông báo ngắn tự ẩn sau khoảng này.
const TOAST_TIME: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    /// Bàn phòng thu: màn hình chính, mở ra các trang còn lại.
    Desk,
    Overview,
    Noise,
    Eq,
    Voice,
    Devices,
    Profiles,
    Settings,
    Diagnostics,
}

impl Page {
    pub const ALL: [Self; 9] = [
        Self::Desk,
        Self::Overview,
        Self::Voice,
        Self::Eq,
        Self::Noise,
        Self::Devices,
        Self::Profiles,
        Self::Settings,
        Self::Diagnostics,
    ];
    /// Bốn món lớn trên bàn: màn hình, mic, mixer, bảng giảm tiếng ồn.
    const ON_DESK: [Self; 4] = [Self::Overview, Self::Voice, Self::Eq, Self::Noise];
    /// Chẩn đoán nằm ở góc dưới bên phải.
    const IN_HEADER: [Self; 3] = [Self::Devices, Self::Profiles, Self::Settings];

    pub fn title(self) -> &'static str {
        match self {
            Self::Desk => t!("Bàn phòng thu", "Studio desk"),
            Self::Overview => t!("Tổng quan", "Overview"),
            Self::Noise => t!("Giảm tiếng ồn", "Noise reduction"),
            Self::Eq => "EQ",
            Self::Voice => t!("Đổi giọng", "Voice changer"),
            Self::Devices => t!("Thiết bị", "Devices"),
            Self::Profiles => t!("Profile", "Profiles"),
            Self::Settings => t!("Cài đặt", "Settings"),
            Self::Diagnostics => t!("Chẩn đoán", "Diagnostics"),
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Desk => Icon::Desk,
            Self::Overview => Icon::Overview,
            Self::Noise => Icon::Noise,
            Self::Eq => Icon::Eq,
            Self::Voice => Icon::Voice,
            Self::Devices => Icon::Devices,
            Self::Profiles => Icon::Profile,
            Self::Settings => Icon::Settings,
            Self::Diagnostics => Icon::Diagnostics,
        }
    }
}

/// Hộp thoại đang mở trong cửa sổ.
enum Dialog {
    Close {
        remember: bool,
    },
    NewProfile {
        name: String,
    },
    Rename {
        id: u32,
        name: String,
    },
    Delete {
        id: u32,
    },
    /// Tên và ghi chú nguồn của một model trong thư viện giọng.
    EditModel {
        id: u32,
        name: String,
        source: String,
    },
    RemoveModel {
        id: u32,
    },
    /// Xác nhận trước khi tải bản mới.
    DownloadUpdate,
}

enum FileJob {
    Import,
    /// Nội dung đã chốt lúc bấm Xuất, để sửa tiếp trong lúc chọn chỗ lưu không lẫn vào.
    Export {
        json: String,
    },
    /// Thư mục engine của giọng AI.
    Engine,
    /// Thêm một thư mục model vào thư viện, hoặc chỉ lại thư mục của model mang số này.
    AddModel,
    Relink(u32),
}

struct Toast {
    text: Text,
    error: bool,
    at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CloseAction {
    Exit,
    Hide,
    Ask,
}

/// Không có tray thì không bao giờ ẩn cửa sổ: người dùng sẽ không có lối quay lại.
fn close_action(choice: OnClose, has_tray: bool, quitting: bool) -> CloseAction {
    match choice {
        _ if quitting || !has_tray => CloseAction::Exit,
        OnClose::Exit => CloseAction::Exit,
        OnClose::Tray => CloseAction::Hide,
        OnClose::Ask => CloseAction::Ask,
    }
}

/// Cách mở app; công cụ chụp ảnh và test tắt bớt phần chạm vào hệ thống.
pub struct Launch {
    pub config_path: PathBuf,
    /// Tạo icon tray và đăng ký phím tắt.
    pub shell: bool,
    /// Mở thẳng xuống tray, không hiện cửa sổ.
    pub hidden: bool,
    /// Đang chạy với `--opaque`: không bao giờ dùng nền trong suốt.
    pub opaque: bool,
    /// Bề mặt đồ họa có giữ được alpha không; không có thì kính sẽ thành nền đen.
    pub alpha: AlphaSupport,
    /// Đường ra mạng để kiểm tra cập nhật; không có thì app không bao giờ ra mạng.
    pub web: Option<Arc<dyn Web>>,
}

pub struct NineVoxApp {
    session: Session,
    shell: Option<Shell>,
    window: Option<WindowHandle>,
    device: Option<wgpu::Device>,
    /// Thiết bị đồ họa đã mất: không được vẽ gì nữa, nhưng đường tiếng và tray vẫn chạy.
    graphics_lost: bool,
    page: Page,
    /// Trang đang hiện và lúc nó mở ra, theo đồng hồ của egui, cho hiệu ứng trượt lên.
    arrived: Option<(Page, f64)>,
    eq: eq::EqPanel,
    /// Núm và cần gạt đang được cầm trên bàn.
    hands: controls::Hands,
    look: SystemLook,
    surface_has_alpha: bool,
    glass: bool,
    /// Trạng thái kính đã ghi vào log.
    glass_logged: Option<bool>,
    /// Những gì đã cài vào egui, để chỉ cài lại khi đổi.
    installed: Option<(AccentChoice, bool, bool)>,
    /// Màu icon cửa sổ đang dùng; `main` đặt màu đầu tiên.
    icon_bars: Option<BarColors>,
    window_icons: Option<WindowIcons>,
    /// Phím tắt đã gửi đi đăng ký; `None` khi đang tạm gỡ để người dùng bấm phím mới.
    registered: Option<Hotkeys>,
    hotkey_errors: Vec<(HotkeyAction, Text)>,
    capturing: Option<Capture>,
    autostart: Autostart,
    snapshots: Vec<Snapshot>,
    dialog: Option<Dialog>,
    file: Option<(FileDialog, FileJob)>,
    toast: Option<Toast>,
    soundtest: soundtest::SoundtestPanel,
    updates: Updates,
    visible: bool,
    start_hidden: bool,
    quitting: bool,
}

impl NineVoxApp {
    pub fn new(cc: &eframe::CreationContext<'_>, launch: Launch) -> Self {
        let ctx = cc.egui_ctx.clone();
        let wake = ctx.clone();
        let mut updates = Updates::open(
            launch.config_path.with_file_name("update.json"),
            updates_dir(),
            launch.web,
            Arc::new(move || wake.request_repaint()),
        );
        updates.check_if_due(update::now());
        let session = Session::open(launch.config_path, move || ctx.request_repaint());
        let mut app = Self::with_session(&cc.egui_ctx, session);
        app.updates = updates;
        app.look = SystemLook::read();
        app.window = WindowHandle::of(cc);
        app.surface_has_alpha = launch.alpha.get() && !launch.opaque;
        if let Some(state) = &cc.wgpu_render_state {
            log(&format!(
                "Đồ họa: {}, bề mặt có alpha: {}, --opaque: {}",
                renderer::describe(&state.adapter.get_info()),
                app.surface_has_alpha,
                launch.opaque
            ));
            renderer::survive_drawing_errors(&state.device);
            app.device = Some(state.device.clone());
        }
        app.autostart = Autostart::read();
        if launch.shell {
            let ctx = cc.egui_ctx.clone();
            match Shell::start(app.session.controls(), move || ctx.request_repaint()) {
                Ok(shell) => app.shell = Some(shell),
                Err(e) => {
                    log(&format!("Không tạo được tray: {}", e.for_log()));
                    let text = text!(
                        "Không tạo được icon tray: {e}",
                        "Could not create the tray icon: {e}"
                    );
                    app.toast(text, true);
                }
            }
        }
        if launch.hidden && app.shell.is_some() {
            app.start_hidden = true;
            if let Some(window) = app.window {
                window.set_cloaked(true);
            }
        }
        // Clipboard dự phòng của egui bỏ qua Ctrl+V khi rỗng; đặt sẵn một ký tự để sự kiện dán
        // luôn tới `raw_input_hook`, nơi nội dung được thay bằng clipboard thật.
        cc.egui_ctx.copy_text(CLIPBOARD_SEED.into());
        app
    }

    /// App không có cửa sổ, tray hay thiết bị; dùng trực tiếp trong test.
    fn with_session(ctx: &egui::Context, session: Session) -> Self {
        theme::install_fonts(ctx);
        let mut app = Self {
            session,
            shell: None,
            window: None,
            device: None,
            graphics_lost: false,
            page: Page::Desk,
            arrived: None,
            eq: eq::EqPanel::default(),
            hands: controls::Hands::default(),
            look: SystemLook::default(),
            surface_has_alpha: false,
            glass: false,
            glass_logged: None,
            installed: None,
            icon_bars: None,
            window_icons: None,
            registered: None,
            hotkey_errors: Vec::new(),
            capturing: None,
            autostart: Autostart::default(),
            snapshots: Vec::new(),
            dialog: None,
            file: None,
            toast: None,
            soundtest: soundtest::SoundtestPanel::default(),
            updates: Updates::offline(),
            visible: true,
            start_hidden: false,
            quitting: false,
        };
        app.sync_look(ctx);
        app
    }

    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    pub fn open_page(&mut self, page: Page) {
        self.page = page;
        self.capturing = None;
        if page == Page::Settings {
            self.snapshots = self.session.snapshots();
            self.autostart = Autostart::read();
        }
    }

    fn toast(&mut self, text: Text, error: bool) {
        self.toast = Some(Toast {
            text,
            error,
            at: Instant::now(),
        });
    }

    fn report(&mut self, result: Result<Text, Text>) {
        match result {
            Ok(text) => self.toast(text, false),
            Err(text) => self.toast(text, true),
        }
    }

    // --- Ngôn ngữ và theme ---

    /// Chỉ gọi giữa hai khung hình, để một khung không bao giờ lẫn hai ngôn ngữ hay hai bảng màu.
    fn sync_look(&mut self, ctx: &egui::Context) {
        let settings = &self.session.config.app;
        i18n::set_lang(settings.language.resolve());
        ctx.set_theme(match settings.theme {
            ThemeChoice::System => egui::ThemePreference::System,
            ThemeChoice::Light => egui::ThemePreference::Light,
            ThemeChoice::Dark => egui::ThemePreference::Dark,
        });
        let wanted = theme::glass_wanted(settings.glass, &self.look, self.surface_has_alpha);
        let tone = settings.accent;
        if self.glass != wanted {
            // Windows từ chối thì vẫn ở nền đặc; không thử lại cho tới khi có thay đổi mới.
            let applied = self.window.is_some_and(|w| w.set_glass(wanted));
            self.glass = wanted && applied;
            if wanted && !applied {
                self.surface_has_alpha = false;
                log("Windows không nhận nền kính; dùng nền đặc");
            }
        }
        if self.window.is_some() && self.glass_logged != Some(self.glass) {
            self.glass_logged = Some(self.glass);
            log(&format!(
                "Nền cửa sổ: {} (chọn {:?}, Transparency effects của Windows: {}, bề mặt có alpha: {})",
                if self.glass { "kính mờ" } else { "đặc" },
                settings.glass,
                self.look.transparency,
                self.surface_has_alpha
            ));
        }
        let install = (tone, self.glass, self.look.animations);
        if self.installed != Some(install) {
            self.installed = Some(install);
            theme::install(ctx, tone, self.glass, self.look.animations);
        }
        if let Some(window) = self.window {
            let bars = logo::bars(tone, self.look.light_taskbar);
            if self.icon_bars.replace(bars).is_some_and(|old| old != bars) {
                self.window_icons = Some(window.set_logo(&bars));
            }
        }
    }

    // --- Cửa sổ và tray ---

    fn check_graphics(&mut self, ctx: &egui::Context) {
        if self.graphics_lost {
            return;
        }
        if let Some(reason) = self.device.as_ref().and_then(renderer::lost_reason) {
            self.graphics_lost = true;
            log(&format!("Mất thiết bị đồ họa, ngừng vẽ cửa sổ: {reason}"));
            show_error(graphics_lost());
            if self.shell.is_some() {
                self.hide_window(ctx);
            }
        }
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        if self.graphics_lost {
            show_error(graphics_lost());
            return;
        }
        self.start_hidden = false;
        if let Some(window) = self.window {
            window.set_cloaked(false);
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        ctx.request_repaint();
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        ctx.send_viewport_cmd(ViewportCommand::Close);
        ctx.request_repaint();
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let choice = self.session.config.app.on_close;
        match close_action(choice, self.shell.is_some(), self.quitting) {
            CloseAction::Exit => self.quitting = true,
            CloseAction::Hide => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_window(ctx);
            }
            CloseAction::Ask => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.dialog = Some(Dialog::Close { remember: false });
                if !self.visible {
                    self.show_window(ctx);
                }
            }
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        // Đang chờ đặt phím thì mọi phím tắt cũ đều đã gỡ, nên không được chờ mãi khi cửa sổ mất
        // tiêu điểm, chẳng hạn vì Alt+Tab, hay khi hộp thoại đã nhận bàn phím.
        if !self.visible || self.dialog.is_some() || !ctx.input(|i| i.focused) {
            self.capturing = None;
        }
        // Ô nhập chữ có Ctrl+Z riêng của nó, và khi đang đặt phím thì Z là một phím như mọi phím khác. Nút, núm và cần gạt
        // đang giữ focus thì không cản.
        if self.visible
            && self.capturing.is_none()
            && self.dialog.is_none()
            && !ctx.text_edit_focused()
            && ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Z))
        {
            self.undo();
        }
    }

    /// Người dùng còn đang chỉnh dở: chưa chốt bước hoàn tác và chưa lưu. Gọi đúng một lần mỗi khung hình.
    fn is_busy(&mut self, ctx: &egui::Context) -> bool {
        // Khi cửa sổ ẩn, egui giữ input của khung hình cuối; không được dùng lại nó.
        let (down, pressed) = ctx.input(|i| (i.pointer.any_down(), i.pointer.any_pressed()));
        if self.hands.is_nudging() && self.visible && !pressed {
            return true;
        }
        // Vừa nhấn chuột thì lần lăn bánh xe trước đó đã xong: chốt nó ngay, để không dính vào việc sắp làm bằng chuột.
        let settle = self.hands.rest();
        self.visible && down && !settle
    }

    /// Thông báo của thay đổi vừa bị hoàn tác không còn đúng, nên ẩn theo.
    fn undo(&mut self) {
        self.hands.rest();
        self.session.undo();
        self.toast = None;
    }

    fn handle_shell(&mut self, ctx: &egui::Context) {
        while let Some(event) = self.shell.as_ref().and_then(Shell::next_event) {
            match event {
                ShellEvent::ShowWindow => self.show_window(ctx),
                ShellEvent::ToggleWindow => {
                    let focused = ctx.input(|i| i.viewport().focused) == Some(true);
                    // Đang mở nhưng bị che thì đưa lên trước thay vì ẩn đi.
                    if self.visible && focused {
                        self.hide_window(ctx);
                    } else {
                        self.show_window(ctx);
                    }
                }
                ShellEvent::ToggleStream => self.session.toggle_stream(),
                ShellEvent::ToggleMonitor => self.session.toggle_monitor(),
                ShellEvent::ToggleVoice => self.session.toggle_voice(),
                ShellEvent::MuteChanged | ShellEvent::BypassChanged => {
                    self.session.sync_switches();
                    let config = &self.session.config;
                    let rising = match event {
                        ShellEvent::MuteChanged => !config.muted,
                        _ => !config.bypass,
                    };
                    self.status_sound(rising);
                }
                ShellEvent::ApplyProfile(id) => {
                    if let Some(name) = self.session.apply_profile(id) {
                        self.profile_applied(&name);
                    }
                }
                ShellEvent::NextProfile => {
                    if let Some(name) = self.session.next_profile() {
                        self.profile_applied(&name);
                        self.status_sound(true);
                    }
                }
                ShellEvent::HotkeysFailed(errors) => self.hotkey_errors = errors,
                ShellEvent::LookChanged(look) => self.look = look,
                ShellEvent::Quit => self.quit(ctx),
            }
        }
    }

    /// Loa mặc định mà là cáp ảo thì âm báo sẽ lọt vào mic của Discord/OBS, nên không phát.
    fn sound_is_safe(&self) -> bool {
        let outputs = &self.session.devices().outputs;
        outputs
            .iter()
            .any(|d| d.is_default && !looks_like_virtual_cable(&d.name))
    }

    fn status_sound(&self, rising: bool) {
        if self.session.config.app.status_sound && self.sound_is_safe() {
            sound::play(rising);
        }
    }

    fn profile_applied(&mut self, name: &str) {
        let text = text!(
            "Đang dùng profile \"{name}\"",
            "Now using the profile \"{name}\""
        );
        self.toast(text, false);
    }

    /// Trong lúc chờ người dùng bấm phím mới, gỡ phím cũ để cửa sổ nhận được chúng.
    fn wanted_hotkeys(&self) -> Option<Hotkeys> {
        let waiting = self.capturing.is_some();
        (!waiting).then_some(self.session.config.app.hotkeys)
    }

    fn update_shell(&mut self) {
        let wanted = self.wanted_hotkeys();
        let Some(shell) = &mut self.shell else {
            return;
        };
        if self.registered != wanted {
            self.registered = wanted;
            shell.set_hotkeys(wanted.unwrap_or_default().active());
        }
        let config = &self.session.config;
        let voice = &config.dsp.voice;
        let name = voice.kind().label();
        shell.update(TrayView {
            lang: i18n::lang(),
            state: self.session.logo_state(),
            active: self.session.is_active(),
            can_start: self.session.can_start(),
            monitor: self.session.monitor().is_on(),
            voice: voice.is_on(),
            voice_name: self
                .session
                .ai_brief()
                .map_or_else(|| name.into(), |brief| format!("{name}: {brief}")),
            muted: config.muted,
            bypass: config.bypass,
            profiles: config
                .profiles
                .iter()
                .map(|p| (p.id, p.name.clone()))
                .collect(),
            active_profile: config.active_profile,
            logo: logo::bars(config.app.accent, self.look.light_taskbar),
            light_taskbar: self.look.light_taskbar,
        });
    }

    // --- Nhập/xuất file ---

    fn open_file_dialog(&mut self, ctx: &egui::Context, save_as: Option<String>, job: FileJob) {
        if self.file.is_none() {
            let ctx = ctx.clone();
            let owner = self.window.map(|w| w.0);
            let dialog = FileDialog::json(owner, save_as, move || ctx.request_repaint());
            self.file = Some((dialog, job));
        }
    }

    fn open_folder_dialog(&mut self, ctx: &egui::Context, job: FileJob) {
        if self.file.is_none() {
            let ctx = ctx.clone();
            let owner = self.window.map(|w| w.0);
            let dialog = FileDialog::folder(owner, move || ctx.request_repaint());
            self.file = Some((dialog, job));
        }
    }

    fn poll_file_dialog(&mut self) {
        let Some((dialog, _)) = &self.file else {
            return;
        };
        let answer = dialog.poll();
        if matches!(answer, Answer::Pending) {
            return;
        }
        let Some((_, job)) = self.file.take() else {
            return;
        };
        let Answer::Chosen(path) = answer else {
            return;
        };
        let result = match job {
            // Kết quả kiểm tra hiện ngay cạnh nút chọn, nên không cần thông báo nổi.
            FileJob::Engine => {
                self.session.config.ai.engine_dir = path.to_string_lossy().into_owned();
                return;
            }
            FileJob::AddModel => self.session.add_model(&path.to_string_lossy()),
            FileJob::Relink(id) => self.session.relink_model(id, &path.to_string_lossy()),
            FileJob::Import => {
                read_profile(&path).and_then(|json| self.session.import_profile(&json))
            }
            FileJob::Export { json } => std::fs::write(&path, json)
                .map(|()| text!("Đã xuất ra {}", "Exported to {}", path.display()))
                .map_err(|e| {
                    text!(
                        "Không ghi được {}: {e}",
                        "Could not write {}: {e}",
                        path.display()
                    )
                }),
        };
        self.report(result);
    }

    fn run_fix(&mut self, fix: Fix) {
        match fix {
            Fix::OpenDevices => self.open_page(Page::Devices),
            Fix::OpenOverview => self.open_page(Page::Overview),
            Fix::OpenSettings => self.open_page(Page::Settings),
            Fix::OpenVoice => self.open_page(Page::Voice),
            Fix::Restart => self.session.restart(),
            Fix::CablePage => {
                if let Err(e) = system::open_url(CABLE_URL) {
                    self.toast(e, true);
                }
            }
        }
    }

    // --- Hộp thoại và thông báo ---

    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let mut done = false;
        let p = pal(ctx);
        let modal = egui::Modal::new(Id::unique("dialog")).show(ctx, |ui| {
            ui.set_width(400.0f32.min(ctx.content_rect().width() - 60.0));
            match &mut dialog {
                Dialog::Close { remember } => {
                    let title = t!("Đóng cửa sổ NineVox?", "Close the NineVox window?");
ui.label(strong(title, 17.0));
                    let text = if self.session.is_active() {
                        t!("Đường tiếng đang chạy. Thu xuống tray thì Discord/OBS vẫn nhận được tiếng; \
                         thoát hẳn thì mic trong các ứng dụng đó sẽ im.",
                        "Audio is running. Hide to the tray and Discord/OBS keep getting your voice; \
                         exit and the mic goes silent in those apps.")
                    } else {
                        t!("Thu xuống tray để giữ phím tắt và menu nhanh.",
                        "Hide to the tray to keep hotkeys and the quick menu.")
                    };
                    ui.label(text);
                    let keep = t!(
"Nhớ lựa chọn này (đổi lại trong Cài đặt)",
"Remember my choice (change it in Settings)"
);
widgets::toggle(ui, remember, keep);
                    ui.horizontal_wrapped(|ui| {
                        let tray = t!("Thu xuống tray", "Hide to tray");
let hide = button(ui, Look::Primary, None, tray).clicked();
let exit = t!("Thoát hẳn", "Exit");
let exit = button(ui, Look::Normal, None, exit).clicked();
done = cancel_button(ui) || hide || exit;
                        if *remember && (hide || exit) {
                            self.session.config.app.on_close =
                                if hide { OnClose::Tray } else { OnClose::Exit };
                        }
                        if hide {
                            self.hide_window(ctx);
                        } else if exit {
                            self.quit(ctx);
                        }
                    });
                }
                Dialog::NewProfile { name } => {
                    let title = t!("Lưu thành profile mới", "Save as new profile");
ui.label(strong(title, 17.0));
hint(ui, t!(
"Lưu toàn bộ thông số tiếng và độ trễ đang dùng.",
"Saves all current audio settings and latency."
));
                    let checked = self.session.config.profiles.check_name(name, None);
                    if let Some(save) = name_field(ui, name, checked, t!("Lưu", "Save")) {
                        done = true;
                        if save {
                            let result = self.session.create_profile(name);
                            let text = text!("Đã lưu profile.", "Profile saved.");
self.report(result.map(|()| text));
                        }
                    }
                }
                Dialog::Rename { id, name } => {
                    ui.label(strong(t!("Đổi tên profile", "Rename profile"), 17.0));
                    let checked = self.session.config.profiles.check_name(name, Some(*id));
                    if let Some(save) = name_field(ui, name, checked, t!("Đổi tên", "Rename")) {
                        done = true;
                        if save {
                            let result = self.session.config.profiles.rename(*id, name);
                            let text = text!("Đã đổi tên profile.", "Profile renamed.");
self.report(result.map(|()| text));
                        }
                    }
                }
                Dialog::Delete { id } => {
                    let name = self.session.config.profiles.find(*id).map(|p| p.name.clone());
                    let name = name.unwrap_or_default();
                    let title = tf!("Xóa profile \"{name}\"?", "Delete the profile \"{name}\"?");
ui.label(strong(title, 17.0));
ui.label(t!(
"Tiếng đang chạy không đổi. Bấm Hoàn tác để lấy lại profile.",
"The current sound does not change. Press Undo to get the profile back."
));
                    ui.horizontal(|ui| {
                        let look = Look::Filled(p.error);
let delete = button(ui, look, Icon::Trash, t!("Xóa", "Delete")).clicked();
done = cancel_button(ui) || delete;
                        if delete {
                            self.session.delete_profile(*id);
                            let text = text!(
"Đã xóa profile \"{name}\". Ctrl+Z để lấy lại.",
"Deleted the profile \"{name}\". Ctrl+Z to restore it."
);
self.toast(text, false);
                        }
                    });
                }
                Dialog::EditModel { id, name, source } => {
                    let own = self.session.model_info(*id).map(|info| info.name.clone());
                    let own = own.unwrap_or_default();
                    ui.label(strong(t!("Sửa model trong thư viện", "Edit library model"), 17.0));
                    if let Some(save) = library::edit_form(ui, &own, name, source) {
                        done = true;
                        if save {
                            self.session.edit_model(*id, name, source);
                        }
                    }
                }
                Dialog::RemoveModel { id } => {
                    let model = self.session.config.library.find(*id);
                    let name = model.map(|m| self.session.model_title(m)).unwrap_or_default();
                    let title = tf!(
                        "Bỏ \"{name}\" khỏi thư viện?",
                        "Remove \"{name}\" from the library?"
                    );
                    ui.label(strong(title, 17.0));
                    ui.label(t!(
                        "File model trên đĩa vẫn còn nguyên. Nếu đang dùng model này, giọng AI sẽ dừng và người nghe nhận tiếng dự phòng.",
                        "The model files stay on disk. If this model is in use, the AI voice stops and listeners get the fallback."
                    ));
                    ui.horizontal(|ui| {
                        let look = Look::Filled(p.error);
                        let remove = t!("Bỏ khỏi thư viện", "Remove");
                        let remove = button(ui, look, Icon::Trash, remove).clicked();
                        done = cancel_button(ui) || remove;
                        if remove {
                            self.session.remove_model(*id);
                            let text = text!(
                                "Đã bỏ \"{name}\" khỏi thư viện, file vẫn còn. Ctrl+Z để lấy lại.",
                                "Removed \"{name}\" from the library; its files are kept. Ctrl+Z to restore it."
                            );
                            self.toast(text, false);
                        }
                    });
                }
                Dialog::DownloadUpdate => done = self.confirm_download(ui),
            }
        });
        if !done && !modal.should_close() {
            self.dialog = Some(dialog);
        }
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.toast else {
            return;
        };
        if toast.at.elapsed() > TOAST_TIME {
            self.toast = None;
            return;
        }
        let p = pal(ctx);
        let color = if toast.error { p.error } else { p.accent_text };
        let symbol = if toast.error {
            Icon::Warning
        } else {
            Icon::Check
        };
        // Ngay trên mép bàn: không bao giờ che Mute hay các nút cạnh nó.
        let above = self.console_height(ctx.content_rect().size()) + 14.0;
        let response = egui::Area::new(Id::unique("toast"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -above))
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::opaque(p.card))
                    .stroke(Stroke::new(1.5, color))
                    .corner_radius(11)
                    .shadow(ui.visuals().popup_shadow)
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_max_width(480.0f32.min(ctx.content_rect().width() - 60.0));
                        ui.horizontal(|ui| {
                            widgets::icon(ui, symbol, 16.0, color);
                            ui.add(egui::Label::new(toast.text.as_str()).wrap());
                        });
                    });
            })
            .response;
        if response.interact(egui::Sense::click()).clicked() {
            self.toast = None;
        }
    }

    fn page_content(&mut self, ui: &mut egui::Ui) {
        match self.page {
            Page::Desk => self.desk(ui),
            Page::Overview => self.overview(ui),
            Page::Noise => self.noise(ui),
            Page::Eq => self.eq_page(ui),
            Page::Voice => self.voice_page(ui),
            Page::Devices => self.device_page(ui),
            Page::Profiles => self.profile_page(ui),
            Page::Settings => self.settings_page(ui),
            Page::Diagnostics => self.diagnostics(ui),
        }
    }
}

fn cancel_button(ui: &mut egui::Ui) -> bool {
    button(ui, Look::Quiet, None, t!("Hủy", "Cancel")).clicked()
}

/// Ô nhập tên kèm nút. `Some(true)` khi xác nhận, `Some(false)` khi hủy.
fn name_field(
    ui: &mut egui::Ui,
    name: &mut String,
    checked: Result<String, Text>,
    confirm: &str,
) -> Option<bool> {
    let edit = ui.add(
        egui::TextEdit::singleline(name)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 7))
            .hint_text(t!(
                "Ví dụ: Discord đêm khuya",
                "For example: Late-night Discord"
            )),
    );
    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    if !edit.has_focus() && !enter && ui.memory(|m| m.focused().is_none()) {
        edit.request_focus();
    }
    let color = pal(ui.ctx()).error;
    // Dòng này luôn chiếm chỗ để hộp thoại không giật khi lỗi hiện ra. Chưa gõ thì chưa báo lỗi.
    let error = checked.as_ref().err().filter(|_| !name.is_empty());
    ui.colored_label(color, error.map_or(" ", Text::as_str));
    let mut answer = None;
    ui.horizontal(|ui| {
        ui.add_enabled_ui(checked.is_ok(), |ui| {
            if button(ui, Look::Primary, None, confirm).clicked() || (enter && checked.is_ok()) {
                answer = Some(true);
            }
        });
        if cancel_button(ui) {
            answer = Some(false);
        }
    });
    answer
}

fn read_profile(path: &std::path::Path) -> Result<String, Text> {
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    if size > profile::MAX_FILE_BYTES {
        return Err(text!(
            "File quá lớn, không phải profile NineVox",
            "The file is too large to be a NineVox profile"
        ));
    }
    std::fs::read_to_string(path)
        .map_err(|e| text!("Không đọc được file: {e}", "Could not read the file: {e}"))
}

fn graphics_lost() -> &'static str {
    t!(
        "Windows vừa ngắt card đồ họa nên NineVox không vẽ cửa sổ được nữa. Đường tiếng vẫn giữ \
         nguyên.\n\n\
         Khi tiện, hãy thoát NineVox (chuột phải icon ở tray, chọn Thoát) rồi mở lại.",
        "Windows just disconnected the graphics card, so NineVox can no longer draw its window. Audio \
         keeps running.\n\n\
         When convenient, exit NineVox (right-click the tray icon and choose Exit), then open it again."
    )
}

const CLIPBOARD_SEED: &str = "\u{200b}";

impl eframe::App for NineVoxApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.visible = ctx.input(|i| i.viewport().visible()).unwrap_or(true);
        self.check_graphics(ctx);
        self.handle_shell(ctx);
        self.poll_file_dialog();
        self.updates.poll();
        self.handle_close(ctx);
        let busy = self.is_busy(ctx);
        self.handle_keys(ctx);
        self.session.poll(busy);
        if let Some(e) = self.session.take_monitor_alert() {
            let text = text!(
                "Nghe thử đã tắt: {e}. Đường gửi Discord không bị ảnh hưởng.",
                "Listening stopped: {e}. The audio sent to Discord is not affected."
            );
            // Lỗi của chính đường tiếng đã có cảnh báo riêng, và khi đó câu trên không đúng.
            if self.session.is_active() {
                self.toast(text, true);
            }
        }
        if let Some(text) = self.session.take_library_alert() {
            self.toast(text, false);
        }
        self.sync_look(ctx);
        self.update_shell();
        if self.start_hidden {
            self.start_hidden = false;
            self.hide_window(ctx);
        }
        let interval = match (self.visible, self.session.is_active()) {
            (true, true) => 33,
            _ => 250,
        };
        ctx.request_repaint_after(Duration::from_millis(interval));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.graphics_lost {
            return;
        }
        self.chrome(ui);
        let ctx = ui.ctx().clone();
        self.show_dialog(&ctx);
        self.show_toast(&ctx);
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        if self.glass {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_normalized_gamma_f32()
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        self.ignore_typing_while_recording(input, Instant::now());
        input.events.retain_mut(|event| match event {
            egui::Event::Paste(text) => {
                *text = clipboard::read().unwrap_or_default();
                !text.is_empty()
            }
            _ => true,
        });
    }

    fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command
                && text != CLIPBOARD_SEED
                && !clipboard::write(text)
            {
                let text = text!(
                    "Không chép được: ứng dụng khác đang giữ clipboard",
                    "Could not copy: another app is using the clipboard"
                );
                self.toast(text, true);
            }
        }
    }

    fn on_exit(&mut self) {
        // Gỡ phím tắt và icon trước, để không ai điều khiển một đường tiếng đang đóng.
        self.shell = None;
        self.session.close();
        log("Đóng NineVox");
    }
}

#[cfg(test)]
pub(crate) mod tests;
