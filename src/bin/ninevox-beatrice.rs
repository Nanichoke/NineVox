//! Tiến trình giọng AI của NineVox. NineVox tự mở và tự đóng nó; mở bằng tay thì nó thoát ngay.
//!
//! File này không chứa Beatrice hay model nào. Nó chỉ nạp engine VST3 trong thư mục mà người dùng đã chọn.

#![windows_subsystem = "windows"]

fn main() {
    ninevox::ai::sidecar::run(std::env::args().nth(1));
}
