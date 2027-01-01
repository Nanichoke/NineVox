//! Phần chạm trực tiếp vào Windows, ngoài đường tiếng. Không file nào ở đây chạy trong audio thread.

pub mod clipboard;
pub mod dialog;
pub mod hash;
pub mod http;
pub mod instance;
pub mod keyhook;
pub mod shell;
pub mod sound;
pub mod system;
pub mod window;

/// Chuỗi UTF-16 kết thúc bằng NUL cho các hàm Win32.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
