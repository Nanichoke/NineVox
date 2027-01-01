//! Log chẩn đoán ra file. Không bao giờ được gọi từ vòng lặp thời gian thực của audio thread.
//! Chỉ ghi thông tin thiết bị/thống kê/lỗi, không ghi nội dung âm thanh.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;

const MAX_LOG_BYTES: u64 = 2_000_000;
static LOG: OnceLock<Mutex<File>> = OnceLock::new();

pub struct LocalTime(SYSTEMTIME);

impl LocalTime {
    pub fn now() -> Self {
        // SAFETY: hàm không có điều kiện tiên quyết, chỉ trả về một struct.
        Self(unsafe { GetLocalTime() })
    }

    /// Dạng dùng cho tên file: `20261227-153012`.
    pub fn file_stamp(&self) -> String {
        let t = &self.0;
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        )
    }

    fn log_stamp(&self) -> String {
        let t = &self.0;
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        )
    }
}

/// Mở `<dir>/ninevox.log`. File quá lớn được chuyển thành `.old.log` (giữ một bản).
pub fn init(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join("ninevox.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        fs::rename(&path, dir.join("ninevox.old.log"))?;
    }
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = LOG.set(Mutex::new(file));
    Ok(())
}

/// Không làm gì nếu chưa `init`. Lỗi ghi log bị bỏ qua để không ảnh hưởng đường tiếng.
pub fn log(message: &str) {
    if let Some(file) = LOG.get()
        && let Ok(mut file) = file.lock()
    {
        // Ghi cả dòng trong một lần để không bị xen kẽ khi có hai tiến trình cùng ghi.
        let line = format!("{} {message}\n", LocalTime::now().log_stamp());
        let _ = file.write_all(line.as_bytes());
    }
}
