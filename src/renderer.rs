//! Renderer của cửa sổ: wgpu trên DirectX 12. Không bao giờ dò OpenGL hay Vulkan, vì OpenGL của NVIDIA
//! cho ra cửa sổ trắng khi máy không có màn hình đang bật.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use wgpu::{
    Adapter, AdapterInfo, Backends, CompositeAlphaMode, DeviceDescriptor, DeviceType,
    Dx12BackendOptions, Dx12Compiler, Dx12SwapchainKind, Limits, Surface,
};

use crate::i18n::tf;
use crate::logging::log;

/// Bề mặt đã tạo có giữ được kênh alpha hay không. Chỉ biết sau khi chọn xong adapter.
#[derive(Clone, Default)]
pub struct AlphaSupport(Arc<AtomicBool>);

impl AlphaSupport {
    pub fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Một cách khởi tạo đồ họa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub transparent: bool,
    /// Dùng WARP, bộ vẽ DirectX 12 bằng CPU có sẵn trong Windows, thay cho card đồ họa.
    pub software: bool,
}

impl Attempt {
    /// Các cách thử lần lượt cho tới khi mở được cửa sổ.
    pub fn plan(opaque: bool) -> Vec<Self> {
        let attempt = |transparent, software| Self {
            transparent,
            software,
        };
        let mut plan = vec![attempt(false, false), attempt(false, true)];
        if !opaque {
            plan.insert(0, attempt(true, false));
        }
        plan
    }

    pub fn describe(self) -> String {
        format!(
            "DirectX 12, {}, cửa sổ {}",
            if self.software {
                "vẽ bằng CPU (WARP)"
            } else {
                "card đồ họa"
            },
            if self.transparent {
                "trong suốt"
            } else {
                "đặc"
            }
        )
    }

    /// Ghi cách này vào `options`. Kết quả trả về được điền khi eframe tạo cửa sổ.
    pub fn apply(self, options: &mut eframe::NativeOptions) -> AlphaSupport {
        let alpha = AlphaSupport::default();
        let mut setup = WgpuSetupCreateNew::without_display_handle();
        let instance = &mut setup.instance_descriptor;
        instance.backends = Backends::DX12;
        instance.backend_options.dx12 = Dx12BackendOptions {
            // Swapchain gắn thẳng vào cửa sổ không có alpha; muốn kính phải đi qua DirectComposition.
            presentation_system: if self.transparent {
                Dx12SwapchainKind::DxgiFromVisual
            } else {
                Dx12SwapchainKind::DxgiFromHwnd
            },
            // Có sẵn trong Windows; tránh tìm `dxcompiler.dll` lạ trên PATH.
            shader_compiler: Dx12Compiler::Fxc,
            ..Default::default()
        };
        let found = alpha.clone();
        setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
            let adapter = self.select(adapters, surface)?;
            let keeps_alpha = surface.is_some_and(|s| {
                let modes = s.get_capabilities(&adapter).alpha_modes;
                modes.contains(&CompositeAlphaMode::PreMultiplied)
                    || modes.contains(&CompositeAlphaMode::PostMultiplied)
            });
            found
                .0
                .store(self.transparent && keeps_alpha, Ordering::Relaxed);
            Ok(adapter)
        }));
        // Mặc định của egui là 8192, không đủ cho cửa sổ trải qua nhiều màn hình 4K.
        setup.device_descriptor = Arc::new(|adapter| DeviceDescriptor {
            label: Some("NineVox"),
            required_limits: Limits {
                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
                ..Default::default()
            },
            ..Default::default()
        });
        options.renderer = eframe::Renderer::Wgpu;
        options.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
        options.viewport.transparent = Some(self.transparent);
        alpha
    }

    fn select(
        self,
        adapters: &[Adapter],
        surface: Option<&Surface<'_>>,
    ) -> Result<Adapter, String> {
        #[cfg(debug_assertions)]
        if simulated_failure(self) {
            return Err(crate::i18n::t!("lỗi giả lập", "simulated failure").into());
        }
        adapters
            .iter()
            .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
            .filter_map(|a| Some((self.rank(a.get_info().device_type)?, a)))
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, a)| a.clone())
            .ok_or_else(|| {
                tf!(
                    "không adapter nào trong {} cái dùng được",
                    "none of the {} adapters can be used",
                    adapters.len()
                )
            })
    }

    /// Số nhỏ được ưu tiên; `None` là không dùng.
    fn rank(self, kind: DeviceType) -> Option<u8> {
        match kind {
            DeviceType::Cpu => self.software.then_some(0),
            _ if self.software => None,
            DeviceType::DiscreteGpu => Some(0),
            DeviceType::IntegratedGpu => Some(1),
            DeviceType::VirtualGpu | DeviceType::Other => Some(2),
        }
    }
}

