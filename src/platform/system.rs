//! Đọc giao diện của Windows (trong suốt, giảm chuyển động, tương phản cao) và vài thao tác hệ thống.

use std::path::Path;
use std::sync::OnceLock;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_ACTION,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

use crate::i18n::{Lang, Text, text};

/// Thiết lập giao diện của Windows mà NineVox theo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemLook {
    pub transparency: bool,
    pub animations: bool,
    pub high_contrast: bool,
    /// Thanh taskbar sáng, để chọn màu icon tray đọc được.
    pub light_taskbar: bool,
    /// Số bản dựng Windows; kính DWM cần từ 22621 (Windows 11 22H2).
    pub build: u32,
}

impl Default for SystemLook {
    fn default() -> Self {
        Self {
            transparency: false,
            animations: true,
            high_contrast: false,
            light_taskbar: false,
            build: 0,
        }
    }
}

fn read_dword(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let (mut data, mut size) = (0u32, 4u32);
    // SAFETY: vùng nhận dài đúng 4 byte như `size` khai báo; RRF_RT_REG_DWORD chặn kiểu khác.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&raw mut size),
        )
    };
    (result == ERROR_SUCCESS).then_some(data)
}

fn read_text(machine: bool, key: PCWSTR, value: PCWSTR) -> Option<String> {
    let root = if machine {
        HKEY_LOCAL_MACHINE
    } else {
        HKEY_CURRENT_USER
    };
    let mut data = [0u16; 1024];
    let mut size = size_of_val(&data) as u32;
    // SAFETY: `size` đúng bằng số byte của `data`; hàm luôn kết thúc chuỗi bằng NUL.
    let result = unsafe {
        RegGetValueW(
            root,
            key,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    let end = data.iter().position(|u| *u == 0)?;
    (result == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&data[..end]))
}

impl SystemLook {
    pub fn read() -> Self {
        let personalize = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let parameter = |action: SYSTEM_PARAMETERS_INFO_ACTION| {
            let mut value = BOOL(1);
            // SAFETY: cả hai tham số dùng ở đây ghi đúng một BOOL.
            let ok = unsafe {
                SystemParametersInfoW(
                    action,
                    0,
                    Some((&raw mut value).cast()),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                )
            };
            ok.is_err() || value.as_bool()
        };
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        // SAFETY: struct có cbSize đúng như API yêu cầu.
        let contrast_known = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some((&raw mut contrast).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        let version = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        Self {
            transparency: read_dword(personalize, w!("EnableTransparency")) == Some(1),
            animations: parameter(SPI_GETCLIENTAREAANIMATION),
            high_contrast: contrast_known.is_ok() && contrast.dwFlags.0 & HCF_HIGHCONTRASTON.0 != 0,
            light_taskbar: read_dword(personalize, w!("SystemUsesLightTheme")) == Some(1),
            build: read_text(true, version, w!("CurrentBuildNumber"))
                .and_then(|b| b.parse().ok())
                .unwrap_or(0),
        }
    }
}

/// Danh sách tên ngôn ngữ hiển thị (`vi-VN`, `en-US`), ngôn ngữ đang dùng đứng đầu.
fn ui_languages() -> Vec<String> {
    let (mut count, mut size) = (0, 0);
    // SAFETY: lần đầu chỉ hỏi cỡ; lần hai vùng nhận dài đúng `size` đơn vị như Windows yêu cầu.
    let read = unsafe {
        GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &raw mut count, None, &raw mut size)
            .and_then(|()| {
                let mut names = vec![0u16; size as usize];
                let buffer = Some(PWSTR(names.as_mut_ptr()));
                GetUserPreferredUILanguages(
                    MUI_LANGUAGE_NAME,
                    &raw mut count,
                    buffer,
                    &raw mut size,
                )?;
                Ok(names)
            })
    };
    read.unwrap_or_default()
        .split(|unit| *unit == 0)
        .filter(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// Chỉ xét ngôn ngữ đang hiển thị. Không đọc được thì dùng tiếng Anh.
fn pick_lang(ui_languages: &[String]) -> Lang {
    let first = ui_languages.first().map(|name| name.to_lowercase());
    match first.as_deref().map(|name| name.split('-').next()) {
        Some(Some("vi")) => Lang::Vi,
        _ => Lang::En,
    }
}

/// Ngôn ngữ theo Windows. Windows chỉ đổi ngôn ngữ hiển thị sau khi đăng nhập lại, nên đọc một lần.
pub fn system_lang() -> Lang {
    static LANG: OnceLock<Lang> = OnceLock::new();
    *LANG.get_or_init(|| pick_lang(&ui_languages()))
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("NineVox");
/// Tham số dòng lệnh để mở thẳng xuống tray.
pub const TRAY_ARG: &str = "--tray";

/// Lệnh khởi động cùng Windows. Registry của người dùng là nơi duy nhất lưu lựa chọn này.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Autostart {
    pub enabled: bool,
    pub to_tray: bool,
}

fn run_command(exe: &Path, to_tray: bool) -> String {
    let arg = if to_tray {
        format!(" {TRAY_ARG}")
    } else {
        String::new()
    };
    format!("\"{}\"{arg}", exe.display())
}

impl Autostart {
    /// Chỉ tính là bật khi lệnh trỏ đúng tới bản NineVox đang chạy.
    pub fn read() -> Self {
        let command = read_text(false, RUN_KEY, RUN_VALUE).unwrap_or_default();
        let exe = std::env::current_exe().unwrap_or_default();
        let is = |to_tray| command.eq_ignore_ascii_case(&run_command(&exe, to_tray));
        Self {
            enabled: is(true) || is(false),
            to_tray: is(true),
        }
    }

    pub fn write(self) -> Result<(), Text> {
        let result = if self.enabled {
            let exe = std::env::current_exe().map_err(|e| Text::raw(e.to_string()))?;
            let command = super::wide(&run_command(&exe, self.to_tray));
            // SAFETY: `command` kết thúc bằng NUL, kích thước tính cả NUL như REG_SZ yêu cầu.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN_KEY,
                    RUN_VALUE,
                    REG_SZ.0,
                    Some(command.as_ptr().cast()),
                    size_of_val(command.as_slice()) as u32,
                )
            }
        } else {
            // SAFETY: các chuỗi là hằng tĩnh.
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) }
        };
        if result == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(text!(
                "Windows không cho đổi mục khởi động: {}",
                "Windows did not allow changing the startup entry: {}",
                windows::core::Error::from(result.to_hresult()).message()
            ))
        }
    }
}

