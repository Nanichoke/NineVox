//! Icon tray, menu và phím tắt toàn cục, trên một luồng riêng có vòng lặp thông điệp của nó.
//!
//! Mute và A/B đổi thẳng cờ atomic của đường tiếng ngay trên luồng này, nên có tác dụng tức thì kể
//! cả khi cửa sổ chính đang ẩn hoặc bận. Mọi việc khác gửi thành `ShellEvent` cho UI.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION,
    NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::keyhook::KeyHook;
use super::system::SystemLook;
use super::window::icon_from_rgba;
use crate::audio::stats::Controls;
use crate::hotkey::{Hotkey, HotkeyAction, Registered, Registrar};
use crate::i18n::{Lang, Text, set_lang, t, text, tf};
use crate::logging::log;
use crate::logo::{BARS, BarColors, LogoState, rasterize};

const CLASS: PCWSTR = w!("NineVox.Shell");
const MSG_COMMAND: u32 = WM_APP + 1;
const MSG_TRAY: u32 = WM_APP + 2;
/// Instance thứ hai gửi tới để xin hiện cửa sổ.
const MSG_SHOW: u32 = WM_APP + 3;
/// Bộ theo dõi phím báo một tổ hợp hai phím vừa được bấm đủ.
const MSG_CHORD: u32 = WM_APP + 4;
/// Chọn icon bằng bàn phím; crate `windows` không định nghĩa sẵn.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const TRAY_ID: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub enum ShellEvent {
    ShowWindow,
    ToggleWindow,
    ToggleStream,
    ToggleMonitor,
    ToggleVoice,
    /// Mute hoặc A/B vừa đổi trên đường tiếng; UI đọc lại từ `Controls`.
    MuteChanged,
    BypassChanged,
    ApplyProfile(u32),
    NextProfile,
    HotkeysFailed(Vec<(HotkeyAction, Text)>),
    LookChanged(SystemLook),
    Quit,
}

/// Những gì tray cần hiện.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayView {
    /// Ngôn ngữ của menu, tooltip và thông báo phím tắt.
    pub lang: Lang,
    pub state: LogoState,
    pub active: bool,
    pub can_start: bool,
    /// Đang nghe thử trong tai nghe.
    pub monitor: bool,
    /// Voice changer đang bật, và tên giọng đang chọn. Giọng AI kèm trạng thái khi đang chạy.
    pub voice: bool,
    pub voice_name: String,
    pub muted: bool,
    pub bypass: bool,
    pub profiles: Vec<(u32, String)>,
    pub active_profile: Option<u32>,
    /// Màu logo khi đang chạy; các trạng thái khác dùng màu trung tính.
    pub logo: BarColors,
    pub light_taskbar: bool,
}

impl TrayView {
    pub fn tooltip(&self) -> String {
        let profile = self
            .profiles
            .iter()
            .find(|(id, _)| Some(*id) == self.active_profile)
            .map_or(String::new(), |(_, name)| format!("\nProfile: {name}"));
        let voice = if self.voice {
            format!("\n{}", self.voice_name)
        } else {
            String::new()
        };
        format!("NineVox: {}{voice}{profile}", self.state.label())
    }

    fn icon_colors(&self) -> BarColors {
        match (self.state, self.light_taskbar) {
            (LogoState::Running, _) => self.logo,
            (LogoState::Bypass, false) => [[235, 238, 245]; BARS],
            (LogoState::Bypass, true) => [[40, 44, 54]; BARS],
            (_, false) => [[150, 156, 168]; BARS],
            (_, true) => [[110, 116, 128]; BARS],
        }
    }
}

enum Command {
    View(TrayView),
    Hotkeys(Vec<(HotkeyAction, Hotkey)>),
    Quit,
}

pub struct Shell {
    window: isize,
    commands: Sender<Command>,
    events: Receiver<ShellEvent>,
    thread: Option<JoinHandle<()>>,
    view: Option<TrayView>,
}

