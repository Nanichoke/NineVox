//! Clipboard văn bản của Windows. eframe được build không kèm clipboard hệ thống, nên tự gọi Win32
//! thay vì thêm dependency.

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;

struct Open;

impl Open {
    fn new() -> Option<Self> {
        // Ứng dụng khác có thể đang giữ clipboard trong chốc lát.
        for _ in 0..5 {
            // SAFETY: không có điều kiện tiên quyết; cân bằng với CloseClipboard khi hủy.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Some(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: chỉ tồn tại sau khi OpenClipboard thành công trên cùng luồng.
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn read() -> Option<String> {
    let _open = Open::new()?;
    // SAFETY: clipboard đang mở nên handle còn hợp lệ; chỉ đọc trong kích thước GlobalSize báo.
    unsafe {
        let handle = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0.into()).ok()?.0);
        let data = GlobalLock(handle) as *const u16;
        if data.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(data, GlobalSize(handle) / 2);
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        let text = String::from_utf16_lossy(&units[..end]);
        let _ = GlobalUnlock(handle);
        Some(text.replace("\r\n", "\n"))
    }
}

pub fn write(text: &str) -> bool {
    let units = super::wide(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
    let Some(_open) = Open::new() else {
        return false;
    };
    // SAFETY: vùng nhớ cấp đủ `units.len() * 2` byte trước khi chép; sau SetClipboardData thành
    // công thì Windows sở hữu nó, thất bại thì tự giải phóng.
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) else {
            return false;
        };
        let target = GlobalLock(memory) as *mut u16;
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), target, units.len());
        let _ = GlobalUnlock(memory);
        let done = EmptyClipboard().is_ok()
            && SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0))).is_ok();
        if !done {
            let _ = GlobalFree(Some(memory));
        }
        done
    }
}
