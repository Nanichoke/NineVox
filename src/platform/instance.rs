//! Chỉ một NineVox chạy tại một thời điểm, để không có hai đường tiếng cùng ghi vào một cáp.

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

/// Giữ suốt đời tiến trình; Windows tự trả khi tiến trình kết thúc, kể cả khi crash.
#[derive(Debug)]
pub struct InstanceLock(HANDLE);

impl InstanceLock {
    pub const NAME: &str = "Local\\NineVox.SingleInstance";

    /// `None` nếu đã có instance khác. Không tạo được mutex thì vẫn cho chạy.
    pub fn acquire(name: &str) -> Option<Self> {
        let name = super::wide(name);
        // SAFETY: `name` kết thúc bằng NUL và sống suốt lệnh gọi; GetLastError đọc ngay sau đó.
        let (handle, exists) = unsafe {
            let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
            (handle, GetLastError() == ERROR_ALREADY_EXISTS)
        };
        let lock = Self(handle.unwrap_or_default());
        (!exists).then_some(lock)
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: handle do CreateMutexW trả về và chỉ đóng một lần.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::InstanceLock;

    #[test]
    fn second_instance_is_refused_until_the_first_exits() {
        let name = format!("Local\\NineVox.Test.{}", std::process::id());
        let first = InstanceLock::acquire(&name);
        assert!(first.is_some());
        assert!(InstanceLock::acquire(&name).is_none());
        assert!(
            InstanceLock::acquire(&name).is_none(),
            "lần bị từ chối không giữ khóa"
        );
        drop(first);
        assert!(InstanceLock::acquire(&name).is_some());
    }
}