/// Mở thư mục bằng Explorer, trang web bằng trình duyệt mặc định, hay file bằng ứng dụng mặc định.
fn open(target: &HSTRING) -> bool {
    open_with(target, &HSTRING::new())
}

fn open_with(target: &HSTRING, arguments: &HSTRING) -> bool {
    // SAFETY: các chuỗi sống suốt lệnh gọi.
    let result = unsafe { ShellExecuteW(None, w!("open"), target, arguments, None, SW_SHOWNORMAL) };
    // Theo tài liệu, giá trị lớn hơn 32 là thành công.
    result.0 as usize > 32
}

/// Mở một file chữ. Máy không có ứng dụng cho đuôi file đó thì dùng Notepad.
pub fn open_text_file(file: &Path) -> Result<(), Text> {
    let name = file.display();
    if !file.is_file() {
        return Err(text!("Không thấy file {name}", "File not found: {name}"));
    }
    let notepad = || open_with(&"notepad.exe".into(), &format!("\"{name}\"").into());
    if open(&HSTRING::from(file)) || notepad() {
        Ok(())
    } else {
        Err(text!(
            "Không mở được file {name}",
            "Could not open the file {name}"
        ))
    }
}

pub fn open_folder(dir: &Path) -> Result<(), Text> {
    let _ = std::fs::create_dir_all(dir);
    if dir.is_dir() && open(&HSTRING::from(dir)) {
        Ok(())
    } else {
        Err(text!(
            "Không mở được thư mục {}",
            "Could not open the folder {}",
            dir.display()
        ))
    }
}

pub fn open_url(url: &str) -> Result<(), Text> {
    if open(&HSTRING::from(url)) {
        Ok(())
    } else {
        Err(text!(
            "Không mở được trình duyệt. Địa chỉ: {url}",
            "Could not open the browser. Address: {url}"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_command_quotes_paths_with_spaces() {
        let exe = Path::new(r"E:\Test app\ninevox.exe");
        assert_eq!(run_command(exe, false), r#""E:\Test app\ninevox.exe""#);
        assert_eq!(
            run_command(exe, true),
            r#""E:\Test app\ninevox.exe" --tray"#
        );
    }

    #[test]
    fn only_vietnamese_windows_gives_vietnamese() {
        let pick =
            |names: &[&str]| pick_lang(&names.iter().map(|n| (*n).into()).collect::<Vec<_>>());
        assert_eq!(pick(&["vi-VN", "en-US"]), Lang::Vi);
        assert_eq!(pick(&["vi"]), Lang::Vi);
        // Tiếng Việt chỉ là ngôn ngữ dự phòng, hoặc mã khác bắt đầu bằng "vi".
        assert_eq!(pick(&["en-US", "vi-VN"]), Lang::En);
        assert_eq!(pick(&["vir-X"]), Lang::En);
        assert_eq!(pick(&["fr-FR"]), Lang::En);
        assert_eq!(pick(&[]), Lang::En, "không đọc được");
    }

    #[test]
    fn windows_reports_a_display_language() {
        let names = ui_languages();
        assert!(names[0].len() >= 2, "{names:?}");
    }

    #[test]
    fn reading_the_look_works_on_this_machine() {
        assert!(SystemLook::read().build >= 10_000);
    }
}