impl Shell {
    /// `wake` được gọi sau mỗi sự kiện để UI xử lý ngay.
    pub fn start(controls: Arc<Controls>, wake: impl Fn() + Send + 'static) -> Result<Self, Text> {
        let (commands, command_rx) = channel();
        let (event_tx, events) = channel();
        let (ready_tx, ready) = channel();
        let thread = std::thread::Builder::new()
            .name("ninevox-shell".into())
            .spawn(move || {
                let state = State {
                    window: HWND::default(),
                    commands: command_rx,
                    events: event_tx,
                    wake: Box::new(wake),
                    controls,
                    view: TrayView::default(),
                    icon: None,
                    shown: false,
                    taskbar_created: 0,
                    hotkeys: Registered::default(),
                    hook: None,
                    look: SystemLook::read(),
                };
                run(state, &ready_tx);
            })
            .map_err(|e| Text::raw(e.to_string()))?;
        let window = ready.recv().unwrap_or_else(|_| {
            Err(text!(
                "luồng tray dừng sớm",
                "the tray thread stopped early"
            ))
        })?;
        Ok(Self {
            window,
            commands,
            events,
            thread: Some(thread),
            view: None,
        })
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        // SAFETY: chỉ gửi thông điệp tới cửa sổ do luồng tray tạo; HWND đã hủy thì báo lỗi.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(self.window as _)),
                MSG_COMMAND,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }

    pub fn update(&mut self, view: TrayView) {
        if self.view.as_ref() != Some(&view) {
            self.view = Some(view.clone());
            self.send(Command::View(view));
        }
    }

    /// Thay toàn bộ phím tắt. Kết quả về qua `ShellEvent::HotkeysFailed`.
    pub fn set_hotkeys(&self, hotkeys: Vec<(HotkeyAction, Hotkey)>) {
        self.send(Command::Hotkeys(hotkeys));
    }

    pub fn next_event(&self) -> Option<ShellEvent> {
        self.events.try_recv().ok()
    }
}

impl Drop for Shell {
    /// Gỡ phím tắt và icon trước khi tiến trình kết thúc, để không còn icon ma trên taskbar.
    fn drop(&mut self) {
        self.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Nhờ instance đang chạy hiện cửa sổ. `false` nếu không tìm thấy nó.
pub fn show_running_instance() -> bool {
    for _ in 0..30 {
        // SAFETY: chỉ tìm cửa sổ theo tên lớp tĩnh và gửi thông điệp không kèm con trỏ.
        let sent = unsafe {
            FindWindowW(CLASS, None).and_then(|window| {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&raw mut process));
                // Không cho phép này thì Windows chỉ nhấp nháy taskbar thay vì đưa cửa sổ lên.
                let _ = AllowSetForegroundWindow(process);
                PostMessageW(Some(window), MSG_SHOW, WPARAM(0), LPARAM(0))
            })
        };
        if sent.is_ok() {
            return true;
        }
        // Instance kia có thể vừa khởi động, chưa kịp tạo tray.
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

struct State {
    window: HWND,
    commands: Receiver<Command>,
    events: Sender<ShellEvent>,
    wake: Box<dyn Fn()>,
    controls: Arc<Controls>,
    view: TrayView,
    icon: Option<HICON>,
    shown: bool,
    /// Thông điệp Explorer phát khi taskbar được tạo lại (ví dụ sau khi Explorer crash).
    taskbar_created: u32,
    hotkeys: Registered,
    /// Chỉ có khi một tổ hợp hai phím chính đang bật.
    hook: Option<KeyHook>,
    look: SystemLook,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Bỏ qua thay vì panic nếu bị gọi lồng nhau: panic trong hàm cửa sổ sẽ làm sập cả app.
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

struct WindowsHotkeys<'a> {
    window: HWND,
    hook: &'a mut Option<KeyHook>,
}

impl Registrar for WindowsHotkeys<'_> {
    fn register(&mut self, id: i32, hotkey: Hotkey) -> Result<(), Text> {
        let mut modifiers = MOD_NOREPEAT;
        for (on, flag) in [
            (hotkey.ctrl, MOD_CONTROL),
            (hotkey.alt, MOD_ALT),
            (hotkey.shift, MOD_SHIFT),
        ] {
            if on {
                modifiers = HOT_KEY_MODIFIERS(modifiers.0 | flag.0);
            }
        }
        // SAFETY: cửa sổ thuộc chính luồng này, như RegisterHotKey yêu cầu.
        unsafe { RegisterHotKey(Some(self.window), id, modifiers, hotkey.vk.into()) }.map_err(
            |_| {
                text!(
                    "{hotkey} đang bị ứng dụng khác hoặc Windows giữ",
                    "{hotkey} is taken by another app or Windows"
                )
            },
        )
    }

    fn unregister(&mut self, id: i32) {
        // SAFETY: như trên.
        let _ = unsafe { UnregisterHotKey(Some(self.window), id) };
    }

    fn watch(&mut self, chords: &[(HotkeyAction, Hotkey)]) -> Result<(), Text> {
        // Gỡ hook cũ trước: không lúc nào có hai hook, và trạng thái phím cũ mất theo.
        if self.hook.take().is_some() && chords.is_empty() {
            log("Bộ theo dõi tổ hợp hai phím: đã gỡ");
        }
        if !chords.is_empty() {
            *self.hook = Some(KeyHook::start(chords, self.window, MSG_CHORD)?);
            log(&format!(
                "Bộ theo dõi tổ hợp hai phím: đang bật cho {} tổ hợp",
                chords.len()
            ));
        }
        Ok(())
    }
}

impl State {
    fn emit(&self, event: ShellEvent) {
        let _ = self.events.send(event);
        (self.wake)();
    }

