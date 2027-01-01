//! Hộp thoại mở/lưu file của Windows, chạy trên luồng riêng để cửa sổ chính không đứng.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::JoinHandle;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileDialog,
    IFileOpenDialog, IFileSaveDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
use windows::core::{Interface, PCWSTR, w};

use crate::i18n::t;

/// Hộp báo lỗi gốc của Windows, không cần renderer của app. Chạy trên luồng riêng để không bơm thông
/// điệp vào cửa sổ chính khi nó đang hỏng; `join` nếu cần chờ người dùng bấm OK.
pub fn show_error(text: &str) -> JoinHandle<()> {
    let text = super::wide(text);
    std::thread::spawn(move || {
        let style = MB_OK | MB_ICONERROR | MB_SETFOREGROUND;
        // SAFETY: chuỗi kết thúc bằng NUL và sống suốt lệnh gọi.
        unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), w!("NineVox"), style) };
    })
}

/// Thứ cần chọn.
enum Wanted {
    /// Mở một file có sẵn.
    File,
    /// Lưu, kèm tên file gợi ý.
    SaveAs(String),
    Folder,
}

/// Hộp thoại đang mở.
pub struct FileDialog(Receiver<Option<PathBuf>>);

pub enum Answer {
    Pending,
    Cancelled,
    Chosen(PathBuf),
}

impl FileDialog {
    /// `save_as` là tên file gợi ý khi lưu; `None` để mở file có sẵn.
    pub fn json(
        owner: Option<isize>,
        save_as: Option<String>,
        done: impl FnOnce() + Send + 'static,
    ) -> Self {
        // Lấy chữ ở đây: luồng của hộp thoại không biết ngôn ngữ đang dùng.
        let kind = t!("Profile NineVox (*.json)", "NineVox profile (*.json)");
        let wanted = save_as.map_or(Wanted::File, Wanted::SaveAs);
        Self::open(owner, wanted, kind, done)
    }

    /// Chọn một thư mục có sẵn.
    pub fn folder(owner: Option<isize>, done: impl FnOnce() + Send + 'static) -> Self {
        Self::open(owner, Wanted::Folder, "", done)
    }

    fn open(
        owner: Option<isize>,
        wanted: Wanted,
        kind: &str,
        done: impl FnOnce() + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        let kind = super::wide(kind);
        std::thread::spawn(move || {
            let _ = tx.send(ask(owner, &wanted, &kind).ok());
            done();
        });
        Self(rx)
    }

    pub fn poll(&self) -> Answer {
        match self.0.try_recv() {
            Ok(Some(path)) => Answer::Chosen(path),
            Ok(None) | Err(TryRecvError::Disconnected) => Answer::Cancelled,
            Err(TryRecvError::Empty) => Answer::Pending,
        }
    }
}

/// `kind` là tên loại file, kết thúc bằng NUL.
fn ask(owner: Option<isize>, wanted: &Wanted, kind: &[u16]) -> windows::core::Result<PathBuf> {
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: cân với CoInitializeEx thành công bên dưới, cùng luồng.
            unsafe { CoUninitialize() }
        }
    }
    // SAFETY: COM khởi tạo trước và hủy sau mọi đối tượng (thứ tự khai báo); các chuỗi UTF-16 sống
    // suốt các lệnh gọi dùng chúng.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let _com = Com;
        let dialog: IFileDialog = if matches!(wanted, Wanted::SaveAs(_)) {
            let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
            d.cast()?
        } else {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            d.cast()?
        };
        if let Wanted::Folder = wanted {
            dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        } else {
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: PCWSTR(kind.as_ptr()),
                pszSpec: w!("*.json"),
            }])?;
            dialog.SetDefaultExtension(w!("json"))?;
        }
        if let Wanted::SaveAs(name) = wanted {
            let name = super::wide(name);
            dialog.SetFileName(PCWSTR(name.as_ptr()))?;
        }
        dialog.Show(owner.map(|h| HWND(h as _)))?;
        let raw = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0 as _));
        Ok(path?.into())
    }
}

/// Đổi tên profile thành tên file hợp lệ trên Windows, giữ tiếng Việt.
pub fn file_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
                '-'
            } else {
                c
            }
        })
        .collect();
    format!("NineVox - {}.json", safe.trim_end_matches(['.', ' ']))
}

#[cfg(test)]
mod tests {
    #[test]
    fn file_name_is_valid_on_windows() {
        assert_eq!(super::file_name("Họp: A/B?"), "NineVox - Họp- A-B-.json");
        assert_eq!(super::file_name("Đêm khuya..."), "NineVox - Đêm khuya.json");
    }
}
