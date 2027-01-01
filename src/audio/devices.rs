//! Liệt kê thiết bị, theo dõi thay đổi, nhận diện virtual cable và dịch lỗi WASAPI.
//!
//! Mọi lệnh COM chạy trên luồng riêng ở chế độ MTA. Luồng UI không được khởi tạo COM kiểu MTA
//! vì `winit` cần STA.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CoTaskMemFree, STGM_READ};
use windows::core::GUID;

use wasapi::{
    Device, DeviceEnumerator, DeviceEventCallbacks, DeviceState, Direction, Role, WasapiError,
};

use crate::i18n::{Text, text};
use crate::logging::log;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    /// Mô tả mix format, hoặc lý do không đọc được.
    pub format: Text,
    pub is_default: bool,
    /// Đường dẫn của thiết bị phần cứng đứng sau, ví dụ `{1}.USB\VID_...`. Các đầu của cùng một cáp ảo
    /// có chung đường dẫn này, và người dùng đổi tên thiết bị cũng không đổi nó. Rỗng nếu không đọc được.
    pub hardware: String,
}

impl DeviceInfo {
    /// Driver do phần mềm tạo ra, không có phần cứng thật: cáp ảo, loa ảo của Steam. `None` khi không rõ.
    pub fn is_software(&self) -> Option<bool> {
        let (_, path) = self.hardware.split_once('.')?;
        Some(path.to_uppercase().starts_with("ROOT\\"))
    }

    /// Cáp ảo theo metadata của Windows nếu có, không thì theo tên.
    fn is_cable(&self) -> bool {
        self.is_software() != Some(false) && looks_like_virtual_cable(&self.name)
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeviceList {
    pub inputs: Vec<DeviceInfo>,
    pub outputs: Vec<DeviceInfo>,
    pub error: Option<Text>,
    /// Tăng mỗi lần liệt kê lại; 0 nghĩa là chưa có kết quả nào.
    pub generation: u64,
    /// Tăng mỗi lần Windows đổi thiết bị mặc định.
    pub default_changes: u64,
}

/// Giữ COM (MTA) cho luồng hiện tại. Phải khai báo trước mọi đối tượng COM để hủy sau cùng.
pub struct ComGuard;

impl ComGuard {
    pub fn new() -> Result<Self, Text> {
        wasapi::initialize_mta().ok().map(|()| Self).map_err(|e| {
            text!(
                "Không khởi tạo được COM: {e}",
                "Could not initialize COM: {e}"
            )
        })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        // SAFETY: cân với lần initialize_mta thành công trong `new` trên cùng luồng
        // (kiểu này không được gửi sang luồng khác); các đối tượng COM khai báo sau đã bị hủy.
        unsafe { wasapi::deinitialize() }
    }
}

pub fn is_cable_input(name: &str) -> bool {
    name.to_lowercase().contains("cable input")
}

pub fn looks_like_virtual_cable(name: &str) -> bool {
    let name = name.to_lowercase();
    ["cable", "vb-audio", "voicemeeter", "virtual"]
        .iter()
        .any(|k| name.contains(k))
}

/// Đề xuất đầu ra: chỉ CABLE Input, không bao giờ tự chọn loa.
pub fn suggest_output(outputs: &[DeviceInfo]) -> Option<&DeviceInfo> {
    outputs.iter().find(|d| is_cable_input(&d.name))
}

/// Vì sao một thiết bị phát không dùng để nghe thử được.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorBlock {
    /// Chính là đầu ra của đường tiếng.
    MainOutput,
    /// Cáp ảo: không ai nghe thấy gì, và tiếng quay lại Discord/OBS lần nữa.
    Cable,
}

impl MonitorBlock {
    pub fn reason(self) -> Text {
        match self {
            Self::MainOutput => text!(
                "đang là đầu ra gửi Discord/OBS, nghe ở đây sẽ làm tiếng bị gửi hai lần",
                "already carries your voice to Discord/OBS, so it would be sent twice"
            ),
            Self::Cable => text!(
                "là cáp ảo: bạn không nghe được gì và tiếng sẽ chạy vòng vào Discord/OBS",
                "is a virtual cable: you would hear nothing and the audio would loop into Discord/OBS"
            ),
        }
    }
}

/// `None` khi `device` dùng để nghe thử được. `output_id` là đầu ra của đường tiếng.
pub fn monitor_block(
    device: &DeviceInfo,
    output_id: Option<&str>,
    outputs: &[DeviceInfo],
) -> Option<MonitorBlock> {
    if output_id == Some(device.id.as_str()) {
        return Some(MonitorBlock::MainOutput);
    }
    // Đầu khác của đúng cáp ảo đang dùng, dù tên đã bị đổi: `CABLE Input` và `CABLE In 16ch`.
    let same_cable = device.is_software() == Some(true)
        && outputs
            .iter()
            .any(|d| Some(d.id.as_str()) == output_id && d.hardware == device.hardware);
    (same_cable || device.is_cable()).then_some(MonitorBlock::Cable)
}

/// Đề xuất nơi nghe thử: chỉ thiết bị mặc định của Windows, khi nó là phần cứng thật. Không đoán
/// thiết bị khác, vì tiếng có thể phát ra ở chỗ người dùng không ngờ tới.
pub fn suggest_monitor<'a>(
    outputs: &'a [DeviceInfo],
    output_id: Option<&str>,
) -> Option<&'a DeviceInfo> {
    outputs
        .iter()
        .find(|d| d.is_default)
        .filter(|d| d.is_software() != Some(true))
        .filter(|d| monitor_block(d, output_id, outputs).is_none())
}

