//! Kiểm tra thiết lập và cảnh báo, chỉ dựa trên trạng thái thật. Hàm thuần, không vẽ gì.

use crate::audio::devices::{DeviceInfo, DeviceList, looks_like_virtual_cable};
use crate::audio::stats::SAMPLE_RATE;
use crate::config::DeviceRef;
use crate::i18n::{t, tf};

pub const CABLE_URL: &str = "https://vb-audio.com/Cable/";

/// Đầu phát của VB-CABLE: `CABLE Input` hoặc `CABLE In 16 Ch`.
fn is_cable_render(name: &str) -> bool {
    name.to_lowercase().contains("cable in")
}

fn is_cable_capture(name: &str) -> bool {
    name.to_lowercase().contains("cable output")
}

fn find<'a>(devices: &'a [DeviceInfo], chosen: Option<&DeviceRef>) -> Option<&'a DeviceInfo> {
    let id = &chosen?.id;
    devices.iter().find(|d| d.id == *id)
}

/// Tần số lấy từ mô tả format, ví dụ `48000 Hz, 2 kênh, float32`. Phần này giống nhau ở mọi ngôn ngữ.
fn sample_rate(device: &DeviceInfo) -> Option<u32> {
    device.format.as_str().split_once(" Hz")?.0.parse().ok()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stopped,
    Starting,
    Running,
    Failed,
}

/// Mọi điều đã biết chắc về hiện trạng.
pub struct Facts<'a> {
    pub list: &'a DeviceList,
    pub input: Option<&'a DeviceRef>,
    pub output: Option<&'a DeviceRef>,
    pub stream: Stream,
    /// Micro vừa có tiếng trong vài giây qua.
    pub signal: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckState {
    Pass,
    Fail,
    /// Chưa tới lượt, hoặc cần người dùng làm gì đó trước.
    Waiting,
    /// NineVox không có cách nào biết; người dùng phải tự xem.
    Manual,
}

#[derive(Debug, PartialEq)]
pub struct Check {
    pub title: &'static str,
    pub state: CheckState,
    pub detail: String,
}

/// Các bước kiểm tra thiết lập, theo thứ tự nên làm.
pub fn checks(facts: &Facts) -> Vec<Check> {
    use CheckState::{Fail, Manual, Pass, Waiting};
    let loaded = facts.list.generation > 0;
    let check = |title, state, detail: String| Check {
        title,
        state,
        detail,
    };
    let input = find(&facts.list.inputs, facts.input);
    let output = find(&facts.list.outputs, facts.output);
    let reading = || t!("Đang đọc danh sách thiết bị", "Reading the device list").to_owned();
    let gone = |d: &DeviceRef| tf!("{} không kết nối", "{} is not connected", d.name);

    let mic = match (facts.input, input) {
        _ if !loaded => (Waiting, reading()),
        (None, _) => (Fail, t!("Chưa chọn micro", "No microphone selected").into()),
        (Some(d), None) => (Fail, gone(d)),
        (_, Some(d)) if looks_like_virtual_cable(&d.name) => {
            let text = tf!(
                "{} là cáp ảo, không phải micro thật",
                "{} is a virtual cable, not a real microphone",
                d.name
            );
            (Fail, text)
        }
        (_, Some(d)) => (Pass, d.name.clone()),
    };
    let cable = facts.list.outputs.iter().find(|d| is_cable_render(&d.name));
    let vb = match cable {
        _ if !loaded => (Waiting, reading()),
        Some(d) => (Pass, tf!("Thấy {}", "Found {}", d.name)),
        None => (
            Fail,
            t!(
                "Không thấy CABLE Input. Cài VB-CABLE rồi khởi động lại máy",
                "CABLE Input not found. Install VB-CABLE, then restart the PC"
            )
            .into(),
        ),
    };
    let out = match (facts.output, output) {
        _ if !loaded => (Waiting, String::new()),
        (None, _) => (Fail, t!("Chưa chọn đầu ra", "No output selected").into()),
        (Some(d), None) => (Fail, gone(d)),
        (_, Some(d)) if looks_like_virtual_cable(&d.name) => (Pass, d.name.clone()),
        (_, Some(d)) => (
            Fail,
            tf!("{} không phải cáp ảo", "{} is not a virtual cable", d.name),
        ),
    };
    let rates: Vec<(&str, Option<u32>)> = [input, output]
        .into_iter()
        .flatten()
        .map(|d| (d.name.as_str(), sample_rate(d)))
        .collect();
    let format = if rates.len() < 2 {
        (
            Waiting,
            t!(
                "Chọn đủ micro và đầu ra trước",
                "Select a microphone and an output first"
            )
            .into(),
        )
    } else if let Some((name, rate)) = rates.iter().find(|(_, r)| *r != Some(SAMPLE_RATE)) {
        let rate = rate.map_or_else(
            || tf!("không rõ tần số", "has an unknown sample rate"),
            |r| tf!("đang ở {r} Hz", "runs at {r} Hz"),
        );
        (
            Fail,
            tf!(
                "{name} {rate}. Vẫn chạy được, Windows sẽ đổi tần số",
                "{name} {rate}. It still works; Windows converts the sample rate"
            ),
        )
    } else {
        (
            Pass,
            t!("Cả hai thiết bị ở 48 kHz", "Both devices run at 48 kHz").into(),
        )
    };
    let start = match facts.stream {
        Stream::Running => (Pass, t!("Đường tiếng đang chạy", "Audio is running")),
        Stream::Starting => (Waiting, t!("Đang mở thiết bị", "Opening the devices")),
        Stream::Stopped => (Waiting, t!("Bấm Start để kiểm tra", "Press Start to check")),
        Stream::Failed => (
            Fail,
            t!(
                "Không chạy được. Xem lỗi ở Tổng quan",
                "Could not start. See the error on the Overview page"
            ),
        ),
    };
    let signal = match facts.stream {
        Stream::Running if facts.signal => (
            Pass,
            t!("Micro đang có tiếng", "The microphone is picking up sound"),
        ),
        Stream::Running => (Waiting, t!("Hãy nói thử vài từ", "Say a few words")),
        _ => (Waiting, t!("Cần Start trước", "Press Start first")),
    };
    let discord = if facts.list.inputs.iter().any(|d| is_cable_capture(&d.name)) {
        t!(
            "Windows có CABLE Output. Hãy tự kiểm tra Discord/OBS đã chọn nó làm microphone",
            "Windows has CABLE Output. Check that it is the microphone selected in Discord/OBS"
        )
    } else {
        t!(
            "NineVox không xem được lựa chọn trong Discord/OBS. Hãy tự kiểm tra",
            "NineVox cannot see what Discord/OBS has selected. Please check it yourself"
        )
    };
    [
        (t!("Micro thật", "Real microphone"), mic),
        ("VB-CABLE", vb),
        (t!("Đầu ra là cáp ảo", "Output is a virtual cable"), out),
        (t!("Định dạng 48 kHz", "48 kHz format"), format),
        (t!("Start được", "Audio starts"), (start.0, start.1.into())),
        (
            t!("Micro có tín hiệu", "Microphone has a signal"),
            (signal.0, signal.1.into()),
        ),
        (
            t!(
                "Discord/OBS chọn CABLE Output",
                "Discord/OBS uses CABLE Output"
            ),
            (Manual, discord.into()),
        ),
    ]
    .into_iter()
    .map(|(title, (state, detail))| check(title, state, detail))
    .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Warning,
    Error,
}