    fn run_hotkey(&self, action: HotkeyAction) {
        match action {
            HotkeyAction::Mute => self.toggle_mute(),
            HotkeyAction::Bypass => self.toggle_bypass(),
            HotkeyAction::Window => self.emit(ShellEvent::ToggleWindow),
            HotkeyAction::NextProfile => self.emit(ShellEvent::NextProfile),
        }
    }

    fn toggle_mute(&self) {
        self.controls.muted.fetch_not(Relaxed);
        self.emit(ShellEvent::MuteChanged);
    }

    fn toggle_bypass(&self) {
        self.controls.bypass.fetch_not(Relaxed);
        self.emit(ShellEvent::BypassChanged);
    }

    /// Trả về `true` khi phải thoát.
    fn drain_commands(&mut self) -> bool {
        while let Ok(command) = self.commands.try_recv() {
            match command {
                Command::View(view) => {
                    set_lang(view.lang);
                    self.view = view;
                    self.refresh_icon();
                }
                Command::Hotkeys(wanted) => {
                    let mut registrar = WindowsHotkeys {
                        window: self.window,
                        hook: &mut self.hook,
                    };
                    let failed = self.hotkeys.apply(&wanted, &mut registrar);
                    for (action, error) in &failed {
                        let line = Text::of(|| format!("Phím tắt \"{}\": {error}", action.label()));
                        log(line.for_log());
                    }
                    self.emit(ShellEvent::HotkeysFailed(failed));
                }
                Command::Quit => return true,
            }
        }
        false
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: TRAY_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: MSG_TRAY,
            hIcon: self.icon.unwrap_or_default(),
            ..Default::default()
        };
        // Chừa chỗ cho NUL; mảng đã toàn số 0.
        let room = data.szTip.len() - 1;
        let tip = self.view.tooltip();
        for (slot, unit) in data.szTip[..room].iter_mut().zip(tip.encode_utf16()) {
            *slot = unit;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        data
    }

    fn refresh_icon(&mut self) {
        let old = self.icon.take();
        self.icon = make_icon(&self.view);
        let data = self.data();
        // SAFETY: `data` đầy đủ và sống suốt lệnh gọi; icon cũ chỉ hủy sau khi đã thay.
        unsafe {
            if self.shown {
                self.shown = Shell_NotifyIconW(NIM_MODIFY, &raw const data).as_bool();
            }
            if !self.shown {
                self.shown = Shell_NotifyIconW(NIM_ADD, &raw const data).as_bool();
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &raw const data);
            }
            if let Some(old) = old {
                let _ = DestroyIcon(old);
            }
        }
    }
}

