//! Hook bàn phím toàn cục cho tổ hợp hai phím chính, vì `RegisterHotKey` chỉ nhận một phím chính.
//!
//! Hook chỉ tồn tại khi có tổ hợp như vậy đang bật. Windows chờ hook trả lời rồi mới giao phím cho ứng
//! dụng, nên nó có luồng riêng không làm việc gì khác. Không phím nào được ghi lại hay gửi đi đâu.

use std::cell::RefCell;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::chords::{Chords, Held, KeyEvent, is_modifier};
use crate::hotkey::{Hotkey, HotkeyAction};
use crate::i18n::{Text, text};

struct Hook {
    chords: Chords,
    window: HWND,
    message: u32,
}

thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

/// Hook đang cài. Hủy giá trị này là gỡ hook.
pub struct KeyHook {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl KeyHook {
    /// Mỗi lần đủ tổ hợp, `window` nhận `message` với `WPARAM` là `HotkeyAction::id`.
    pub fn start(
        chords: &[(HotkeyAction, Hotkey)],
        window: HWND,
        message: u32,
    ) -> Result<Self, Text> {
        let failed = |e: String| {
            text!(
                "không cài được bộ theo dõi tổ hợp hai phím: {e}",
                "the two-key hotkey watcher could not be installed: {e}"
            )
        };
        let chords = Chords::new(chords);
        let window = window.0 as isize;
        let (ready_tx, ready) = channel();
        let thread = std::thread::Builder::new()
            .name("ninevox-keys".into())
            .spawn(move || {
                let hook = Hook {
                    chords,
                    window: HWND(window as _),
                    message,
                };
                HOOK.with(|cell| *cell.borrow_mut() = Some(hook));
                run(&ready_tx);
            })
            .map_err(|e| failed(e.to_string()))?;
        match ready.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) => Err(failed(e.to_string())),
            Err(e) => Err(failed(e.to_string())),
        }
    }
}

impl Drop for KeyHook {
    fn drop(&mut self) {
        // SAFETY: chỉ gửi WM_QUIT tới luồng do `start` tạo; hàng đợi của nó có từ trước khi báo sẵn sàng.
        let sent = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take()
            && sent.is_ok()
        {
            let _ = thread.join();
        }
    }
}

fn run(ready: &Sender<windows::core::Result<u32>>) {
    let mut message = MSG::default();
    // SAFETY: hàm hook là hàm tĩnh, chỉ được gọi trên chính luồng này trong lúc nó chờ thông điệp, và
    // được gỡ trước khi luồng kết thúc.
    unsafe {
        // Game chiếm hết CPU cũng không được làm chậm việc gõ phím.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        // Tạo hàng đợi thông điệp để `Drop` luôn gửi được WM_QUIT.
        let _ = PeekMessageW(&raw mut message, None, 0, 0, PM_NOREMOVE);
        let hook = GetModuleHandleW(None).and_then(|module| {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), Some(module.into()), 0)
        });
        let hook = match hook {
            Ok(hook) => hook,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        let _ = ready.send(Ok(GetCurrentThreadId()));
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {}
        let _ = UnhookWindowsHookEx(hook);
    }
}

fn is_down(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: chỉ đọc trạng thái một phím.
    unsafe { GetAsyncKeyState(vk.0.into()) < 0 }
}

/// Phím do phần mềm khác gửi (điều khiển từ xa, trợ năng) được coi như phím thật, giống
/// `RegisterHotKey`. NineVox không tự gửi các phím trong tổ hợp nên không có vòng lặp.
fn swallow(message: u32, key: &KBDLLHOOKSTRUCT) -> bool {
    let Ok(vk) = u8::try_from(key.vkCode) else {
        return false;
    };
    let event = KeyEvent {
        vk,
        scan: key.scanCode,
        down: matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN),
        was_down: is_modifier(vk) && is_down(VIRTUAL_KEY(vk.into())),
        time: key.time,
    };
    HOOK.with(|cell| {
        let mut cell = cell.try_borrow_mut().ok()?;
        let hook = cell.as_mut()?;
        let held = Held {
            ctrl: is_down(VK_CONTROL),
            alt: is_down(VK_MENU),
            shift: is_down(VK_SHIFT),
            win: is_down(VK_LWIN) || is_down(VK_RWIN),
            right_alt: is_down(VK_RMENU),
        };
        let verdict = hook.chords.feed(event, held);
        if let Some(action) = verdict.fire {
            let id = WPARAM(action.id() as usize);
            // SAFETY: chỉ đặt thông điệp vào hàng đợi, không chờ; HWND đã hủy thì báo lỗi.
            let _ = unsafe { PostMessageW(Some(hook.window), hook.message, id, LPARAM(0)) };
        }
        Some(verdict.swallow)
    })
    .unwrap_or(false)
}

extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: với HC_ACTION, Windows đưa con trỏ tới KBDLLHOOKSTRUCT hợp lệ trong suốt lệnh gọi.
    if code == HC_ACTION as i32 && swallow(w.0 as u32, unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) })
    {
        return LRESULT(1);
    }
    // SAFETY: chuyển tiếp nguyên vẹn cho hook kế tiếp.
    unsafe { CallNextHookEx(None, code, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dùng tổ hợp không bàn phím nào có, để không giữ phím của người đang dùng máy.
    #[test]
    fn hook_installs_and_leaves_with_its_owner() {
        let keys = "Ctrl+Alt+Shift+F23+F24".parse().unwrap();
        for _ in 0..3 {
            let hook = KeyHook::start(&[(HotkeyAction::Mute, keys)], HWND::default(), WM_NULL);
            let hook = hook.unwrap();
            let id = hook.thread_id;
            drop(hook);
            // SAFETY: luồng đã kết thúc thì Windows chỉ báo lỗi.
            let gone = unsafe { PostThreadMessageW(id, WM_NULL, WPARAM(0), LPARAM(0)) };
            assert!(gone.is_err());
        }
    }
}
