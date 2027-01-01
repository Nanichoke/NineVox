//! Engine chạy trong sidecar: Beatrice VST3 mà người dùng đã chọn, hoặc bộ nối thẳng để thử đường truyền.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::vst3::Plugin;
use super::{AiSetup, EngineChoice, Problem, model};
use crate::dsp::ai::MAX_LATENCY;
use crate::dsp::settings::{AiVoice, range};
use crate::dsp::{FRAME, Frame};

/// Độ trễ xử lý mà mã nguồn công khai của Beatrice VST ghi: 37,5 ms. Dùng khi plugin không tự báo.
const PUBLISHED_LATENCY: u32 = 1800;

/// Engine nào đang chạy. `real` chỉ đúng khi đó là Beatrice thật.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub name: String,
    pub real: bool,
    /// Độ trễ riêng, mẫu.
    pub latency: u32,
    /// `false`: engine không tự báo, số ở trên lấy từ tài liệu công khai.
    pub latency_reported: bool,
}

/// Mọi hàm gọi từ luồng tiếng của sidecar.
pub trait Engine: Send {
    fn set_voice(&mut self, voice: &AiVoice);
    /// Xử lý tại chỗ. `false`: khung này hỏng, đừng gửi đi.
    fn process(&mut self, frame: &mut Frame) -> bool;
}

struct Passthrough;

impl Engine for Passthrough {
    fn set_voice(&mut self, _: &AiVoice) {}

    fn process(&mut self, _: &mut Frame) -> bool {
        true
    }
}

/// Số hiệu tham số trong mã nguồn công khai của Beatrice VST (`ParameterID`).
mod id {
    pub const MODEL: u16 = 1;
    pub const VOICE: u16 = 2;
    pub const FORMANT: u16 = 3;
    pub const PITCH: u16 = 4;
    pub const INTONATION: u16 = 9;
    pub const NEIGHBORS: u16 = 14;
    pub const LATENCY_REPORTING: u16 = 43;
}

/// Số bậc của từng tham số khi gửi qua VST3.
const VOICE_STEPS: f64 = 256.0;

struct Beatrice {
    plugin: Plugin,
    voice: Option<AiVoice>,
}

/// Trạng thái mà `setState` của Beatrice VST đọc: độ dài, rồi từng mục (số hiệu i16, kiểu i32, giá trị). Mục không có thì
/// plugin dùng mặc định của nó.
fn state(model: &str, voice: &AiVoice) -> Vec<u8> {
    let mut body = Vec::new();
    let mut entry = |id: u16, kind: i32, value: &[u8]| {
        body.extend(id.to_le_bytes());
        body.extend(kind.to_le_bytes());
        body.extend(value);
    };
    let mut path = (model.len() as i32).to_le_bytes().to_vec();
    path.extend(model.as_bytes());
    entry(id::MODEL, 2, &path);
    entry(id::VOICE, 0, &i32::from(voice.speaker).to_le_bytes());
    for (id, value) in [
        (id::FORMANT, stepped(voice.formant, 2.0)),
        (id::PITCH, stepped(voice.pitch, 8.0)),
        (id::INTONATION, stepped(voice.intonation, 10.0)),
        (id::NEIGHBORS, voice.neighbors.into()),
    ] {
        entry(id, 1, &value.to_le_bytes());
    }
    // Chỉ đổi việc plugin có báo độ trễ cho host không, không đổi tiếng.
    entry(id::LATENCY_REPORTING, 0, &1i32.to_le_bytes());
    let mut state = (body.len() as i32).to_le_bytes().to_vec();
    state.extend(body);
    state
}

/// Làm tròn về bậc mà plugin nhận, `per_unit` bậc cho mỗi đơn vị.
fn stepped(value: f32, per_unit: f64) -> f64 {
    (f64::from(value) * per_unit).round() / per_unit
}

/// Giá trị 0..1 của một tham số trong khoảng của nó.
fn normalized(value: f64, range: std::ops::RangeInclusive<f32>) -> f64 {
    let (low, high) = (f64::from(*range.start()), f64::from(*range.end()));
    ((value - low) / (high - low)).clamp(0.0, 1.0)
}

