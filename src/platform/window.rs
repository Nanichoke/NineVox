//! Hiệu ứng DWM trên cửa sổ chính.

use std::ffi::c_void;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_CLOAK,
    DWMWA_SYSTEMBACKDROP_TYPE, DWMWINDOWATTRIBUTE, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, InvalidateRect};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, DestroyIcon, GCLP_HBRBACKGROUND, GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL,
    SM_CXICON, SM_CXSMICON, SendMessageW, SetClassLongPtrW, WM_SETICON,
};
use windows::core::BOOL;

use crate::logo::{BarColors, LogoState, rasterize};

/// Icon từ ảnh RGBA vuông. Người gọi phải hủy nó.
pub(super) fn icon_from_rgba(size: usize, mut pixels: Vec<u8>) -> Option<HICON> {
    assert_eq!(pixels.len(), size * size * 4);
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2); // Windows dùng BGRA.
    }
    // Mặt nạ 1 bit, mỗi hàng tròn 2 byte. Icon 32 bit dùng kênh alpha nên để trống.
    let mask = vec![0u8; size.div_ceil(16) * 2 * size];
    let side = size as i32;
    // SAFETY: hai mảng dài đúng theo cỡ đã khai báo và còn sống; Windows chép dữ liệu ngay.
    unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), pixels.as_ptr()) }.ok()
}

/// Icon đang gắn vào cửa sổ. Phải sống tới khi cửa sổ nhận icon khác.
pub struct WindowIcons([Option<HICON>; 2]);

impl Drop for WindowIcons {
    fn drop(&mut self) {
        for icon in self.0.into_iter().flatten() {
            // SAFETY: icon do `set_logo` tạo và chỉ bị hủy ở đây.
            let _ = unsafe { DestroyIcon(icon) };
        }
    }
}

/// Handle cửa sổ dạng số, để gửi được sang luồng khác.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowHandle(pub isize);

impl WindowHandle {
    pub fn of(source: &impl HasWindowHandle) -> Option<Self> {
        match source.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(Self(h.hwnd.get())),
            _ => None,
        }
    }

    fn set<T>(self, attribute: DWMWINDOWATTRIBUTE, value: &T) -> bool {
        let pointer = std::ptr::from_ref(value).cast::<c_void>();
        // SAFETY: con trỏ và kích thước cùng thuộc một `T`; HWND cũ chỉ làm lệnh gọi báo lỗi.
        unsafe {
            DwmSetWindowAttribute(HWND(self.0 as _), attribute, pointer, size_of::<T>() as u32)
        }
        .is_ok()
    }

    /// Bật/tắt nền acrylic phía sau cửa sổ. Trả về `false` nếu Windows không nhận; khi đó app phải
    /// tự vẽ nền đặc.
    pub fn set_glass(self, on: bool) -> bool {
        let kind: DWM_SYSTEMBACKDROP_TYPE = if on {
            self.clear_backing();
            DWMSBT_TRANSIENTWINDOW
        } else {
            DWMSBT_NONE
        };
        // Lề -1 cho nền của DWM phủ cả vùng nội dung, 0 để trả lại bình thường.
        let edge = if on { -1 } else { 0 };
        let margins = MARGINS {
            cxLeftWidth: edge,
            cxRightWidth: edge,
            cyTopHeight: edge,
            cyBottomHeight: edge,
        };
        // SAFETY: con trỏ tới biến cục bộ hợp lệ.
        let extended =
            unsafe { DwmExtendFrameIntoClientArea(HWND(self.0 as _), &raw const margins) }.is_ok();
        self.set(DWMWA_SYSTEMBACKDROP_TYPE, &kind) && extended
    }

    /// Dưới lớp vẽ của DirectX, cửa sổ còn một bề mặt GDI mặc định trắng đặc, che mất nền của DWM.
    /// Màu đen của GDI có alpha 0, nên để Windows xóa nền bằng màu đen, kể cả sau khi đổi cỡ.
    fn clear_backing(self) {
        let window = HWND(self.0 as _);
        // SAFETY: cọ có sẵn của hệ thống không cần hủy; lớp cửa sổ do winit tạo trong tiến trình này.
        unsafe {
            let black = GetStockObject(BLACK_BRUSH);
            SetClassLongPtrW(window, GCLP_HBRBACKGROUND, black.0 as isize);
            let _ = InvalidateRect(Some(window), None, true);
        }
    }

    /// Đổi icon trên thanh tiêu đề và taskbar khi app đang mở.
    pub fn set_logo(self, colors: &BarColors) -> WindowIcons {
        WindowIcons(
            [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)].map(|(kind, metric)| {
                // SAFETY: chỉ đọc một số liệu của hệ thống.
                let size = unsafe { GetSystemMetrics(metric) }.clamp(16, 256) as usize;
                let icon =
                    icon_from_rgba(size, rasterize(LogoState::Running, size, colors, [0; 3]))?;
                // SAFETY: icon sống tới khi `WindowIcons` bị hủy; HWND cũ chỉ làm lệnh gọi vô hiệu.
                unsafe {
                    SendMessageW(
                        HWND(self.0 as _),
                        WM_SETICON,
                        Some(WPARAM(kind as usize)),
                        Some(LPARAM(icon.0 as isize)),
                    )
                };
                Some(icon)
            }),
        )
    }

    /// Giấu cửa sổ khỏi màn hình mà không đổi trạng thái của nó, để mở thẳng xuống tray không
    /// chớp cửa sổ.
    pub fn set_cloaked(self, cloaked: bool) {
        self.set(DWMWA_CLOAK, &BOOL::from(cloaked));
    }
}