fn make_icon(view: &TrayView) -> Option<HICON> {
    // SAFETY: chỉ đọc một số liệu của hệ thống.
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.clamp(16, 64) as usize;
    let pixels = rasterize(view.state, size, &view.icon_colors(), [229, 57, 53]);
    icon_from_rgba(size, pixels)
}

const CMD_OPEN: usize = 1;
const CMD_STREAM: usize = 2;
const CMD_MUTE: usize = 3;
const CMD_DRY: usize = 4;
const CMD_WET: usize = 5;
const CMD_QUIT: usize = 6;
const CMD_NEXT: usize = 7;
const CMD_MONITOR: usize = 8;
const CMD_VOICE: usize = 9;
const CMD_PROFILE: usize = 1000;

/// Menu native. Vòng lặp của nó gọi lại hàm cửa sổ, nên không được giữ `STATE` trong lúc mở.
fn show_menu(window: HWND, at: POINT, view: &TrayView) -> usize {
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let build = || -> windows::core::Result<usize> {
        // SAFETY: mọi menu do hàm này tạo; menu con thuộc menu cha nên hủy cùng nhau. Chuỗi được
        // Windows chép lại ngay trong lệnh gọi.
        unsafe {
            let menu = CreatePopupMenu()?;
            let add = |menu, flags, id, text: &str| {
                AppendMenuW(menu, MF_STRING | flags, id, &HSTRING::from(text))
            };
            add(menu, MF_ENABLED, CMD_OPEN, t!("Mở NineVox", "Open NineVox"))?;
            SetMenuDefaultItem(menu, CMD_OPEN as u32, 0)?;
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            let ready = if view.active || view.can_start {
                MF_ENABLED
            } else {
                MF_GRAYED
            };
            let stream = if view.active { "Stop" } else { "Start" };
            add(menu, ready, CMD_STREAM, stream)?;
            let mute = t!("Mute (tắt mic)", "Mute mic");
            add(menu, check(view.muted), CMD_MUTE, mute)?;
            // Bật khi đang dừng thì NineVox tự Start, nên cần đủ thiết bị như Start.
            let listen = t!("Nghe thử qua tai nghe", "Listen in headphones");
            add(menu, ready | check(view.monitor), CMD_MONITOR, listen)?;
            let name = &view.voice_name;
            let voice = tf!("Đổi giọng: {name}", "Voice changer: {name}");
            add(menu, check(view.voice), CMD_VOICE, &voice)?;
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            add(menu, MF_ENABLED, CMD_DRY, t!("A · Gốc", "A · Original"))?;
            add(
                menu,
                MF_ENABLED,
                CMD_WET,
                t!("B · Đã xử lý", "B · Processed"),
            )?;
            let current = if view.bypass { CMD_DRY } else { CMD_WET };
            CheckMenuRadioItem(menu, CMD_DRY as u32, CMD_WET as u32, current as u32, 0)?;
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            if !view.profiles.is_empty() {
                let list = CreatePopupMenu()?;
                for (i, (id, name)) in view.profiles.iter().enumerate() {
                    // "&" là ký hiệu phím tắt trong menu, phải viết đôi để hiện đúng.
                    add(list, MF_ENABLED, CMD_PROFILE + i, &name.replace('&', "&&"))?;
                    if Some(*id) == view.active_profile {
                        let (first, at) = (CMD_PROFILE as u32, (CMD_PROFILE + i) as u32);
                        CheckMenuRadioItem(list, first, at, at, 0)?;
                    }
                }
                AppendMenuW(list, MF_SEPARATOR, 0, None)?;
                let next = t!("Profile tiếp theo", "Next profile");
                add(list, MF_ENABLED, CMD_NEXT, next)?;
                AppendMenuW(menu, MF_POPUP, list.0 as usize, w!("Profile"))?;
                AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            }
            add(menu, MF_ENABLED, CMD_QUIT, t!("Thoát", "Exit"))?;
            // Thiếu lệnh này thì menu không tự đóng khi bấm ra ngoài.
            let _ = SetForegroundWindow(window);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
            let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, window, None);
            let _ = DestroyMenu(menu);
            Ok(chosen.0 as usize)
        }
    };
    build().unwrap_or_else(|e| {
        log(&format!("Không mở được menu tray: {e}"));
        0
    })
}