impl Engine for Beatrice {
    /// Chỉ gửi thứ đã đổi. Plugin tự nối tiếng giữa hai giá trị vì nó giữ nguyên trạng thái của bộ sinh tiếng.
    fn set_voice(&mut self, voice: &AiVoice) {
        let old = self.voice.replace(*voice);
        let changed = |f: fn(&AiVoice) -> f32| old.as_ref().is_none_or(|old| f(old) != f(voice));
        if changed(|v| v.speaker.into()) {
            let value = f64::from(voice.speaker) / VOICE_STEPS;
            self.plugin.change(id::VOICE.into(), value);
        }
        if changed(|v| v.formant) {
            let value = normalized(stepped(voice.formant, 2.0), range::AI_FORMANT);
            self.plugin.change(id::FORMANT.into(), value);
        }
        if changed(|v| v.pitch) {
            let value = normalized(stepped(voice.pitch, 8.0), range::AI_PITCH);
            self.plugin.change(id::PITCH.into(), value);
        }
        if changed(|v| v.intonation) {
            let value = normalized(stepped(voice.intonation, 10.0), range::AI_INTONATION);
            self.plugin.change(id::INTONATION.into(), value);
        }
        if changed(|v| v.neighbors.into()) {
            let most = f64::from(*range::AI_NEIGHBORS.end());
            let value = f64::from(voice.neighbors) / most;
            self.plugin.change(id::NEIGHBORS.into(), value);
        }
    }

    fn process(&mut self, frame: &mut Frame) -> bool {
        // Beatrice bỏ qua khung toàn số 0 mà không đẩy tiếng trong bụng nó đi tiếp, nên tiếng sẽ lệch chỗ. Một mẫu ở
        // -180 dB là đủ để nó chạy đều.
        if frame.iter().all(|v| *v == 0.0) {
            frame[0] = 1e-9;
        }
        self.plugin.process(frame)
    }
}

/// Nạp engine theo lựa chọn của người dùng. `test_plugin`: nhận cả plugin không phải Beatrice, chỉ cho test và công cụ đo;
/// khi đó `Info::real` luôn là `false`.
pub fn load(
    setup: &AiSetup,
    voice: &AiVoice,
    test_plugin: bool,
) -> Result<(Box<dyn Engine>, Info), Problem> {
    if setup.engine == EngineChoice::Passthrough {
        let info = Info {
            name: "passthrough".into(),
            real: false,
            latency: 0,
            latency_reported: true,
        };
        return Ok((Box::new(Passthrough), info));
    }
    let file = model::find_plugin(&setup.engine_dir)?;
    let model = model::read_model(&setup.model_dir)?;
    let is_beatrice = |name: &str, vendor: &str| {
        name.starts_with("Beatrice") && vendor.eq_ignore_ascii_case("Project Beatrice")
    };
    let mut plugin = Plugin::load(&file.path, |name, vendor| {
        is_beatrice(name, vendor) || test_plugin
    })?;
    plugin.start(&state(&model.path.to_string_lossy(), voice))?;
    let reported = plugin.latency();
    let latency = if reported == 0 {
        PUBLISHED_LATENCY
    } else {
        reported
    };
    if latency as usize > MAX_LATENCY {
        return Err(Problem::LatencyTooHigh);
    }
    let info = Info {
        name: plugin.name.chars().take(64).collect(),
        real: is_beatrice(&plugin.name, &plugin.vendor),
        latency,
        latency_reported: reported != 0,
    };
    let engine = Beatrice {
        plugin,
        voice: Some(*voice),
    };
    Ok((Box::new(engine), info))
}