/// Việc mà nút trong cảnh báo sẽ làm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    OpenDevices,
    OpenOverview,
    OpenSettings,
    OpenVoice,
    CablePage,
    Restart,
}

#[derive(Debug, PartialEq)]
pub struct Alert {
    pub level: Level,
    pub text: String,
    pub fix: Fix,
}

impl Alert {
    pub fn new(level: Level, fix: Fix, text: impl Into<String>) -> Self {
        Self {
            level,
            fix,
            text: text.into(),
        }
    }
}

/// Cảnh báo về thiết bị, mỗi cái kèm nơi để sửa.
pub fn device_alerts(facts: &Facts) -> Vec<Alert> {
    use Level::{Error, Warning};
    let mut alerts = Vec::new();
    if facts.list.generation == 0 {
        return alerts;
    }
    let mut add = |level, fix, text: String| alerts.push(Alert::new(level, fix, text));
    let input = find(&facts.list.inputs, facts.input);
    let output = find(&facts.list.outputs, facts.output);
    match (facts.input, input) {
        (None, _) => add(
            Warning,
            Fix::OpenDevices,
            t!("Chưa chọn micro.", "No microphone selected.").into(),
        ),
        (Some(d), None) => add(
            Error,
            Fix::OpenDevices,
            tf!(
                "Micro \"{}\" không kết nối.",
                "The microphone \"{}\" is not connected.",
                d.name
            ),
        ),
        _ => {}
    }
    if !facts.list.outputs.iter().any(|d| is_cable_render(&d.name)) {
        add(
            Error,
            Fix::CablePage,
            t!(
                "Không thấy VB-CABLE. Cài đặt, khởi động lại máy, rồi bấm Làm mới ở trang Thiết bị.",
                "VB-CABLE not found. Install it, restart the PC, then press Refresh on the Devices page."
            )
            .into(),
        );
    }
    match (facts.output, output) {
        (None, _) => add(Warning, Fix::OpenDevices, t!("Chưa chọn đầu ra.", "No output selected.").into()),
        (Some(d), None) => add(
            Error,
            Fix::OpenDevices,
            tf!(
                "Đầu ra \"{}\" không kết nối.",
                "The output \"{}\" is not connected.",
                d.name
            ),
        ),
        (_, Some(d)) if !looks_like_virtual_cable(&d.name) => add(
            Warning,
            Fix::OpenDevices,
            t!(
                "Đầu ra không phải cáp ảo: Discord/OBS sẽ không nhận được tiếng, và nếu là loa thì \
                 micro có thể hú. Hãy chọn CABLE Input.",
                "The output is not a virtual cable: Discord/OBS will not receive audio, and speakers \
                 may cause feedback. Select CABLE Input."
            )
            .into(),
        ),
        _ => {}
    }
    if let (Some(input), Some(output)) = (input, output)
        && looks_like_virtual_cable(&input.name)
        && looks_like_virtual_cable(&output.name)
    {
        add(
            Warning,
            Fix::OpenDevices,
            t!(
                "Đầu vào cũng là cáp ảo nên tiếng có thể chạy vòng. Hãy chọn micro thật.",
                "The input is also a virtual cable, so audio may loop. Select a real microphone."
            )
            .into(),
        );
    }
    for device in [input, output].into_iter().flatten() {
        if let Some(rate) = sample_rate(device).filter(|r| *r != SAMPLE_RATE) {
            add(
                Warning,
                Fix::OpenDevices,
                tf!(
                    "\"{}\" chạy {rate} Hz, không phải 48000 Hz. Windows sẽ đổi tần số giúp.",
                    "\"{}\" runs at {rate} Hz, not 48000 Hz. Windows will convert it.",
                    device.name
                ),
            );
        }
    }
    alerts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Text;

    fn device(name: &str, rate: u32) -> DeviceInfo {
        DeviceInfo {
            id: name.into(),
            name: name.into(),
            format: Text::raw(format!("{rate} Hz, 2 kênh, float32")),
            ..Default::default()
        }
    }

    fn chosen(name: &str) -> DeviceRef {
        DeviceRef {
            id: name.into(),
            name: name.into(),
        }
    }

    const MIC: &str = "Microphone (6- USB Condenser Microphone)";
    const CABLE: &str = "CABLE In 16 Ch (VB-Audio Virtual Cable)";

    fn list(inputs: &[(&str, u32)], outputs: &[(&str, u32)]) -> DeviceList {
        let make = |l: &[(&str, u32)]| l.iter().map(|(n, r)| device(n, *r)).collect();
        DeviceList {
            inputs: make(inputs),
            outputs: make(outputs),
            generation: 1,
            ..Default::default()
        }
    }

    #[test]
    fn good_setup_passes_but_discord_is_never_assumed() {
        let list = list(
            &[
                (MIC, 48_000),
                ("CABLE Output (VB-Audio Virtual Cable)", 48_000),
            ],
            &[(CABLE, 48_000)],
        );
        let (mic, cable) = (chosen(MIC), chosen(CABLE));
        let mut facts = Facts {
            list: &list,
            input: Some(&mic),
            output: Some(&cable),
            stream: Stream::Running,
            signal: true,
        };
        assert!(device_alerts(&facts).is_empty());
        let states: Vec<_> = checks(&facts).iter().map(|c| c.state).collect();
        assert_eq!(states[..6], [CheckState::Pass; 6]);
        assert_eq!(states[6], CheckState::Manual);

        // Chưa Start thì hai bước cuối chỉ là chờ, không phải đạt.
        facts.stream = Stream::Stopped;
        let states: Vec<_> = checks(&facts).iter().map(|c| c.state).collect();
        assert_eq!(states[4..6], [CheckState::Waiting; 2]);
        facts.stream = Stream::Failed;
        assert_eq!(checks(&facts)[4].state, CheckState::Fail);
    }

    #[test]
    fn each_problem_is_named() {
        let list = list(
            &[("CABLE Output (VB-Audio Virtual Cable)", 44_100)],
            &[("Speakers (Realtek)", 48_000)],
        );
        let (mic, speakers) = (chosen(MIC), chosen("Speakers (Realtek)"));
        let facts = Facts {
            list: &list,
            input: Some(&mic),
            output: Some(&speakers),
            stream: Stream::Stopped,
            signal: false,
        };
        let alerts = device_alerts(&facts);
        let has = |part: &str| alerts.iter().any(|a| a.text.contains(part));
        assert!(has("không kết nối") && has("Không thấy VB-CABLE") && has("không phải cáp ảo"));
        let states: Vec<_> = checks(&facts).iter().map(|c| c.state).collect();
        assert_eq!(states[..3], [CheckState::Fail; 3]);

        let loop_in = chosen("CABLE Output (VB-Audio Virtual Cable)");
        let facts = Facts {
            input: Some(&loop_in),
            ..facts
        };
        assert!(
            device_alerts(&facts)
                .iter()
                .any(|a| a.text.contains("44100 Hz"))
        );
        assert_eq!(checks(&facts)[0].state, CheckState::Fail);
    }

    #[test]
    fn nothing_is_claimed_before_devices_are_listed() {
        let list = DeviceList::default();
        let facts = Facts {
            list: &list,
            input: None,
            output: None,
            stream: Stream::Stopped,
            signal: false,
        };
        assert!(device_alerts(&facts).is_empty());
        assert!(
            checks(&facts)
                .iter()
                .all(|c| matches!(c.state, CheckState::Waiting | CheckState::Manual))
        );
    }
}