fn run_menu(window: HWND, at: POINT) {
    let Some(mut view) = with_state(|s| s.view.clone()) else {
        return;
    };
    let _ = with_state(|s| {
        // Phím tắt có thể vừa đổi trạng thái mà UI chưa kịp gửi bản mới.
        view.muted = s.controls.muted.load(Relaxed);
        view.bypass = s.controls.bypass.load(Relaxed);
    });
    let chosen = show_menu(window, at, &view);
    with_state(|s| match chosen {
        CMD_OPEN => s.emit(ShellEvent::ShowWindow),
        CMD_STREAM => s.emit(ShellEvent::ToggleStream),
        CMD_MUTE => s.toggle_mute(),
        CMD_MONITOR => s.emit(ShellEvent::ToggleMonitor),
        CMD_VOICE => s.emit(ShellEvent::ToggleVoice),
        CMD_DRY | CMD_WET => {
            s.controls.bypass.store(chosen == CMD_DRY, Relaxed);
            s.emit(ShellEvent::BypassChanged);
        }
        CMD_NEXT => s.emit(ShellEvent::NextProfile),
        CMD_QUIT => s.emit(ShellEvent::Quit),
        CMD_PROFILE.. => {
            if let Some((id, _)) = view.profiles.get(chosen - CMD_PROFILE) {
                s.emit(ShellEvent::ApplyProfile(*id));
            }
        }
        _ => {}
    });
}

extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        MSG_COMMAND => {
            if with_state(State::drain_commands) == Some(true) {
                // SAFETY: cửa sổ do chính luồng này tạo.
                let _ = unsafe { DestroyWindow(window) };
            }
        }
        MSG_SHOW => _ = with_state(|s| s.emit(ShellEvent::ShowWindow)),
        MSG_TRAY => match (l.0 & 0xffff) as u32 {
            NIN_SELECT | NIN_KEYSELECT => _ = with_state(|s| s.emit(ShellEvent::ShowWindow)),
            WM_CONTEXTMENU => {
                // Tọa độ có dấu: màn hình phụ có thể nằm bên trái hoặc phía trên màn hình chính.
                let coordinate = |v: usize| i32::from(v as u16 as i16);
                let at = POINT {
                    x: coordinate(w.0),
                    y: coordinate(w.0 >> 16),
                };
                run_menu(window, at);
            }
            _ => {}
        },
        WM_HOTKEY | MSG_CHORD => {
            with_state(|s| {
                if let Some(action) = s.hotkeys.action(w.0 as i32) {
                    s.run_hotkey(action);
                }
            });
        }
        WM_SETTINGCHANGE | WM_DWMCOLORIZATIONCOLORCHANGED => {
            with_state(|s| {
                let look = SystemLook::read();
                if look != s.look {
                    s.look = look;
                    s.emit(ShellEvent::LookChanged(look));
                }
            });
        }
        WM_DESTROY => {
            if let Some(Some(mut state)) =
                STATE.with(|cell| cell.try_borrow_mut().ok().map(|mut s| s.take()))
            {
                let mut registrar = WindowsHotkeys {
                    window,
                    hook: &mut state.hook,
                };
                state.hotkeys.apply(&[], &mut registrar);
                let data = state.data();
                // SAFETY: gỡ đúng icon đã thêm, rồi hủy handle không còn ai dùng.
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &raw const data);
                    if let Some(icon) = state.icon {
                        let _ = DestroyIcon(icon);
                    }
                }
            }
            // SAFETY: kết thúc vòng lặp thông điệp của chính luồng này.
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            let recreated = with_state(|s| {
                let recreated = message == s.taskbar_created && message != 0;
                if recreated {
                    s.shown = false;
                    s.refresh_icon();
                }
                recreated
            });
            if recreated != Some(true) {
                // SAFETY: chuyển tiếp nguyên vẹn thông điệp không xử lý.
                return unsafe { DefWindowProcW(window, message, w, l) };
            }
        }
    }
    LRESULT(0)
}