/// Chạy thử trên giọng tổng hợp trước khi báo sẵn sàng: plugin không nạp được model vẫn nhận việc nhưng chỉ trả im lặng.
/// Cũng làm nóng cache, và trả về thời gian giữa của một khung.
pub fn rehearse(engine: &mut dyn Engine) -> Result<Duration, Problem> {
    const FRAMES: usize = 60;
    let (mut loudest, mut phase) = (0.0f32, 0.0f32);
    let mut times = Vec::with_capacity(FRAMES);
    for i in 0..FRAMES * 2 {
        // Nửa sau là gần như im lặng, để tiếng thử không còn trong engine lúc tiếng thật vào.
        let level = if i < FRAMES { 0.1 } else { 1e-6 };
        let mut frame: Frame = std::array::from_fn(|_| {
            phase = (phase + 130.0 / 48_000.0).fract();
            // Xung thanh môn thô: nhiều hài như giọng nói.
            level * (1.0 - 2.0 * phase) * (1.0 - phase)
        });
        let started = Instant::now();
        let good = engine.process(&mut frame);
        if i >= FRAMES / 2 {
            times.push(started.elapsed());
        }
        if good {
            loudest = frame.iter().fold(loudest, |m, v| m.max(v.abs()));
        }
    }
    times.sort();
    let typical = times[times.len() / 2];
    if loudest < 1e-3 {
        Err(Problem::NoSound)
    } else if typical > Duration::from_micros(FRAME as u64 * 1_000_000 / 48_000) {
        Err(Problem::TooSlow)
    } else {
        Ok(typical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_changes_nothing_and_is_never_called_real() {
        let setup = AiSetup {
            engine: EngineChoice::Passthrough,
            ..Default::default()
        };
        let (mut engine, info) = load(&setup, &AiVoice::default(), true).unwrap();
        assert!(!info.real);
        assert_eq!(info.latency, 0);
        let mut frame: Frame = std::array::from_fn(|n| (n as f32).sin());
        let before = frame;
        engine.set_voice(&AiVoice::default());
        assert!(engine.process(&mut frame));
        assert_eq!(frame, before);
        assert!(rehearse(&mut *engine).is_ok());
    }

    #[test]
    fn a_silent_or_slow_engine_is_refused() {
        struct Mute;
        impl Engine for Mute {
            fn set_voice(&mut self, _: &AiVoice) {}
            fn process(&mut self, frame: &mut Frame) -> bool {
                frame.fill(0.0);
                true
            }
        }
        assert_eq!(rehearse(&mut Mute), Err(Problem::NoSound));
        struct Slow;
        impl Engine for Slow {
            fn set_voice(&mut self, _: &AiVoice) {}
            fn process(&mut self, _: &mut Frame) -> bool {
                std::thread::sleep(Duration::from_millis(12));
                true
            }
        }
        assert_eq!(rehearse(&mut Slow), Err(Problem::TooSlow));
    }

    /// Trạng thái đúng từng byte như `ParameterState::Read` của plugin mong đợi.
    #[test]
    fn state_follows_the_public_format() {
        let voice = AiVoice {
            speaker: 3,
            pitch: 10.06,
            ..Default::default()
        };
        let state = state("é.toml", &voice);
        assert_eq!(
            i32::from_le_bytes(state[..4].try_into().unwrap()) as usize,
            state.len() - 4
        );
        let mut at = 4;
        let mut take = |n: usize| {
            at += n;
            state[at - n..at].to_vec()
        };
        let mut entries = Vec::new();
        for _ in 0..7 {
            let id = u16::from_le_bytes(take(2).try_into().unwrap());
            let kind = i32::from_le_bytes(take(4).try_into().unwrap());
            let value = match kind {
                0 => i32::from_le_bytes(take(4).try_into().unwrap()).to_string(),
                1 => f64::from_le_bytes(take(8).try_into().unwrap()).to_string(),
                _ => {
                    let n = i32::from_le_bytes(take(4).try_into().unwrap());
                    String::from_utf8(take(n as usize)).unwrap()
                }
            };
            entries.push((id, value));
        }
        assert_eq!(at, state.len());
        let expected = [
            (1, "é.toml"),
            (2, "3"),
            (3, "0"),
            (4, "10"),
            (9, "1"),
            (14, "0"),
            (43, "1"),
        ];
        assert_eq!(entries, expected.map(|(id, v)| (id, v.to_owned())));
    }

    /// Giá trị gửi lúc đang chạy, qua phép đổi mà plugin dùng, trở lại đúng bậc đã chọn.
    #[test]
    fn live_values_survive_the_plugin_rounding() {
        let plain = |v: f64, steps: f64, low: f64, high: f64| {
            (v * (steps + 1.0)).floor().min(steps) / steps * (high - low) + low
        };
        for i in 0..=384 {
            let pitch = -24.0 + f64::from(i) / 8.0;
            let sent = normalized(stepped(pitch as f32, 8.0), range::AI_PITCH);
            assert_eq!(plain(sent, 384.0, -24.0, 24.0), pitch);
        }
        for i in 0..=8 {
            let formant = -2.0 + f64::from(i) / 2.0;
            let sent = normalized(stepped(formant as f32, 2.0), range::AI_FORMANT);
            assert_eq!(plain(sent, 8.0, -2.0, 2.0), formant);
        }
        for i in 0..=40 {
            let value = -1.0 + f64::from(i) / 10.0;
            let sent = normalized(stepped(value as f32, 10.0), range::AI_INTONATION);
            assert!((plain(sent, 40.0, -1.0, 3.0) - value).abs() < 1e-9);
        }
        for speaker in 0..=255 {
            let sent = f64::from(speaker) / VOICE_STEPS;
            assert_eq!((sent * (VOICE_STEPS + 1.0)) as i32, speaker);
        }
    }
}