/// Đề xuất đầu vào: micro mặc định, tránh chính đầu ra của virtual cable.
pub fn suggest_input(inputs: &[DeviceInfo]) -> Option<&DeviceInfo> {
    let real = || inputs.iter().filter(|d| !looks_like_virtual_cable(&d.name));
    real().find(|d| d.is_default).or_else(|| real().next())
}

/// Phần trong ngoặc vuông là nguyên văn từ Windows, không dịch.
pub fn describe_error(context: &Text, err: &WasapiError) -> Text {
    let hint = match err {
        WasapiError::Windows(e) => match e.code().0 as u32 {
            0x8889_0004 => text!(
                "thiết bị đã bị rút, bị tắt hoặc vừa đổi định dạng",
                "the device was unplugged, disabled, or just changed format"
            ),
            0x8889_000A => text!(
                "thiết bị đang bị ứng dụng khác chiếm độc quyền",
                "another app has exclusive control of the device"
            ),
            0x8889_0008 => text!(
                "thiết bị không nhận định dạng 48 kHz float32",
                "the device does not accept 48 kHz float32"
            ),
            0x8889_0010 => text!(
                "dịch vụ Windows Audio không chạy",
                "the Windows Audio service is not running"
            ),
            0x8007_0490 => text!(
                "không tìm thấy thiết bị (đã rút hoặc đã gỡ?)",
                "device not found (unplugged or removed?)"
            ),
            0x8007_0005 => text!(
                "Windows từ chối quyền truy cập; kiểm tra Settings > Privacy & security > Microphone",
                "Windows denied access; check Settings > Privacy & security > Microphone"
            ),
            _ => text!("lỗi Windows", "Windows error"),
        },
        _ => text!("lỗi âm thanh", "audio error"),
    };
    Text::of(|| format!("{context}: {hint} [{err}]"))
}

fn describe_format(device: &Device) -> Text {
    let format = device.get_iaudioclient().and_then(|c| c.get_mixformat());
    match format {
        Ok(f) => {
            let kind = f
                .get_subformat()
                .map_or_else(|_| "?".to_owned(), |s| s.to_string().to_lowercase());
            text!(
                "{} Hz, {} kênh, {}{}",
                "{} Hz, {} channels, {}{}",
                f.get_samplespersec(),
                f.get_nchannels(),
                kind,
                f.get_bitspersample()
            )
        }
        Err(e) => describe_error(
            &text!("không đọc được định dạng", "could not read the format"),
            &e,
        ),
    }
}

/// Rỗng nếu Windows không có thông tin này.
fn hardware_path(device: &Device) -> String {
    /// Thuộc tính mà Windows dùng để nối đầu âm thanh với thiết bị phần cứng của nó.
    static DEVICE_PATH: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
        pid: 2,
    };
    let read = || -> windows::core::Result<String> {
        // SAFETY: luồng đang giữ COM; giá trị và chuỗi do Windows cấp được giải phóng đúng một lần.
        unsafe {
            let store = device.as_immdevice().OpenPropertyStore(STGM_READ)?;
            let mut value = store.GetValue(&raw const DEVICE_PATH)?;
            let text = PropVariantToStringAlloc(&raw const value);
            let _ = PropVariantClear(&raw mut value);
            let text = text?;
            let path = text.to_string();
            CoTaskMemFree(Some(text.0.cast()));
            Ok(path.unwrap_or_default())
        }
    };
    read().unwrap_or_default()
}