/// Chỉ ở bản debug, để thử đường dự phòng: `NINEVOX_FAIL_RENDERER` là `gpu` hoặc `all`.
#[cfg(debug_assertions)]
fn simulated_failure(attempt: Attempt) -> bool {
    match std::env::var("NINEVOX_FAIL_RENDERER").as_deref() {
        Ok("gpu") => !attempt.software,
        Ok("all") => true,
        _ => false,
    }
}

/// Mặc định wgpu panic khi gặp lỗi vẽ, tức là một khung hình hỏng sẽ cắt luôn đường tiếng. Chỉ ghi log
/// rồi bỏ khung hình đó.
pub fn survive_drawing_errors(device: &wgpu::Device) {
    const MAX_LOGGED: u32 = 20;
    let count = AtomicU32::new(0);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        if count.fetch_add(1, Ordering::Relaxed) < MAX_LOGGED {
            log(&format!("Lỗi vẽ, bỏ khung hình: {error}"));
        }
    }));
}

/// Windows đã ngắt thiết bị đồ họa (cập nhật driver, treo GPU) thì trả về lý do. egui panic nếu còn vẽ
/// tiếp, nên phải hỏi trước mỗi khung hình.
pub fn lost_reason(device: &wgpu::Device) -> Option<String> {
    // SAFETY: chỉ đọc trạng thái, không giữ hay hủy thiết bị của wgpu.
    let reason = unsafe {
        let device = device.as_hal::<wgpu::hal::api::Dx12>()?;
        device.raw_device().GetDeviceRemovedReason()
    };
    reason.err().map(|e| e.to_string())
}

/// Dòng log cho biết renderer nào đang thật sự chạy.
pub fn describe(info: &AdapterInfo) -> String {
    format!(
        "renderer wgpu, backend {:?}, adapter {} ({:?}, driver {})",
        info.backend, info.name, info.device_type, info.driver
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPU_KINDS: [DeviceType; 4] = [
        DeviceType::DiscreteGpu,
        DeviceType::IntegratedGpu,
        DeviceType::VirtualGpu,
        DeviceType::Other,
    ];

    #[test]
    fn plan_ends_with_opaque_software_and_respects_opaque() {
        for opaque in [false, true] {
            let plan = Attempt::plan(opaque);
            assert_eq!(plan[0].transparent, !opaque);
            assert!(!plan[0].software, "card đồ họa phải được thử trước");
            let last = plan.last().unwrap();
            assert!(last.software && !last.transparent);
        }
        assert!(Attempt::plan(true).iter().all(|a| !a.transparent));
    }

    #[test]
    fn software_adapter_is_only_used_when_asked() {
        for attempt in Attempt::plan(false) {
            let ranked = attempt.rank(DeviceType::Cpu).is_some();
            assert_eq!(ranked, attempt.software);
            for kind in GPU_KINDS {
                assert_eq!(attempt.rank(kind).is_none(), attempt.software);
            }
        }
        let gpu = Attempt::plan(true)[0];
        assert!(gpu.rank(DeviceType::DiscreteGpu) < gpu.rank(DeviceType::IntegratedGpu));
    }

    #[test]
    fn only_directx_12_is_enabled() {
        for attempt in Attempt::plan(false) {
            let mut options = eframe::NativeOptions::default();
            let alpha = attempt.apply(&mut options);
            assert!(!alpha.get(), "chưa có bề mặt thì chưa được coi là có alpha");
            assert_eq!(options.viewport.transparent, Some(attempt.transparent));
            let WgpuSetup::CreateNew(setup) = &options.wgpu_options.wgpu_setup else {
                panic!("phải tự tạo instance");
            };
            let instance = &setup.instance_descriptor;
            assert_eq!(instance.backends, Backends::DX12);
            let visual = Dx12SwapchainKind::DxgiFromVisual;
            let used = instance.backend_options.dx12.presentation_system;
            assert_eq!(used == visual, attempt.transparent);
        }
    }
}