fn run(mut state: State, ready: &Sender<Result<isize, Text>>) {
    let create = || -> windows::core::Result<HWND> {
        // SAFETY: lớp và cửa sổ dùng hàm `on_message` tĩnh cùng tên lớp tĩnh. Cửa sổ thường (không
        // phải message-only) vì cần nhận thông điệp phát rộng về theme và taskbar.
        unsafe {
            let module = GetModuleHandleW(None)?.into();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(on_message),
                hInstance: module,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassExW(&raw const class);
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                CLASS,
                w!("NineVox"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                None,
            )
        }
    };
    let window = match create() {
        Ok(window) => window,
        Err(e) => {
            let _ = ready.send(Err(Text::raw(e.to_string())));
            return;
        }
    };
    state.window = window;
    // SAFETY: tên thông điệp là chuỗi tĩnh.
    state.taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    STATE.with(|cell| *cell.borrow_mut() = Some(state));
    let _ = ready.send(Ok(window.0 as isize));
    let mut message = MSG::default();
    // SAFETY: vòng lặp thông điệp chuẩn; GetMessageW trả -1 khi lỗi nên so sánh > 0.
    unsafe {
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AccentChoice;
    use crate::dsp::settings::{VoiceKind, VoiceMode};

    #[test]
    fn tooltip_names_state_and_profile_and_fits() {
        let view = TrayView {
            state: LogoState::Muted,
            profiles: vec![(1, "Game".into()), (2, "đ".repeat(40))],
            active_profile: Some(2),
            ..Default::default()
        };
        let tip = view.tooltip();
        assert!(
            tip.starts_with("NineVox: đang tắt mic\nProfile: đđ"),
            "{tip}"
        );
        assert!(tip.encode_utf16().count() < 128);
        set_lang(Lang::En);
        assert!(
            view.tooltip()
                .starts_with("NineVox: mic muted\nProfile: đđ")
        );
    }

    #[test]
    fn tooltip_says_when_the_voice_is_changed() {
        let mut view = TrayView {
            state: LogoState::Running,
            voice: true,
            profiles: vec![(1, "đ".repeat(40))],
            active_profile: Some(1),
            ..Default::default()
        };
        for lang in [Lang::Vi, Lang::En] {
            set_lang(lang);
            // Tên dài nhất: giọng AI kèm trạng thái, như `NineVoxApp::update_shell` ghép.
            let ai = tf!(
                "{}: AI chưa kết nối",
                "{}: AI not connected",
                VoiceKind::Ai.label()
            );
            for name in [VoiceKind::Dsp(VoiceMode::Female).label(), &ai] {
                view.voice_name = name.into();
                let tip = view.tooltip();
                assert!(tip.contains(name), "{tip}");
                assert!(tip.encode_utf16().count() < 128, "{tip}");
            }
        }
        view.voice = false;
        assert!(!view.tooltip().contains(&view.voice_name));
    }

    /// Màu của tông chỉ hiện khi đang chạy; mute, bypass, lỗi và đã dừng giữ màu trung tính như cũ.
    #[test]
    fn only_the_running_icon_takes_the_theme_colors() {
        for (tone, light_taskbar) in AccentChoice::ALL
            .into_iter()
            .flat_map(|tone| [(tone, false), (tone, true)])
        {
            let logo = crate::logo::bars(tone, light_taskbar);
            let colors = |state| {
                let view = TrayView {
                    state,
                    logo,
                    light_taskbar,
                    ..Default::default()
                };
                view.icon_colors()
            };
            assert_eq!(colors(LogoState::Running), logo);
            for state in [
                LogoState::Stopped,
                LogoState::Muted,
                LogoState::Bypass,
                LogoState::Error,
            ] {
                assert!(colors(state).iter().all(|c| !logo.contains(c)), "{state:?}");
            }
        }
    }

    #[test]
    fn icon_builds_for_every_state() {
        for state in [
            LogoState::Running,
            LogoState::Stopped,
            LogoState::Muted,
            LogoState::Bypass,
            LogoState::Error,
        ] {
            let icon = make_icon(&TrayView {
                state,
                ..Default::default()
            });
            // SAFETY: icon vừa tạo, không ai khác giữ.
            unsafe { DestroyIcon(icon.unwrap()).unwrap() };
        }
    }
}