fn enumerate(direction: Direction) -> Result<Vec<DeviceInfo>, WasapiError> {
    let enumerator = DeviceEnumerator::new()?;
    let default_id = enumerator
        .get_default_device(direction)
        .and_then(|d| d.get_id())
        .ok();
    let mut list = Vec::new();
    for device in &enumerator.get_device_collection(direction)? {
        // Thiết bị có thể biến mất giữa chừng: bỏ qua thay vì hỏng cả danh sách.
        let Ok(device) = device else { continue };
        let (Ok(id), Ok(name)) = (device.get_id(), device.get_friendlyname()) else {
            continue;
        };
        list.push(DeviceInfo {
            is_default: default_id.as_deref() == Some(id.as_str()),
            format: describe_format(&device),
            hardware: hardware_path(&device),
            id,
            name,
        });
    }
    Ok(list)
}

/// Liệt kê ngay trên luồng hiện tại (luồng phải có `ComGuard`).
pub fn list_devices() -> DeviceList {
    let mut list = DeviceList::default();
    for (direction, out) in [
        (Direction::Capture, &mut list.inputs),
        (Direction::Render, &mut list.outputs),
    ] {
        match enumerate(direction) {
            Ok(devices) => *out = devices,
            Err(e) => {
                list.error = Some(describe_error(
                    &text!("Không liệt kê được thiết bị", "Could not list devices"),
                    &e,
                ))
            }
        }
    }
    list
}

enum Event {
    Refresh,
    DefaultChanged,
    Quit,
}

/// Luồng nền liệt kê thiết bị khi được yêu cầu hoặc khi Windows báo có thay đổi.
/// Chỉ cập nhật danh sách; không bao giờ tự đổi thiết bị đang dùng.
pub struct DeviceService {
    tx: Sender<Event>,
    list: Arc<Mutex<DeviceList>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl DeviceService {
    pub fn start(on_update: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let list = Arc::new(Mutex::new(DeviceList::default()));
        let shared = list.clone();
        let events = tx.clone();
        let thread = std::thread::Builder::new()
            .name("ninevox-devices".into())
            .spawn(move || {
                let _com = match ComGuard::new() {
                    Ok(guard) => guard,
                    Err(e) => {
                        let mut list = shared.lock().unwrap();
                        list.error = Some(e);
                        list.generation += 1;
                        return;
                    }
                };
                let enumerator = DeviceEnumerator::new();
                let _registration = enumerator
                    .and_then(|e| e.register_notification_callback(callbacks(events)))
                    .map_err(|e| {
                        let what = Text::raw("Không theo dõi được thay đổi thiết bị");
                        log(describe_error(&what, &e).for_log());
                    });

                let mut default_changed = false;
                loop {
                    let mut fresh = list_devices();
                    if let Some(e) = &fresh.error {
                        log(e.for_log());
                    }
                    {
                        let mut list = shared.lock().unwrap();
                        fresh.generation = list.generation + 1;
                        fresh.default_changes = list.default_changes + u64::from(default_changed);
                        *list = fresh;
                    }
                    on_update();
                    default_changed = false;
                    let Ok(mut event) = rx.recv() else { return };
                    // Windows bắn nhiều sự kiện liên tiếp cho một lần cắm/rút: gom lại.
                    loop {
                        match event {
                            Event::Quit => return,
                            Event::DefaultChanged => default_changed = true,
                            Event::Refresh => {}
                        }
                        match rx.recv_timeout(Duration::from_millis(250)) {
                            Ok(next) => event = next,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            })
            .expect("could not create the device thread");
        Self {
            tx,
            list,
            thread: Some(thread),
        }
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Event::Refresh);
    }

    pub fn snapshot(&self) -> DeviceList {
        self.list.lock().unwrap().clone()
    }
}

impl Drop for DeviceService {
    fn drop(&mut self) {
        let _ = self.tx.send(Event::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn callbacks(tx: Sender<Event>) -> DeviceEventCallbacks {
    let mut cb = DeviceEventCallbacks::new();
    let (state, added, removed) = (tx.clone(), tx.clone(), tx.clone());
    cb.set_device_state_callback(move |_: String, _: DeviceState| {
        let _ = state.send(Event::Refresh);
    });
    cb.set_device_added_callback(move |_| {
        let _ = added.send(Event::Refresh);
    });
    cb.set_device_removed_callback(move |_| {
        let _ = removed.send(Event::Refresh);
    });
    cb.set_default_device_callback(move |_, role: Role, _| {
        if role == Role::Console {
            let _ = tx.send(Event::DefaultChanged);
        }
    });
    cb
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, is_default: bool) -> DeviceInfo {
        DeviceInfo {
            id: name.into(),
            name: name.into(),
            is_default,
            ..Default::default()
        }
    }

    fn on(hardware: &str, name: &str, is_default: bool) -> DeviceInfo {
        DeviceInfo {
            hardware: hardware.into(),
            ..device(name, is_default)
        }
    }

    const CABLE: &str = r"{1}.ROOT\MEDIA\0000";
    const USB: &str = r"{1}.USB\VID_0001&PID_0002\7&1";

    #[test]
    fn monitor_never_uses_the_cable_or_the_main_output() {
        use MonitorBlock::*;
        let input = on(CABLE, "CABLE Input (VB-Audio Virtual Cable)", false);
        let wide = on(CABLE, "CABLE In 16 Ch (VB-Audio Virtual Cable)", false);
        // Người dùng đổi tên đầu còn lại của cáp: tên không còn dấu hiệu gì.
        let renamed = on(CABLE, "Loa (Của tôi)", false);
        let headphones = on(USB, "Headphones (USB DAC)", true);
        // Tên có chữ "Virtual" nhưng là phần cứng thật.
        let surround = on(USB, "Virtual 7.1 Headset", false);
        let steam = on(r"{1}.ROOT\STEAM\0000", "Speakers (Steam)", false);
        let all = [input, wide, renamed, headphones, surround, steam];
        let block = |output: usize| {
            all.each_ref()
                .map(|d| monitor_block(d, Some(&all[output].id), &all))
        };
        let cable = Some(Cable);
        assert_eq!(block(1), [cable, Some(MainOutput), cable, None, None, None]);
        assert_eq!(block(0), [Some(MainOutput), cable, cable, None, None, None]);
        assert_eq!(block(3)[3], Some(MainOutput), "đầu ra chính là tai nghe");
        // Không đọc được metadata thì vẫn nhận ra theo tên.
        let plain = device("CABLE Input (VB-Audio Virtual Cable)", false);
        assert_eq!(monitor_block(&plain, None, &[]), cable);
    }

    #[test]
    fn monitor_suggestion_is_the_default_device_only_when_it_is_real() {
        let cable = |default| on(CABLE, "CABLE Input (VB-Audio Virtual Cable)", default);
        let headphones = |default| on(USB, "Headphones (USB DAC)", default);
        let name = |list: &[DeviceInfo], output: Option<&str>| {
            suggest_monitor(list, output).map(|d| d.name.clone())
        };
        let good = [cable(false), headphones(true)];
        assert_eq!(name(&good, None).unwrap(), "Headphones (USB DAC)");
        assert_eq!(name(&good, Some("Headphones (USB DAC)")), None);
        assert_eq!(name(&[cable(true), headphones(false)], None), None);
        let steam = on(r"{1}.ROOT\STEAM\0000", "Speakers (Steam)", true);
        assert_eq!(name(&[steam, headphones(false)], None), None);
        assert_eq!(name(&[], None), None);
    }

    #[test]
    fn suggests_cable_input_but_never_speakers() {
        let speakers = device("Speakers (Realtek)", true);
        let cable = device("CABLE Input (VB-Audio Virtual Cable)", false);
        assert_eq!(suggest_output(std::slice::from_ref(&speakers)), None);
        assert_eq!(suggest_output(&[speakers, cable.clone()]), Some(&cable));
    }

    #[test]
    fn suggests_real_microphone_over_cable_output() {
        let cable = device("CABLE Output (VB-Audio Virtual Cable)", true);
        let mic = device("Microphone (USB Condenser Microphone)", false);
        assert_eq!(suggest_input(&[cable.clone(), mic.clone()]), Some(&mic));
        assert_eq!(suggest_input(&[cable]), None);
    }

    #[test]
    fn recognises_virtual_cables() {
        assert!(looks_like_virtual_cable(
            "CABLE Input (VB-Audio Virtual Cable)"
        ));
        assert!(looks_like_virtual_cable("Voicemeeter Input"));
        assert!(!looks_like_virtual_cable("Speakers (Realtek(R) Audio)"));
        assert!(!is_cable_input("CABLE Output (VB-Audio Virtual Cable)"));
    }
}
