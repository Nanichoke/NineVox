//! Cấu hình JSON có version, ghi nguyên tử, và vị trí các thư mục dữ liệu.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::ai::AiSetup;
use crate::ai::library::{Library, MAX_MODELS, ModelVoice, VoiceModel};
use crate::audio::latency::LatencyMode;
use crate::audio::stats::{MONITOR_DEFAULT_DB, clamp_monitor_db};
use crate::dsp::settings::DspSettings;
use crate::hotkey::Hotkeys;
use crate::i18n::{Lang, Text, t, text, tf};
use crate::logging::{LocalTime, log};
use crate::platform::system::system_lang;
use crate::profile::{
    Profile, ProfileList, ProfileSettings, clean_name, keyboard_starter, starters,
};

/// 5: các thanh EQ đơn giản dùng thang của bản 0.3.2. 6: đã được thêm profile Soundtest bàn phím.
pub const CONFIG_VERSION: u32 = 6;
pub const BUFFER_MS_RANGE: std::ops::RangeInclusive<u32> = 10..=100;
/// Tên profile giữ nguyên thông số đang dùng lúc nâng cấp lên 0.2.
pub const UPGRADE_PROFILE: &str = "Cấu hình trước 0.2";

pub fn clamp_buffer(ms: Option<u32>) -> Option<u32> {
    ms.map(|ms| ms.clamp(*BUFFER_MS_RANGE.start(), *BUFFER_MS_RANGE.end()))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceRef {
    pub id: String,
    /// Chỉ để hiển thị khi thiết bị không còn kết nối; việc chọn luôn dựa vào `id`.
    pub name: String,
}

/// Nghe thử trực tiếp. Cố ý không có trường "đang bật": mỗi lần mở app, nghe thử luôn tắt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorSettings {
    pub device: Option<DeviceRef>,
    pub volume_db: f32,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        Self {
            device: None,
            volume_db: MONITOR_DEFAULT_DB,
        }
    }
}

impl MonitorSettings {
    fn sanitize(&mut self) {
        self.volume_db = clamp_monitor_db(self.volume_db);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// Mặc định của kiểu này là nghĩa của file chưa có trường ngôn ngữ: người đang dùng bản cũ giữ
/// tiếng Việt. Cấu hình mới hoàn toàn dùng `System`; xem `Config::fresh`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageChoice {
    System,
    #[default]
    Vietnamese,
    English,
}

impl LanguageChoice {
    pub fn resolve(self) -> Lang {
        self.resolve_with(system_lang())
    }

    fn resolve_with(self, system: Lang) -> Lang {
        match self {
            Self::System => system,
            Self::Vietnamese => Lang::Vi,
            Self::English => Lang::En,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccentChoice {
    /// Tới bản 0.2.2 bảng này tên là `ahri`, còn `nine_vox` là một màu cam đã bỏ. Tới bản 0.6.0 còn có `windows`, chỉ đổi
    /// màu nhấn theo Windows. Mọi tên cũ đều đọc thành lựa chọn này.
    #[default]
    #[serde(alias = "ahri", alias = "windows")]
    NineVox,
    Green,
    Blue,
}

impl AccentChoice {
    pub const ALL: [Self; 3] = [Self::NineVox, Self::Green, Self::Blue];

    pub fn label(self) -> &'static str {
        match self {
            Self::NineVox => "NineVox",
            Self::Green => t!("Xanh lá", "Green"),
            Self::Blue => t!("Xanh dương", "Blue"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlassChoice {
    /// Theo thiết lập "Transparency effects" của Windows.
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnClose {
    #[default]
    Ask,
    Tray,
    Exit,
}

/// Cài đặt của app, không ảnh hưởng tới tiếng.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub language: LanguageChoice,
    pub theme: ThemeChoice,
    pub accent: AccentChoice,
    pub glass: GlassChoice,
    pub on_close: OnClose,
    pub status_sound: bool,
    pub hotkeys: Hotkeys,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub input: Option<DeviceRef>,
    pub output: Option<DeviceRef>,
    /// Là thiết bị của máy này nên không nằm trong profile.
    pub monitor: MonitorSettings,
    /// Engine và model của giọng AI trên máy này. Cũng không nằm trong profile hay file xuất ra.
    pub ai: AiSetup,
    /// Mọi model đã thêm. Mục có thư mục trùng `ai.model_dir` là model đang chọn. Cũng chỉ thuộc về máy này.
    pub library: Library,
    pub muted: bool,
    pub bypass: bool,
    pub latency_mode: LatencyMode,
    /// Buffer chỉnh tay giữa micro và đầu ra. `None`: tự tính theo chu kỳ thật của thiết bị.
    pub buffer_ms: Option<u32>,
    pub dsp: DspSettings,
    /// Tab EQ đang mở lớp nâng cao. Chỉ là cách hiển thị.
    pub advanced_eq: bool,
    pub profiles: Vec<Profile>,
    /// Profile áp dụng gần nhất. Thông số đang chạy có thể đã khác nó.
    pub active_profile: Option<u32>,
    pub app: AppSettings,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            input: None,
            output: None,
            monitor: MonitorSettings::default(),
            ai: AiSetup::default(),
            library: Library::default(),
            muted: false,
            bypass: false,
            latency_mode: LatencyMode::default(),
            buffer_ms: None,
            dsp: DspSettings::default(),
            advanced_eq: false,
            profiles: Vec::new(),
            active_profile: None,
            app: AppSettings::default(),
        }
    }
}

/// Nâng từng bậc version. Thiết bị, mute, bypass và chế độ độ trễ luôn giữ nguyên.
/// Trả về version trước khi nâng.
fn migrate(map: &mut Map<String, Value>) -> Option<u64> {
    let found = map.get("version").and_then(Value::as_u64);
    // 1 -> 2: `target_buffer_ms` thành `buffer_ms`. Bản 0.0 luôn ghi sẵn giá trị mặc định 30, nên
    // 30 được hiểu là chưa từng chỉnh và chuyển sang tự động.
    if map.get("version") == Some(&1.into()) {
        let old = map.remove("target_buffer_ms").filter(|v| *v != 30);
        map.insert("buffer_ms".into(), old.unwrap_or_default());
        map.insert("version".into(), 2.into());
    }
    // 2 -> 3: `output_gain_db` chuyển nguyên giá trị vào nhóm `dsp`; các mục DSP mới nhận mặc định.
    if map.get("version") == Some(&2.into()) {
        if let Some(gain) = map.remove("output_gain_db") {
            map.insert("dsp".into(), serde_json::json!({ "output_gain_db": gain }));
        }
        map.insert("version".into(), 3.into());
    }
    // 3 -> 4: chỉ thêm mục mới (profile, cài đặt app). Không đụng tới mục nào đang có.
    if map.get("version") == Some(&3.into()) {
        map.insert("version".into(), 4.into());
    }
    // 4 -> 5: cùng các mục, nhưng thanh EQ đơn giản đổi thang. `Config::parse` quy đổi số sau khi đã sửa mục hỏng
    // và đưa số về khoảng hợp lệ, dựa vào version trả về ở đây.
    if map.get("version") == Some(&4.into()) {
        map.insert("version".into(), 5.into());
    }
    // 5 -> 6: chỉ thêm profile Soundtest bàn phím, cũng do `Config::parse` làm. Không đụng tới mục nào đang có.
    if map.get("version") == Some(&5.into()) {
        map.insert("version".into(), 6.into());
    }
    found
}

/// Bỏ các mục sai kiểu của `T`, giữ các mục còn đọc được, và ghi `name` của mục đã bỏ vào `broken`.
/// `T` phải cho phép thiếu mọi mục.
fn drop_broken<T: DeserializeOwned>(
    map: &mut Map<String, Value>,
    name: impl Fn(&str) -> Text,
    broken: &mut Vec<Text>,
) {
    map.retain(|key, part| {
        let one = Value::Object([(key.clone(), part.clone())].into_iter().collect());
        let good = serde_json::from_value::<T>(one).is_ok();
        if !good {
            broken.push(name(key));
        }
        good
    });
}

/// Như `drop_broken`, cho nhóm con `parent[key]`.
fn repair_group<T: DeserializeOwned>(
    parent: &mut Map<String, Value>,
    key: &str,
    name: impl Fn(&str) -> Text,
    broken: &mut Vec<Text>,
) {
    match parent.get_mut(key) {
        None => {}
        Some(Value::Object(group)) => drop_broken::<T>(group, name, broken),
        Some(_) => {
            parent.remove(key);
            broken.push(Text::raw(key));
        }
    }
}

/// Bỏ profile không đọc được và sửa id/tên trùng do file bị sửa tay.
fn repair_profiles(map: &mut Map<String, Value>, broken: &mut Vec<Text>) {
    let Some(value) = map.remove("profiles") else {
        return;
    };
    let mut good: Vec<Profile> = Vec::new();
    // Id mới phải khác cả id của profile hỏng, để `active_profile` không trỏ nhầm sang cái khác.
    let ids = value.as_array().into_iter().flatten();
    let mut last_id = ids.filter_map(|p| p["id"].as_u64()).max().unwrap_or(0) as u32;
    for (i, item) in value.as_array().into_iter().flatten().enumerate() {
        let Ok(mut p) = serde_json::from_value::<Profile>(item.clone()) else {
            broken.push(Text::raw(format!("profile {}", i + 1)));
            continue;
        };
        p.settings.sanitize();
        if clean_name(&p.name).is_err() || good.check_name(&p.name, None).is_err() {
            p.name = good.free_name(&p.name);
        }
        if good.find(p.id).is_some() {
            last_id += 1;
            p.id = last_id;
        }
        good.push(p);
    }
    if !value.is_array() {
        broken.push(Text::raw("profiles"));
    }
    if let Ok(value) = serde_json::to_value(good) {
        map.insert("profiles".into(), value);
    }
}

/// Như `repair_profiles`, cho thư viện giọng. Hai mục cùng một thư mục chỉ là một model.
fn repair_library(map: &mut Map<String, Value>, broken: &mut Vec<Text>) {
    let Some(value) = map.remove("library") else {
        return;
    };
    let mut good = Library::default();
    for (i, item) in value.as_array().into_iter().flatten().enumerate() {
        match serde_json::from_value::<VoiceModel>(item.clone()) {
            Ok(mut model) if good.models.len() < MAX_MODELS => {
                model.sanitize();
                let known = good.find(model.id).is_some() || good.at_dir(&model.dir).is_some();
                if model.id > 0 && !model.dir.is_empty() && !known {
                    good.models.push(model);
                    continue;
                }
            }
            _ => {}
        }
        broken.push(text!("model {}", "model {}", i + 1));
    }
    if !value.is_array() {
        broken.push(Text::raw("library"));
    }
    if let Ok(value) = serde_json::to_value(good) {
        map.insert("library".into(), value);
    }
}

impl Config {
    /// Cấu hình cho máy chạy lần đầu: mặc định, ngôn ngữ theo Windows, kèm bốn profile khởi đầu.
    pub fn fresh() -> Self {
        Self::fresh_for(system_lang())
    }

    pub(crate) fn fresh_for(system: Lang) -> Self {
        let mut config = Self::default();
        config.app.language = LanguageChoice::System;
        config.add_starters(system);
        config
    }

    /// Tên profile chỉ theo ngôn ngữ ở đây. Từ đó nó là dữ liệu của người dùng, không dịch lại.
    fn add_starters(&mut self, lang: Lang) {
        for (name, settings) in starters(&self.dsp) {
            let name = self.profiles.free_name(name.get(lang));
            let _ = self.profiles.create(&name, settings);
        }
    }

    /// Thêm Soundtest bàn phím vào cuối danh sách của người dùng cũ. Bỏ qua khi đã có profile trùng tên ở một trong hai
    /// ngôn ngữ, hoặc profile khác tên nhưng cùng công dụng.
    fn add_keyboard_starter(&mut self, lang: Lang) {
        let (name, settings) = keyboard_starter(&self.dsp);
        let profiles = &mut self.profiles;
        let taken = |lang| profiles.check_name(name.get(lang), None).is_err();
        let known = taken(Lang::Vi) || taken(Lang::En);
        if !known && !profiles.iter().any(|p| p.settings.is_faithful()) {
            let _ = profiles.create(name.get(lang), settings);
        }
    }

    /// Phần cấu hình mà một profile lưu lại.
    pub fn profile_settings(&self) -> ProfileSettings {
        let in_use = self.dsp.voice.ai.chosen;
        ProfileSettings {
            latency_mode: self.latency_mode,
            buffer_ms: self.buffer_ms,
            ai_model: self.active_model().filter(|_| in_use).map(|m| m.id),
            dsp: self.dsp,
        }
    }

    /// Model đang chọn, nếu nó có trong thư viện.
    pub fn active_model(&self) -> Option<&VoiceModel> {
        self.library.at_dir(&self.ai.model_dir)
    }

    /// Ghi các thanh giọng AI đang dùng vào model đang chọn, để mỗi model luôn giữ đúng lần chỉnh gần nhất của nó.
    pub fn remember_voice(&mut self) {
        let voice = ModelVoice::of(&self.dsp.voice.ai);
        let id = self.active_model().map(|m| m.id);
        if let Some(model) = id.and_then(|id| self.library.find_mut(id)) {
            model.voice = voice;
        }
    }

    /// Bản 0.5.0 chỉ có một thư mục model: đưa nó thành mục đầu tiên của thư viện, kèm giọng và các thanh đang dùng. Các
    /// profile đã lưu với giọng AI khi đó đều dùng chính model này.
    fn adopt_model(&mut self) {
        if self.ai.model_dir.trim().is_empty() || self.active_model().is_some() {
            return;
        }
        let first = self.library.models.is_empty();
        let mentioned = self.profiles.iter().filter_map(|p| p.settings.ai_model);
        let Ok(model) = self.library.add(&self.ai.model_dir, mentioned) else {
            return;
        };
        model.voice = ModelVoice::of(&self.dsp.voice.ai);
        let id = model.id;
        for p in self.profiles.iter_mut().filter(|_| first) {
            if p.settings.dsp.voice.ai.chosen {
                p.settings.ai_model.get_or_insert(id);
            }
        }
    }

    /// Trả về cấu hình và tên những mục hỏng đã thay bằng mặc định.
    pub fn parse(json: &str) -> Result<(Self, Vec<Text>), Text> {
        let mut value: Value = serde_json::from_str(json)
            .map_err(|e| text!("JSON không hợp lệ: {e}", "invalid JSON: {e}"))?;
        let map = value.as_object_mut().ok_or_else(|| {
            text!(
                "JSON không phải cấu hình",
                "the JSON is not a configuration"
            )
        })?;
        let old = migrate(map);
        if map.get("version") != Some(&CONFIG_VERSION.into()) {
            let found = map.get("version").unwrap_or(&Value::Null);
            return Err(text!(
                "version {found} không được hỗ trợ (cần {CONFIG_VERSION})",
                "version {found} is not supported ({CONFIG_VERSION} is needed)"
            ));
        }
        let mut broken = Vec::new();
        let plain = |key: &str| Text::raw(key);
        repair_group::<DspSettings>(map, "dsp", plain, &mut broken);
        if let Some(Value::Object(app)) = map.get_mut("app") {
            let name = |key: &str| text!("phím tắt {key}", "hotkey {key}");
            repair_group::<Hotkeys>(app, "hotkeys", name, &mut broken);
        }
        let name = |key: &str| text!("nghe thử {key}", "listening {key}");
        repair_group::<MonitorSettings>(map, "monitor", name, &mut broken);
        let name = |key: &str| text!("giọng AI {key}", "AI voice {key}");
        repair_group::<AiSetup>(map, "ai", name, &mut broken);
        let name = |key: &str| text!("cài đặt {key}", "setting {key}");
        repair_group::<AppSettings>(map, "app", name, &mut broken);
        repair_profiles(map, &mut broken);
        repair_library(map, &mut broken);
        drop_broken::<Self>(map, plain, &mut broken);
        let mut config: Self = serde_json::from_value(value).map_err(|e| {
            text!(
                "Cấu hình sai kiểu: {e}",
                "the configuration has a value of the wrong type: {e}"
            )
        })?;
        config.dsp.sanitize();
        config.monitor.sanitize();
        config.buffer_ms = clamp_buffer(config.buffer_ms);
        if old.is_some_and(|v| v < 5) {
            let profiles = config.profiles.iter_mut().map(|p| &mut p.settings.dsp.eq);
            for eq in profiles.chain([&mut config.dsp.eq]) {
                eq.upgrade_from_0_3_1();
            }
        }
        // Trước khi thêm profile mới: id của profile hỏng có thể được dùng lại.
        if config
            .active_profile
            .is_some_and(|id| config.profiles.find(id).is_none())
        {
            config.active_profile = None;
        }
        if old.is_some_and(|v| v < 4) {
            // Giữ thông số đang dùng thành một profile, để luôn quay lại được mốc so sánh.
            config.active_profile = config
                .profiles
                .create(UPGRADE_PROFILE, config.profile_settings())
                .ok();
            // File cũ chưa có trường ngôn ngữ nên luôn là tiếng Việt.
            config.add_starters(config.app.language.resolve());
        } else if old.is_some_and(|v| v < 6) {
            config.add_keyboard_starter(config.app.language.resolve());
        }
        config.adopt_model();
        Ok((config, broken))
    }

    /// Chỉ xem cài đặt app, không nâng cấp hay ghi gì. Dùng khi chưa mở cấu hình thật. Chưa có file,
    /// hoặc file hỏng, thì như lần chạy đầu.
    pub fn peek_app(path: &Path) -> AppSettings {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| Self::parse(&text).ok())
            .map_or_else(|| Self::fresh().app, |(config, _)| config.app)
    }

    /// Đọc cấu hình. File hỏng hoặc khác version được đổi tên để giữ lại, không bị ghi đè, và
    /// app mở bằng bản chụp gần nhất còn đọc được.
    pub fn load(path: &Path) -> (Self, Option<Text>) {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return (Self::fresh(), None),
            // Không phải UTF-8 cũng là file hỏng: xử lý như JSON sai.
            Err(e) if e.kind() == ErrorKind::InvalidData => String::new(),
            Err(e) => {
                let note = text!(
                    "Không đọc được cấu hình ({e}); dùng mặc định",
                    "Could not read the configuration ({e}); using defaults"
                );
                return (Self::fresh(), Some(note));
            }
        };
        match Self::parse(&text) {
            Ok((config, broken)) => {
                let version = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v["version"].as_u64());
                if let Some(old) = version.filter(|v| *v < CONFIG_VERSION.into()) {
                    // Giữ nguyên bản cũ để quay lại phiên bản trước khi cần.
                    let backup = path.with_extension(format!("v{old}.json"));
                    if backup.exists() || fs::write(&backup, &text).is_ok() {
                        let _ = config.save(path);
                        log(&format!(
                            "Nâng cấu hình từ version {old} lên {CONFIG_VERSION}, bản cũ: {}",
                            backup.display()
                        ));
                    }
                }
                let note = (!broken.is_empty()).then(|| {
                    let backup = path.with_extension("invalid.json");
                    let _ = fs::write(&backup, &text);
                    let list = || {
                        broken
                            .iter()
                            .map(Text::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    text!(
                        "Cấu hình hỏng ở mục {}: đã bỏ qua mục đó, bản cũ giữ tại {}",
                        "Broken configuration entries were skipped: {}. The old file is kept at {}",
                        list(),
                        backup.display()
                    )
                });
                (config, note)
            }
            Err(e) => {
                let backup = path.with_extension("invalid.json");
                let kept = match fs::rename(path, &backup) {
                    Ok(()) => text!(
                        "file hỏng giữ tại {}",
                        "the broken file is kept at {}",
                        backup.display()
                    ),
                    Err(e) => text!(
                        "không sao lưu được file hỏng: {e}",
                        "the broken file could not be backed up: {e}"
                    ),
                };
                let newest = Snapshot::list(path)
                    .into_iter()
                    .find_map(|s| Some((s.read()?, s)));
                let (config, used) = match newest {
                    Some((config, s)) => {
                        let used = text!(
                            "đã khôi phục bản chụp {}",
                            "restored the snapshot from {}",
                            s.label()
                        );
                        (config, used)
                    }
                    None => (Self::fresh(), text!("dùng mặc định", "using defaults")),
                };
                let note = text!(
                    "Cấu hình lỗi: {e}; {used}, {kept}",
                    "Configuration error: {e}; {used}, {kept}"
                );
                (config, Some(note))
            }
        }
    }

    /// Ghi ra file tạm, đẩy xuống đĩa, rồi đổi tên đè lên file chính.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let mut file = File::create(&tmp)?;
        file.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    }
}

/// Bản chụp cấu hình trong `data/snapshots`, để khôi phục khi file chính hỏng hoặc chỉnh nhầm.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    path: PathBuf,
    /// Dạng `20261228-091500`.
    stamp: String,
}

impl Snapshot {
    pub const KEEP: usize = 8;

    fn dir(config_path: &Path) -> PathBuf {
        config_path.with_file_name("snapshots")
    }

    /// Mới nhất trước.
    pub fn list(config_path: &Path) -> Vec<Self> {
        let mut found: Vec<Self> = fs::read_dir(Self::dir(config_path))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_name()?.to_str()?;
                let stamp = name.strip_prefix("config-")?.strip_suffix(".json")?;
                let stamp = stamp.to_owned();
                Some(Self { path, stamp })
            })
            .collect();
        found.sort_by(|a, b| b.stamp.cmp(&a.stamp));
        found
    }

    /// Chụp `config`. Bỏ qua nếu giống hệt bản mới nhất; chỉ giữ `KEEP` bản.
    pub fn take(config: &Config, config_path: &Path) -> std::io::Result<()> {
        Self::take_at(config, config_path, &LocalTime::now().file_stamp())
    }

    fn take_at(config: &Config, config_path: &Path, stamp: &str) -> std::io::Result<()> {
        let existing = Self::list(config_path);
        if existing.first().and_then(Self::read).as_ref() == Some(config) {
            return Ok(());
        }
        config.save(&Self::dir(config_path).join(format!("config-{stamp}.json")))?;
        for old in Self::list(config_path).into_iter().skip(Self::KEEP) {
            let _ = fs::remove_file(old.path);
        }
        Ok(())
    }

    pub fn read(&self) -> Option<Config> {
        let text = fs::read_to_string(&self.path).ok()?;
        Config::parse(&text).ok().map(|(config, _)| config)
    }

    /// Thời điểm chụp, dạng `28/12 09:15` hoặc `28 Dec 09:15`.
    pub fn label(&self) -> String {
        let s = &self.stamp;
        match (s.get(4..6), s.get(6..8), s.get(9..11), s.get(11..13)) {
            (Some(month), Some(day), Some(h), Some(m)) => {
                const MONTHS: [&str; 12] = [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec",
                ];
                let number = month.parse::<usize>().unwrap_or(0);
                let name = MONTHS.get(number.wrapping_sub(1)).unwrap_or(&month);
                tf!("{day}/{month} {h}:{m}", "{day} {name} {h}:{m}")
            }
            _ => s.clone(),
        }
    }
}

/// Nơi để NineVox: thư mục project nếu chạy từ `target/`, ngược lại là thư mục chứa file exe.
fn program_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors()
        .skip(1)
        .find(|dir| dir.join("Cargo.toml").is_file())
        .or(exe.parent())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

/// Thư mục gốc cho `data`, `logs`, `recordings`. Có thể ép bằng biến môi trường `NINEVOX_DATA_DIR`.
pub fn app_dir() -> PathBuf {
    std::env::var_os("NINEVOX_DATA_DIR").map_or_else(program_dir, PathBuf::from)
}

/// Thông báo giấy phép của các thư viện trong exe. File này luôn đi cùng chương trình, không nằm trong thư mục dữ liệu.
pub fn notices_path() -> PathBuf {
    program_dir().join("THIRD-PARTY-NOTICES.md")
}

pub fn config_path() -> PathBuf {
    app_dir().join("data").join("config.json")
}

pub fn recordings_dir() -> PathBuf {
    app_dir().join("recordings")
}

/// Nơi để bản mới tải về.
pub fn updates_dir() -> PathBuf {
    app_dir().join("updates")
}

pub fn logs_dir() -> PathBuf {
    app_dir().join("logs")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::EngineChoice;
    use crate::dsp::settings::{AiVoice, VoiceKind};
    use crate::dsp::settings::{EqPreset, Tone, VoiceChanger};
    use crate::hotkey::HotkeyAction;
    use crate::test_util::TempDir;

    fn sample() -> Config {
        Config {
            input: Some(DeviceRef {
                id: "{0.0.1}.{abc}".into(),
                name: "Micro \"thật\"".into(),
            }),
            dsp: DspSettings {
                output_gain_db: -6.5,
                ..Default::default()
            },
            muted: true,
            bypass: true,
            ..Config::default()
        }
    }

    fn names(broken: &[Text]) -> Vec<&str> {
        broken.iter().map(Text::as_str).collect()
    }

    #[test]
    fn json_round_trip() {
        let json = serde_json::to_string(&sample()).unwrap();
        assert_eq!(Config::parse(&json).unwrap(), (sample(), vec![]));
    }

    #[test]
    fn missing_fields_use_defaults_and_unknown_fields_are_ignored() {
        let c = Config::parse(r#"{"version":6,"muted":true,"tuong_lai":5}"#)
            .unwrap()
            .0;
        assert_eq!(
            c,
            Config {
                muted: true,
                ..Config::default()
            }
        );
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let c = Config::parse(
            r#"{"version":4,"buffer_ms":0,"dsp":{"output_gain_db":99,"gate":{"attack_ms":-1}}}"#,
        )
        .unwrap()
        .0;
        assert_eq!(c.dsp.output_gain_db, 12.0);
        assert_eq!(c.dsp.gate.attack_ms, 0.5);
        assert_eq!(c.dsp.gate.hold_ms, 200.0, "trường thiếu lấy mặc định");
        assert_eq!(c.buffer_ms, Some(10));
    }

    /// Cấu hình 0.2.5 và cũ hơn chưa có mục nghe thử.
    #[test]
    fn old_files_get_a_quiet_monitor_and_keep_everything_else() {
        let mut old = serde_json::to_value(sample()).unwrap();
        assert!(old.as_object_mut().unwrap().remove("monitor").is_some());
        let (config, broken) = Config::parse(&old.to_string()).unwrap();
        assert_eq!((config, broken), (sample(), vec![]));
        for json in [r#"{"version":1}"#, r#"{"version":3}"#, FROM_0_1] {
            let monitor = Config::parse(json).unwrap().0.monitor;
            assert_eq!(monitor, MonitorSettings::default());
            assert_eq!((monitor.device, monitor.volume_db), (None, -12.0));
        }
    }

    #[test]
    fn monitor_device_and_volume_are_saved_but_never_the_switch() {
        let dir = TempDir::new("cfg-monitor");
        let path = dir.0.join("config.json");
        let mut config = sample();
        config.monitor = MonitorSettings {
            device: Some(DeviceRef {
                id: "tai-nghe".into(),
                name: "Headphones".into(),
            }),
            volume_db: -20.5,
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config.clone(), None));
        let saved = serde_json::to_value(&config).unwrap();
        let keys: Vec<_> = saved["monitor"].as_object().unwrap().keys().collect();
        assert_eq!(keys, ["device", "volume_db"]);
        // Profile không mang theo thiết bị của máy.
        let profile = serde_json::to_string(&config.profile_settings()).unwrap();
        assert!(!profile.contains("tai-nghe") && !profile.contains("volume_db"));
    }

    #[test]
    fn broken_monitor_values_become_safe_ones() {
        let parse = |monitor: &str| {
            let json = format!(r#"{{"version":4,"muted":true,"monitor":{monitor}}}"#);
            let (c, broken) = Config::parse(&json).unwrap();
            assert!(c.muted, "mục khác giữ nguyên");
            (c.monitor.volume_db, broken.len())
        };
        for kept in [-40.0, -12.0, 0.0, 6.0, 12.0] {
            assert_eq!(parse(&format!(r#"{{"volume_db":{kept}}}"#)), (kept, 0));
        }
        assert_eq!(parse(r#"{"volume_db":12.5}"#), (12.0, 0));
        assert_eq!(parse(r#"{"volume_db":30}"#), (12.0, 0));
        assert_eq!(parse(r#"{"volume_db":-900}"#), (-40.0, 0));
        assert_eq!(parse(r#"{"volume_db":"to"}"#), (-12.0, 1));
        assert_eq!(parse(r#"{"volume_db":null,"device":5}"#), (-12.0, 2));
        assert_eq!(parse("7"), (-12.0, 1));
        // JSON không ghi được các số này, nhưng cấu hình trong bộ nhớ thì có thể có.
        for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut monitor = MonitorSettings {
                volume_db: odd,
                ..Default::default()
            };
            monitor.sanitize();
            assert_eq!(monitor, MonitorSettings::default());
        }
    }

    /// File do chính bản 0.4.0 ghi, âm lượng nghe 0 dB: mở lên không ghi lại gì, và lưu lại chỉ thêm nhóm giọng
    /// AI, và màu System đã bỏ thành NineVox.
    #[test]
    fn a_file_from_0_4_0_is_kept_byte_for_byte() {
        let dir = TempDir::new("cfg-0.4.0");
        let path = dir.0.join("config.json");
        fs::write(&path, FROM_0_4_0).unwrap();
        let (config, note) = Config::load(&path);
        assert_eq!(note, None);
        assert_eq!(
            config.monitor.volume_db, 0.0,
            "không tự nhảy lên +6 hay +12"
        );
        assert_eq!(config.monitor.device.as_ref().unwrap().id, "id-tai-nghe");
        assert_eq!(fs::read_to_string(&path).unwrap(), FROM_0_4_0);
        config.save(&path).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        let saved = without_ai(serde_json::from_str(&saved).unwrap());
        let mut old: Value = serde_json::from_str(FROM_0_4_0).unwrap();
        assert_eq!(old["app"]["accent"], "windows");
        old["app"]["accent"] = "nine_vox".into();
        assert_eq!(saved, old);
        assert_eq!(
            fs::read_dir(&dir.0).unwrap().count(),
            1,
            "không có bản v6 thừa"
        );

        let mut louder = config.clone();
        louder.monitor.volume_db = 12.0;
        louder.save(&path).unwrap();
        assert_eq!(Config::load(&path), (louder, None));
    }

    #[test]
    fn version_1_keeps_personal_settings_and_moves_to_automatic_buffer() {
        let v1 = |ms| {
            format!(
                r#"{{"version":1,"input":{{"id":"a","name":"mic"}},"output":{{"id":"b","name":"cable"}},
                "output_gain_db":12.0,"muted":true,"bypass":false,"target_buffer_ms":{ms}}}"#
            )
        };
        let c = Config::parse(&v1(30)).unwrap().0;
        assert_eq!(c.version, CONFIG_VERSION);
        assert_eq!(
            (c.dsp.output_gain_db, c.muted, c.bypass),
            (12.0, true, false)
        );
        assert_eq!(c.input.unwrap().id, "a");
        assert_eq!(c.output.unwrap().id, "b");
        assert_eq!((c.latency_mode, c.buffer_ms), (LatencyMode::Balanced, None));
        assert_eq!(Config::parse(&v1(45)).unwrap().0.buffer_ms, Some(45));
    }

    #[test]
    fn version_2_keeps_everything_and_gets_default_dsp() {
        let v2 = r#"{"version":2,"input":{"id":"a","name":"mic"},"output":null,
            "output_gain_db":-3.5,"muted":false,"bypass":true,"latency_mode":"low","buffer_ms":20}"#;
        let mut c = Config::parse(v2).unwrap().0;
        assert_eq!(c.profiles[0].settings, c.profile_settings());
        c.profiles.clear();
        c.active_profile = None;
        assert_eq!(
            c,
            Config {
                input: Some(DeviceRef {
                    id: "a".into(),
                    name: "mic".into()
                }),
                bypass: true,
                latency_mode: LatencyMode::Low,
                buffer_ms: Some(20),
                dsp: DspSettings {
                    output_gain_db: -3.5,
                    ..Default::default()
                },
                ..Config::default()
            }
        );
    }

    #[test]
    fn upgrading_backs_up_the_old_file_and_saves_the_new_one() {
        for version in [1, 2] {
            let dir = TempDir::new(&format!("cfg-v{version}"));
            let path = dir.0.join("config.json");
            let old = format!(r#"{{"version":{version},"output_gain_db":12.0}}"#);
            fs::write(&path, &old).unwrap();
            let (config, note) = Config::load(&path);
            assert_eq!(note, None);
            assert_eq!(config.dsp.output_gain_db, 12.0);
            let kept = dir.0.join(format!("config.v{version}.json"));
            assert_eq!(fs::read_to_string(kept).unwrap(), old);
            let saved = fs::read_to_string(&path).unwrap();
            assert_eq!(Config::parse(&saved).unwrap().0, config);
            assert!(saved.contains(r#""version": 6"#));
        }
    }

    #[test]
    fn broken_dsp_section_does_not_lose_devices_or_other_sections() {
        let json = r#"{"version":4,"input":{"id":"a","name":"mic"},"dsp":{
            "input_gain_db":4.0,"gate":{"attack_ms":"nhanh"},"eq":{"preset":"khong_co"},
            "compressor":{"ratio":3.0},"limiter":null}}"#;
        let (c, broken) = Config::parse(json).unwrap();
        assert_eq!(names(&broken), ["eq", "gate", "limiter"]);
        assert_eq!(c.input.unwrap().id, "a");
        assert_eq!((c.dsp.input_gain_db, c.dsp.compressor.ratio), (4.0, 3.0));
        assert_eq!(c.dsp.gate, DspSettings::default().gate);
        let (c, _) = Config::parse(r#"{"version":6,"dsp":7}"#).unwrap();
        assert_eq!(c, Config::default());
    }

    #[test]
    fn newer_version_and_garbage_are_rejected() {
        assert!(Config::parse(r#"{"version":7}"#).is_err());
        for bad in ["", "{", "[]", "{}", r#"{"version":"4"}"#] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn save_replaces_existing_and_leaves_no_temp_file() {
        let dir = TempDir::new("cfg-save");
        let path = dir.0.join("data").join("config.json");
        Config::default().save(&path).unwrap();
        sample().save(&path).unwrap();
        assert_eq!(Config::load(&path), (sample(), None));
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn corrupt_file_is_kept_aside_and_missing_file_is_silent() {
        let dir = TempDir::new("cfg-bad");
        let path = dir.0.join("config.json");
        assert_eq!(Config::load(&path), (Config::fresh(), None));
        fs::write(&path, "hỏng").unwrap();
        let (config, note) = Config::load(&path);
        assert_eq!(config, Config::fresh());
        assert!(note.is_some());
        let kept = fs::read_to_string(dir.0.join("config.invalid.json")).unwrap();
        assert_eq!(kept, "hỏng");
    }

    /// File thật do bản 0.1 ghi (id thiết bị đã thay), với EQ sáng và gain mà người dùng đang thử.
    #[test]
    fn the_third_party_notices_are_found_next_to_the_program() {
        let notices = fs::read_to_string(notices_path()).unwrap();
        assert!(notices.contains("nnnoiseless") && notices.contains("Redistribution"));
    }

    const FROM_0_1: &str = include_str!("../tests/data/config-0.1.json");

    /// File thật do bản 0.3.1 ghi (tên và id thiết bị đã thay): preset Ấm, PEQ chỉnh tay riêng, ba profile theo
    /// preset và một profile đã tự kéo thanh.
    const FROM_0_3_1: &str = include_str!("../tests/data/config-0.3.1.json");

    /// File do bản 0.4.0 ghi (tên và id thiết bị là giả): Mute, preset Podcast, giọng nữ chỉnh riêng, một profile lưu
    /// đổi giọng đang bật.
    const FROM_0_4_0: &str = include_str!("../tests/data/config-0.4.0.json");

    /// Các thanh mà người dùng đã tự kéo trong hai file 0.1 và 0.3.1, và giá trị cùng tiếng ở thang mới.
    const EDITED_BEFORE: Tone = Tone {
        warmth: -5.0,
        clarity: 45.0,
        presence: 45.0,
        air: 35.0,
        rumble: 35.0,
        hiss: 25.0,
    };
    const EDITED_AFTER: Tone = Tone {
        warmth: -4.0,
        clarity: 25.0,
        presence: 28.0,
        air: 26.0,
        rumble: 35.0,
        hiss: 25.0,
    };

    /// Đi qua chữ như file thật: `to_value` giữ số f32 với đuôi lẻ mà file không có.
    fn json_of(value: impl Serialize) -> Value {
        serde_json::from_str(&serde_json::to_string(&value).unwrap()).unwrap()
    }

    /// Bỏ các nhóm của giọng AI (có từ 0.5.0; thư viện từ 0.5.1) sau khi chắc rằng chúng đang tắt và ở mặc định.
    fn without_ai(mut value: Value) -> Value {
        fn strip(value: &mut Value) {
            match value {
                Value::Object(map) => {
                    if map.contains_key("high_pass") {
                        let voice = map["voice"].as_object_mut().unwrap();
                        let ai = voice.remove("ai").expect("file mới luôn có nhóm này");
                        assert_eq!(ai["enabled"], false);
                        assert_eq!(ai, json_of(AiVoice::default()));
                    }
                    map.values_mut().for_each(strip);
                }
                Value::Array(list) => list.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut value);
        let root = value.as_object_mut().unwrap();
        assert_eq!(root.remove("ai"), Some(json_of(AiSetup::default())));
        assert_eq!(root.remove("library"), Some(json_of(Library::default())));
        value
    }

    /// Bỏ nhóm Voice changer (có từ 0.4.0) khỏi mọi chỗ có thông số DSP, sau khi chắc rằng nó đang tắt và ở mặc
    /// định. Phần còn lại phải giống từng mục với file của bản cũ.
    fn without_voice(mut value: Value) -> Value {
        fn strip(value: &mut Value) {
            match value {
                Value::Object(map) => {
                    if map.contains_key("high_pass") {
                        let voice = map.remove("voice").expect("file mới luôn có nhóm này");
                        assert_eq!(voice["enabled"], false);
                        assert_eq!(voice, json_of(VoiceChanger::default()));
                    }
                    map.values_mut().for_each(strip);
                }
                Value::Array(list) => list.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut value);
        // Chỉ có ở cả file cấu hình; một profile thì không bao giờ có.
        let root = value.as_object_mut().unwrap();
        if let Some(setup) = root.remove("ai") {
            assert_eq!(setup, json_of(AiSetup::default()));
            assert_eq!(root.remove("library"), Some(json_of(Library::default())));
        }
        value
    }

    /// Mọi file cũ mở ra với giọng AI tắt, ở cả thông số đang dùng lẫn từng profile.
    #[test]
    fn old_files_never_turn_the_ai_voice_on() {
        let v2 = r#"{"version":2,"input":null,"output":null,"output_gain_db":3.0}"#;
        for old in [v2, FROM_0_3_1, FROM_0_4_0] {
            let (config, broken) = Config::parse(old).unwrap();
            assert!(broken.is_empty(), "{broken:?}");
            assert_eq!(config.ai, AiSetup::default());
            assert_eq!(config.library, Library::default());
            let profiles = config.profiles.iter().map(|p| &p.settings.dsp);
            for dsp in profiles.chain([&config.dsp]) {
                // Bản 0.4.0 có thể lưu giọng DSP đang bật; việc đó không được thành giọng AI.
                assert_eq!(dsp.voice.ai, AiVoice::default());
                assert_ne!(dsp.voice.kind(), VoiceKind::Ai);
            }
        }
        assert!(!Config::fresh().dsp.voice.ai.enabled);
    }

    /// Thư mục engine và model lưu theo máy, không theo profile. Bản NineVox cũ đọc file có giọng AI đang bật thì để giọng gốc.
    #[test]
    fn ai_folders_are_saved_but_stay_out_of_profiles() {
        let dir = TempDir::new("cfg-ai");
        let path = dir.0.join("config.json");
        let mut config = Config::fresh_for(Lang::Vi);
        config.ai.engine_dir = r"E:\thu\engine-rieng".into();
        config.ai.model_dir = r"E:\thu\model-rieng".into();
        config.dsp.voice.choose(VoiceKind::Ai);
        config.dsp.voice.set_on(true);
        config.dsp.voice.ai.pitch = 12.5;
        config.adopt_model();
        let settings = config.profile_settings();
        config.profiles.create("Giọng AI", settings).unwrap();
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config.clone(), None));

        let on_disk: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(on_disk["dsp"]["voice"]["enabled"], false);
        assert_eq!(on_disk["dsp"]["voice"]["ai"]["enabled"], true);
        let exported = crate::profile::export(config.profiles.last().unwrap());
        assert!(!exported.contains("rieng"), "{exported}");
        assert!(exported.contains("12.5"));
    }

    /// File đúng như 0.5.0 ghi: chưa có thư viện, và profile chưa biết mình dùng model nào.
    fn from_0_5_0(engine_dir: &str, model_dir: &str) -> Value {
        let mut config = Config::fresh_for(Lang::Vi);
        config.ai.engine_dir = engine_dir.into();
        config.ai.model_dir = model_dir.into();
        config.dsp.voice.choose(VoiceKind::Ai);
        (config.dsp.voice.ai.speaker, config.dsp.voice.ai.pitch) = (15, 11.5);
        config.dsp.voice.ai.formant = -0.5;
        config.dsp.voice.ai.dsp_fallback = true;
        let mut saved = config.profile_settings();
        saved.dsp.voice.ai.pitch = 9.0;
        config.active_profile = config.profiles.create("AI của tôi", saved).ok();
        let mut value = json_of(&config);
        assert!(value.as_object_mut().unwrap().remove("library").is_some());
        assert!(!value.to_string().contains("ai_model"));
        value
    }

    /// Engine, model và các thanh của 0.5.0 thành mục đầu tiên của thư viện; mọi mục khác giữ nguyên từng giá trị.
    #[test]
    fn the_model_from_0_5_0_becomes_the_first_library_entry() {
        let dir = TempDir::new("cfg-0.5.0");
        let path = dir.0.join("config.json");
        let old = from_0_5_0(r"E:\thu\engine", r"E:\thu\model");
        fs::write(&path, old.to_string()).unwrap();
        let (config, note) = Config::load(&path);
        assert_eq!(note, None);
        let [model] = &config.library.models[..] else {
            panic!("{:?}", config.library);
        };
        assert_eq!((model.id, &*model.dir), (1, r"E:\thu\model"));
        assert_eq!((model.voice.speaker, model.voice.pitch), (15, 11.5));
        assert_eq!(model.voice.formant, -0.5);
        assert_eq!(config.active_model(), Some(model));
        assert!(!config.dsp.voice.is_on(), "đang tắt thì vẫn tắt");
        let uses: Vec<_> = config
            .profiles
            .iter()
            .map(|p| p.settings.ai_model)
            .collect();
        assert_eq!(uses, [None, None, None, None, Some(1)]);

        // Đọc thì không ghi gì; ghi ra rồi thì chỉ thêm đúng hai thứ mới, và mở lại không thêm lần nữa.
        assert_eq!(fs::read_to_string(&path).unwrap(), old.to_string());
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path), (config.clone(), None));
        let mut new: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        new.as_object_mut().unwrap().remove("library").unwrap();
        let profile = new["profiles"][4].as_object_mut().unwrap();
        assert_eq!(profile.remove("ai_model"), Some(1.into()));
        assert_eq!(new, old);

        // Chưa chọn model thì thư viện rỗng.
        let (config, _) = Config::parse(&from_0_5_0("", " ").to_string()).unwrap();
        assert_eq!(config.library, Library::default());
        assert!(
            config
                .profiles
                .iter()
                .all(|p| p.settings.ai_model.is_none())
        );
    }

    /// Quay về 0.5.0 rồi lên lại: bản cũ bỏ thư viện nhưng giữ số id trong profile không nổi. Không gì được trỏ nhầm.
    #[test]
    fn a_library_entry_is_added_only_for_an_unknown_active_folder() {
        let mut config = Config::fresh_for(Lang::Vi);
        config.library.add(r"D:\a", [].into_iter()).unwrap();
        config.library.add(r"D:\b", [].into_iter()).unwrap();
        config.ai.model_dir = "d:/B/".into();
        let parsed = Config::parse(&json_of(&config).to_string()).unwrap().0;
        assert_eq!(parsed, config, "đã có trong thư viện, chỉ khác cách viết");
        config.ai.model_dir = r"D:\c".into();
        config.dsp.voice.choose(VoiceKind::Ai);
        let settings = config.profile_settings();
        assert_eq!(settings.ai_model, None);
        config.profiles.create("AI", settings).unwrap();
        let parsed = Config::parse(&json_of(&config).to_string()).unwrap().0;
        assert_eq!(parsed.active_model().unwrap().id, 3);
        let last = parsed.profiles.last().unwrap();
        assert_eq!(
            last.settings.ai_model, None,
            "không đoán khi có nhiều model"
        );
    }

    #[test]
    fn broken_library_entries_do_not_lose_the_rest() {
        let mut config = Config::fresh_for(Lang::Vi);
        for dir in [r"D:\a", r"D:\b", r"D:\c", r"D:\d", r"D:\e"] {
            config.library.add(dir, [].into_iter()).unwrap();
        }
        config.library.models[0].voice.pitch = 7.0;
        config.library.models[0].source = "tự ghi".into();
        config.muted = true;
        let mut value = json_of(&config);
        value["library"][1] = 5.into();
        value["library"][2]["dir"] = "d:/A".into();
        value["library"][3]["id"] = 1.into();
        value["library"][4]["voice"]["pitch"] = 900.0.into();
        let (parsed, broken) = Config::parse(&value.to_string()).unwrap();
        assert_eq!(names(&broken), ["model 2", "model 3", "model 4"]);
        let kept = &parsed.library.models;
        assert_eq!(kept.iter().map(|m| m.id).collect::<Vec<_>>(), [1, 5]);
        assert_eq!(kept[0], config.library.models[0]);
        assert_eq!(kept[1].voice.pitch, 24.0);
        assert!(parsed.muted);

        value["library"] = "hỏng".into();
        let (parsed, broken) = Config::parse(&value.to_string()).unwrap();
        assert_eq!(names(&broken), ["library"]);
        assert_eq!((parsed.library, parsed.muted), (Library::default(), true));
    }

    #[test]
    fn broken_ai_settings_become_safe_ones() {
        let mut value = json_of(Config::fresh_for(Lang::Vi));
        value["ai"] = serde_json::json!({ "engine": "la", "engine_dir": 5, "model_dir": "E:/m" });
        value["dsp"]["voice"]["enabled"] = true.into();
        value["dsp"]["voice"]["ai"]["enabled"] = true.into();
        value["dsp"]["voice"]["ai"]["pitch"] = 900.0.into();
        let (config, broken) = Config::parse(&value.to_string()).unwrap();
        assert_eq!(broken.len(), 2, "{broken:?}");
        assert_eq!(config.ai.engine, EngineChoice::Beatrice);
        assert_eq!(
            (&*config.ai.engine_dir, &*config.ai.model_dir),
            ("", "E:/m")
        );
        let voice = &config.dsp.voice;
        assert!(voice.enabled && !voice.ai.enabled, "không bao giờ cùng bật");
        assert_eq!(voice.ai.pitch, 24.0);
    }

    /// Ghi lại version, và đặt mọi thanh EQ bằng giá trị mà `tone` gán cho preset đó.
    fn with_preset_tones(value: &mut Value, version: u32, tone: fn(EqPreset) -> Tone) {
        value["version"] = version.into();
        let set = |dsp: &mut Value| {
            let preset = serde_json::from_value(dsp["eq"]["preset"].clone()).unwrap();
            dsp["eq"]["tone"] = json_of(tone(preset));
        };
        set(&mut value["dsp"]);
        for profile in value["profiles"].as_array_mut().unwrap() {
            set(&mut profile["dsp"]);
        }
    }

    #[test]
    fn version_4_file_from_0_3_1_changes_only_the_simple_sliders() {
        let dir = TempDir::new("cfg-v4");
        let path = dir.0.join("config.json");
        fs::write(&path, FROM_0_3_1).unwrap();
        let (config, note) = Config::load(&path);
        assert_eq!(note, None);

        // So mọi mục trên đĩa, không qua kiểu dữ liệu của app: thiết bị, nghe thử, gain, gate, compressor,
        // PEQ chỉnh tay, profile, phím tắt và giao diện đều phải còn nguyên.
        let mut expected: Value = serde_json::from_str(FROM_0_3_1).unwrap();
        let edited = &expected["profiles"][0]["dsp"]["eq"]["tone"];
        assert_eq!(edited, &json_of(EDITED_BEFORE));
        with_preset_tones(&mut expected, 6, EqPreset::tone);
        expected["profiles"][0]["dsp"]["eq"]["tone"] = json_of(EDITED_AFTER);
        let keyboard = without_voice(json_of(&config.profiles[4]));
        assert_eq!(config.app.language, LanguageChoice::English);
        assert_eq!(keyboard["name"], "Keyboard Sound Test");
        expected["profiles"].as_array_mut().unwrap().push(keyboard);
        let saved = fs::read_to_string(&path).unwrap();
        let on_disk = without_voice(serde_json::from_str(&saved).unwrap());
        assert_eq!(on_disk, expected);
        let kept = fs::read_to_string(dir.0.join("config.v4.json")).unwrap();
        assert_eq!(kept, FROM_0_3_1, "bản cũ còn nguyên từng byte");

        let mut eq = config.dsp.eq;
        assert_eq!(
            (eq.preset, eq.tone),
            (EqPreset::Warm, EqPreset::Warm.tone())
        );
        eq.select(EqPreset::Custom);
        let manual = eq.bands().map(|b| (b.freq, b.gain_db));
        for band in [(200.0, -12.4), (2500.0, 12.0), (4500.0, 12.0)] {
            assert!(manual.contains(&band), "{band:?}");
        }

        // Mở lần hai và lần ba: không quy đổi tiếp, không ghi lại gì.
        for _ in 0..2 {
            assert_eq!(Config::load(&path), (config.clone(), None));
            assert_eq!(fs::read_to_string(&path).unwrap(), saved);
        }
    }

    /// Không ghi được file mới (đĩa đầy, bị khóa): file cũ còn nguyên, và lần mở sau quy đổi lại từ đầu chứ
    /// không quy đổi chồng.
    #[test]
    fn failed_upgrade_loses_nothing_and_never_converts_twice() {
        let dir = TempDir::new("cfg-v4-fail");
        let path = dir.0.join("config.json");
        fs::write(&path, FROM_0_3_1).unwrap();
        let blocker = dir.0.join("config.json.tmp");
        fs::create_dir(&blocker).unwrap();
        let (first, note) = Config::load(&path);
        assert_eq!(note, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), FROM_0_3_1);
        assert_eq!(first.input.as_ref().unwrap().id, "mic-id");
        assert_eq!(first.profiles.len(), 5);

        fs::remove_dir(&blocker).unwrap();
        assert_eq!(Config::load(&path), (first.clone(), None));
        assert_ne!(fs::read_to_string(&path).unwrap(), FROM_0_3_1);
        assert_eq!(Config::load(&path), (first, None));
    }

    /// File mà bản 0.3.2 ghi ra sau khi nâng cấp file 0.3.1 ở trên.
    fn from_0_3_2(language: &str) -> Value {
        let mut value: Value = serde_json::from_str(FROM_0_3_1).unwrap();
        with_preset_tones(&mut value, 5, EqPreset::tone);
        value["profiles"][0]["dsp"]["eq"]["tone"] = json_of(EDITED_AFTER);
        value["app"]["language"] = language.into();
        value
    }

    #[test]
    fn version_5_file_only_gains_the_keyboard_profile_and_only_once() {
        for (language, name) in [
            ("vietnamese", "Soundtest bàn phím"),
            ("english", "Keyboard Sound Test"),
        ] {
            let dir = TempDir::new(&format!("cfg-v5-{language}"));
            let path = dir.0.join("config.json");
            let old = from_0_3_2(language);
            let text = serde_json::to_string_pretty(&old).unwrap();
            fs::write(&path, &text).unwrap();
            let (config, note) = Config::load(&path);
            assert_eq!(note, None);

            // So trên đĩa: ngoài version và một profile ở cuối, mọi mục còn nguyên, kể cả tên và thứ tự profile.
            let saved = fs::read_to_string(&path).unwrap();
            let mut new = without_voice(serde_json::from_str(&saved).unwrap());
            let added = new["profiles"].as_array_mut().unwrap().pop().unwrap();
            assert_eq!((&new["version"], &added["name"]), (&6.into(), &name.into()));
            new["version"] = 5.into();
            assert_eq!(new, old);
            let kept = fs::read_to_string(dir.0.join("config.v5.json")).unwrap();
            assert_eq!(kept, text, "bản cũ còn nguyên từng byte");

            let added = config.profiles.last().unwrap();
            assert_eq!(added.id, 5);
            assert_eq!(added.settings, keyboard_starter(&config.dsp).1);
            let gain = added.settings.dsp.input_gain_db;
            assert_eq!(gain, config.dsp.input_gain_db, "gain của micro đang dùng");
            assert_ne!(config.active_profile, Some(5), "không tự áp dụng");

            // Mở lại nhiều lần không thêm nữa; đã xóa thì không quay lại.
            for _ in 0..2 {
                assert_eq!(Config::load(&path), (config.clone(), None));
                assert_eq!(fs::read_to_string(&path).unwrap(), saved);
            }
            let mut without = config.clone();
            without.profiles.delete(5);
            without.save(&path).unwrap();
            assert_eq!(Config::load(&path), (without, None));
        }
    }

    #[test]
    fn keyboard_profile_is_not_added_next_to_an_equal_one() {
        for language in ["vietnamese", "english"] {
            let upgrade = |edit: &dyn Fn(&mut Value)| {
                let mut value = from_0_3_2(language);
                edit(&mut value["profiles"][2]);
                let before = value["profiles"].clone();
                let config = Config::parse(&value.to_string()).unwrap().0;
                let kept: Vec<Value> = config
                    .profiles
                    .iter()
                    .map(|p| without_voice(json_of(p)))
                    .collect();
                assert_eq!(kept[..4], before.as_array().unwrap()[..]);
                config.profiles.len()
            };
            // Trùng tên ở ngôn ngữ nào cũng tính, không phân biệt hoa thường.
            assert_eq!(upgrade(&|p| p["name"] = "keyboard SOUND test".into()), 4);
            assert_eq!(upgrade(&|p| p["name"] = "Soundtest bàn phím".into()), 4);
            // Tên khác nhưng đã tắt hết xử lý.
            let raw = |p: &mut Value| {
                for part in ["high_pass", "denoise", "gate", "eq", "compressor"] {
                    p["dsp"][part]["enabled"] = false.into();
                }
                p["dsp"]["output_gain_db"] = 0.0.into();
            };
            assert_eq!(upgrade(&raw), 4);
            assert_eq!(upgrade(&|p| p["name"] = "Bàn phím".into()), 5);
        }
    }

    /// Profile đang dùng bị hỏng và mang id lớn nhất: profile mới không được thành "đang dùng" thay nó.
    #[test]
    fn a_new_profile_never_inherits_a_broken_active_id() {
        let mut value = from_0_3_2("vietnamese");
        value["profiles"][3]["dsp"] = 5.into();
        value["active_profile"] = 4.into();
        let (config, broken) = Config::parse(&value.to_string()).unwrap();
        assert_eq!(names(&broken), ["profile 4"]);
        assert_eq!((config.profiles.len(), config.active_profile), (4, None));
    }

    #[test]
    fn upgrade_handles_odd_eq_sections() {
        let eq = |json: &str| {
            let json = format!(r#"{{"version":4,"muted":true,"dsp":{{"eq":{json}}}}}"#);
            let (c, broken) = Config::parse(&json).unwrap();
            assert!(c.muted, "mục khác giữ nguyên");
            (c.dsp.eq, broken.len())
        };
        // Bản cũ đưa 999 về 100 rồi mới nghe, nên quy đổi cũng phải bắt đầu từ 100.
        let (loud, broken) = eq(r#"{"tone":{"warmth":999,"rumble":-7}}"#);
        assert_eq!((loud.tone.warmth, loud.tone.rumble, broken), (75.0, 0.0, 0));
        // Có tên preset nhưng thiếu các thanh: bản cũ nghe là phẳng.
        let (flat, broken) = eq(r#"{"preset":"clear"}"#);
        assert_eq!(
            (flat.preset, flat.tone, broken),
            (EqPreset::Clear, Tone::default(), 0)
        );
        for bad in ["5", r#"{"preset":"la"}"#, r#"{"tone":{"warmth":"to"}}"#] {
            let (reset, broken) = eq(bad);
            assert_eq!((reset, broken), (Default::default(), 1), "{bad}");
        }
    }

    #[test]
    fn version_3_file_from_0_1_keeps_every_value() {
        let dir = TempDir::new("cfg-v3");
        let path = dir.0.join("config.json");
        fs::write(&path, FROM_0_1).unwrap();
        let (config, note) = Config::load(&path);
        assert_eq!(note, None);

        // So từng mục của file cũ với file mới trên đĩa, không qua kiểu dữ liệu của app.
        let old: Value = serde_json::from_str(FROM_0_1).unwrap();
        let new = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let mut new = without_voice(new);
        assert_eq!(new["version"], 6);
        // Người dùng tự kéo các thanh này: số đổi theo thang mới, tiếng giữ nguyên.
        assert_eq!(new["dsp"]["eq"]["tone"], json_of(EDITED_AFTER));
        assert_eq!(old["dsp"]["eq"]["tone"], json_of(EDITED_BEFORE));
        new["dsp"]["eq"]["tone"] = json_of(EDITED_BEFORE);
        for (key, value) in old.as_object().unwrap() {
            if key != "version" {
                assert_eq!(&new[key], value, "{key}");
            }
        }
        assert_eq!(
            (config.dsp.input_gain_db, config.dsp.output_gain_db),
            (11.0, -3.0)
        );

        // Bản cũ còn nguyên từng byte, và thông số cũ cũng nằm trong một profile.
        let kept = fs::read_to_string(dir.0.join("config.v3.json")).unwrap();
        assert_eq!(kept, FROM_0_1);
        let active = config
            .profiles
            .find(config.active_profile.unwrap())
            .unwrap();
        assert_eq!(active.name, UPGRADE_PROFILE);
        assert_eq!(active.settings, config.profile_settings());
        let names: Vec<_> = config.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                UPGRADE_PROFILE,
                "Game",
                "Họp",
                "Stream",
                "Soundtest bàn phím"
            ]
        );
        // Cài đặt app mới không tự làm gì khi chưa được chọn.
        assert_eq!(config.app, AppSettings::default());
        assert!(config.app.hotkeys.active().is_empty());

        // Mở lần hai: không nâng cấp lại, không thêm profile trùng.
        assert_eq!(Config::load(&path), (config, None));
    }

    #[test]
    fn every_old_color_name_still_opens() {
        for (name, choice) in [
            ("windows", AccentChoice::NineVox),
            ("nine_vox", AccentChoice::NineVox),
            ("ahri", AccentChoice::NineVox),
            ("green", AccentChoice::Green),
            ("blue", AccentChoice::Blue),
        ] {
            let json = format!(r#"{{"version":4,"app":{{"accent":"{name}"}}}}"#);
            let (c, broken) = Config::parse(&json).unwrap();
            assert_eq!((c.app.accent, broken), (choice, vec![]), "{name}");
        }
        // Khi ghi lại chỉ còn ba tên.
        let saved = AccentChoice::ALL.map(|choice| serde_json::to_value(choice).unwrap());
        assert_eq!(saved, ["nine_vox", "green", "blue"]);
        // Thiếu trường, hoặc tên màu lạ của bản khác: chỉ màu về mặc định, phần còn lại giữ nguyên.
        let missing = r#"{"version":4,"muted":true,"app":{"theme":"dark","glass":"off"}}"#;
        let (c, broken) = Config::parse(missing).unwrap();
        assert_eq!((c.app.accent, broken), (AccentChoice::NineVox, vec![]));
        assert_eq!(c.app.theme, ThemeChoice::Dark);
        let unknown = r#"{"version":4,"muted":true,"app":{"theme":"dark","accent":"la"}}"#;
        let (c, broken) = Config::parse(unknown).unwrap();
        assert_eq!(names(&broken), ["cài đặt accent"]);
        assert!(c.muted && c.app.theme == ThemeChoice::Dark);
    }

    /// Dựng đúng file mà bản 0.2.2 ghi: chưa có trường ngôn ngữ, màu mang tên cũ.
    fn from_0_2_2(accent: &str) -> (Config, String) {
        let mut config = sample();
        config.add_starters(Lang::Vi);
        config.active_profile = Some(2);
        config.latency_mode = LatencyMode::Low;
        config.buffer_ms = Some(25);
        config.app.theme = ThemeChoice::Light;
        config.app.glass = GlassChoice::On;
        config.app.on_close = OnClose::Tray;
        config.app.status_sound = true;
        config.app.hotkeys.mute.keys = "Ctrl+Alt+M".parse().ok();
        let mut value = json_of(&config);
        // Bản đó chưa có Soundtest bàn phím; việc nâng cấp thêm lại đúng profile này.
        value["profiles"].as_array_mut().unwrap().pop();
        with_preset_tones(&mut value, 4, EqPreset::tone_until_0_3_1);
        let app = value["app"].as_object_mut().unwrap();
        assert!(app.remove("language").is_some());
        app.insert("accent".into(), accent.into());
        (config, serde_json::to_string_pretty(&value).unwrap())
    }

    /// Nâng từ 0.2.2 chỉ thêm ngôn ngữ, đổi tên màu và đổi các thanh EQ sang preset mới; không đụng thiết bị,
    /// profile, phần DSP khác hay phím.
    #[test]
    fn upgrading_from_0_2_2_changes_only_language_and_color() {
        for (accent, choice, saved) in [
            ("windows", AccentChoice::NineVox, "nine_vox"),
            ("nine_vox", AccentChoice::NineVox, "nine_vox"),
            ("ahri", AccentChoice::NineVox, "nine_vox"),
        ] {
            let dir = TempDir::new(&format!("cfg-022-{accent}"));
            let path = dir.0.join("config.json");
            let (mut expected, text) = from_0_2_2(accent);
            expected.app.accent = choice;
            expected.app.language = LanguageChoice::Vietnamese;
            fs::write(&path, &text).unwrap();
            assert_eq!(Config::load(&path), (expected.clone(), None));
            assert_eq!(Config::peek_app(&path), expected.app);

            // So từng mục trên đĩa sau khi lưu, không qua kiểu dữ liệu của app.
            expected.save(&path).unwrap();
            let read = |text: &str| -> Value { serde_json::from_str(text).unwrap() };
            let mut old = read(&text);
            with_preset_tones(&mut old, 6, EqPreset::tone);
            let profiles = old["profiles"].as_array_mut().unwrap();
            profiles.push(json_of(&expected.profiles[3]));
            let new = read(&fs::read_to_string(&path).unwrap());
            old["app"]["accent"] = saved.into();
            old["app"]["language"] = "vietnamese".into();
            assert_eq!(new, old);
        }
    }

    /// Màu System của bản 0.6.0 thành NineVox, và trên đĩa đó là chỗ duy nhất đổi: theme, ngôn ngữ và kính theo Windows vẫn
    /// theo Windows, còn tiếng, thiết bị, profile và phím giữ nguyên.
    #[test]
    fn the_removed_system_color_becomes_ninevox_and_nothing_else_changes() {
        let dir = TempDir::new("cfg-060-color");
        let path = dir.0.join("config.json");
        let mut config = sample();
        config.add_starters(Lang::En);
        config.active_profile = Some(2);
        config.app.theme = ThemeChoice::System;
        config.app.language = LanguageChoice::System;
        config.app.glass = GlassChoice::Auto;
        config.app.on_close = OnClose::Tray;
        let mut old = json_of(&config);
        old["app"]["accent"] = "windows".into();
        fs::write(&path, serde_json::to_string_pretty(&old).unwrap()).unwrap();

        let mut expected = config;
        expected.app.accent = AccentChoice::NineVox;
        assert_eq!(
            Config::load(&path),
            (expected.clone(), None),
            "không báo lỗi gì"
        );
        assert_eq!(Config::peek_app(&path), expected.app);
        expected.save(&path).unwrap();
        old["app"]["accent"] = "nine_vox".into();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), old);

        // Hai tông mới lưu rồi mở lại vẫn là chính nó.
        for tone in [AccentChoice::Green, AccentChoice::Blue] {
            expected.app.accent = tone;
            expected.save(&path).unwrap();
            assert_eq!(Config::load(&path), (expected.clone(), None));
        }
    }

    /// Tổ hợp hai phím chỉ là một dạng chữ mới của trường cũ: file cũ và phím cũ không đổi gì.
    #[test]
    fn two_key_hotkeys_round_trip_next_to_old_ones() {
        let mut config = sample();
        let hotkeys = &mut config.app.hotkeys;
        for (action, keys) in HotkeyAction::ALL
            .into_iter()
            .zip(["Ctrl+U+I", "Ctrl+Alt+M", "F9"])
        {
            hotkeys.assign(action, keys.parse().unwrap()).unwrap();
        }
        hotkeys.window.enabled = false;
        let json = serde_json::to_string(&config).unwrap();
        for keys in [
            r#""keys":"Ctrl+U+I""#,
            r#""keys":"Ctrl+Alt+M""#,
            r#""keys":"F9""#,
        ] {
            assert!(json.contains(keys), "{keys}");
        }
        assert_eq!(Config::parse(&json).unwrap(), (config, vec![]));

        // Ba phím chính: chỉ mất đúng phím tắt đó.
        let bad = json.replace("Ctrl+U+I", "Ctrl+U+I+O");
        let (parsed, broken) = Config::parse(&bad).unwrap();
        assert_eq!(broken.len(), 1);
        let hotkeys = parsed.app.hotkeys;
        assert!(hotkeys.mute.keys.is_none() && hotkeys.bypass.keys.is_some());
    }

    #[test]
    fn snapshots_with_old_color_names_still_open() {
        let dir = TempDir::new("cfg-022-snap");
        let path = dir.0.join("config.json");
        fs::create_dir_all(dir.0.join("snapshots")).unwrap();
        for (i, accent) in ["windows", "nine_vox", "ahri"].into_iter().enumerate() {
            let file = format!("snapshots/config-20261228-09150{i}.json");
            fs::write(dir.0.join(file), from_0_2_2(accent).1).unwrap();
        }
        let read: Vec<_> = Snapshot::list(&path)
            .iter()
            .map(|s| s.read().unwrap().app)
            .map(|app| (app.accent, app.language))
            .collect();
        let vi = LanguageChoice::Vietnamese;
        assert_eq!(read, [(AccentChoice::NineVox, vi); 3]);
        // File chính hỏng thì vẫn quay về được bản chụp cũ.
        fs::write(&path, "hỏng").unwrap();
        let (config, note) = Config::load(&path);
        assert_eq!(config.app.accent, AccentChoice::NineVox);
        assert_eq!(config.profiles.len(), 4);
        assert_eq!(
            config.profiles[0].settings.dsp.eq.tone,
            EqPreset::Gaming.tone()
        );
        assert!(note.is_some());
    }

    #[test]
    fn old_files_stay_vietnamese_whatever_windows_uses() {
        for json in [
            r#"{"version":1,"output_gain_db":0.0}"#,
            r#"{"version":3}"#,
            r#"{"version":4}"#,
            r#"{"version":4,"app":{}}"#,
            r#"{"version":4,"app":{"theme":"dark"}}"#,
        ] {
            let app = Config::parse(json).unwrap().0.app;
            assert_eq!(app.language, LanguageChoice::Vietnamese, "{json}");
            for system in [Lang::Vi, Lang::En] {
                assert_eq!(app.language.resolve_with(system), Lang::Vi);
            }
        }
    }

    #[test]
    fn new_configuration_follows_windows() {
        for (system, meeting, keyboard) in [
            (Lang::Vi, "Họp", "Soundtest bàn phím"),
            (Lang::En, "Meeting", "Keyboard Sound Test"),
        ] {
            let c = Config::fresh_for(system);
            assert_eq!(c.app.language, LanguageChoice::System);
            assert_eq!(c.app.language.resolve_with(system), system);
            let names: Vec<_> = c.profiles.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, ["Game", meeting, "Stream", keyboard]);
        }
        let dir = TempDir::new("cfg-new");
        let app = Config::load(&dir.0.join("config.json")).0.app;
        assert_eq!(app.language, LanguageChoice::System);
        assert_eq!(app.accent, AccentChoice::NineVox);
    }

    #[test]
    fn language_choice_is_saved_and_never_renames_profiles() {
        let dir = TempDir::new("cfg-lang");
        let path = dir.0.join("config.json");
        let mut config = Config::fresh_for(Lang::Vi);
        for (choice, name) in [
            (LanguageChoice::English, "english"),
            (LanguageChoice::Vietnamese, "vietnamese"),
            (LanguageChoice::System, "system"),
        ] {
            config.app.language = choice;
            config.save(&path).unwrap();
            let text = fs::read_to_string(&path).unwrap();
            assert!(text.contains(&format!(r#""language": "{name}""#)));
            assert_eq!(Config::load(&path), (config.clone(), None));
            assert_eq!(config.profiles[1].name, "Họp");
        }
        let odd = r#"{"version":4,"muted":true,"app":{"theme":"dark","language":"fr"}}"#;
        let (c, broken) = Config::parse(odd).unwrap();
        assert_eq!(names(&broken), ["cài đặt language"]);
        assert!(c.muted && c.app.theme == ThemeChoice::Dark);
    }

    #[test]
    fn peeking_never_touches_the_file() {
        let dir = TempDir::new("cfg-peek");
        let path = dir.0.join("config.json");
        assert_eq!(Config::peek_app(&path), Config::fresh().app);
        for text in [FROM_0_1, "hỏng", r#"{"version":4,"app":{"accent":"blue"}}"#] {
            fs::write(&path, text).unwrap();
            let app = Config::peek_app(&path);
            assert_eq!(app.accent == AccentChoice::Blue, text.contains("blue"));
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
            assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        }
    }

    #[test]
    fn deleted_starters_do_not_come_back() {
        let mut c = Config::fresh();
        assert_eq!(c.profiles.len(), 4);
        c.profiles.clear();
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(Config::parse(&json).unwrap().0.profiles, []);
    }

    #[test]
    fn broken_app_settings_and_profiles_do_not_lose_the_rest() {
        let mut c = sample();
        c.add_starters(Lang::Vi);
        c.active_profile = Some(2);
        c.app.theme = ThemeChoice::Dark;
        let mut v = serde_json::to_value(&c).unwrap();
        v["app"]["glass"] = "bong_bóng".into();
        v["app"]["hotkeys"]["mute"] = serde_json::json!({ "keys": "Win+?" });
        v["app"]["hotkeys"]["window"] = serde_json::json!({ "keys": "F9" });
        v["profiles"][1]["dsp"] = 5.into();
        v["profiles"][2]["id"] = 1.into();
        v["profiles"][2]["name"] = "game".into();
        v["latency_mode"] = "nhanh".into();
        let (c, broken) = Config::parse(&v.to_string()).unwrap();
        assert_eq!(
            names(&broken),
            [
                "phím tắt mute",
                "cài đặt glass",
                "profile 2",
                "latency_mode"
            ]
        );
        assert_eq!(c.app.theme, ThemeChoice::Dark);
        assert!(c.app.hotkeys.window.keys.is_some());
        assert_eq!(c.dsp, sample().dsp);
        assert_eq!(c.active_profile, None, "profile đang dùng đã hỏng");
        let kept: Vec<_> = c.profiles.iter().map(|p| (p.id, p.name.as_str())).collect();
        assert_eq!(
            kept,
            [(1, "Game"), (5, "game (2)"), (4, "Soundtest bàn phím")]
        );
    }

    #[test]
    fn corrupt_file_falls_back_to_newest_readable_snapshot() {
        let dir = TempDir::new("cfg-snap");
        let path = dir.0.join("config.json");
        for i in 0..12 {
            let mut c = sample();
            c.dsp.input_gain_db = i as f32;
            Snapshot::take_at(&c, &path, &format!("20261228-0915{i:02}")).unwrap();
            // Không đổi gì thì không chụp thêm.
            Snapshot::take_at(&c, &path, &format!("20261228-0916{i:02}")).unwrap();
        }
        let list = Snapshot::list(&path);
        assert_eq!(list.len(), Snapshot::KEEP);
        assert_eq!(list[0].label(), "28/12 09:15");
        assert_eq!(list[0].read().unwrap().dsp.input_gain_db, 11.0);

        fs::write(&list[0].path, "{ hỏng").unwrap();
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        let (config, note) = Config::load(&path);
        assert_eq!(config.dsp.input_gain_db, 10.0);
        let note = note.unwrap();
        assert!(note.get(Lang::Vi).contains("bản chụp 28/12 09:15"));
        assert!(note.get(Lang::En).contains("snapshot from 28 Dec 09:15"));
        assert!(dir.0.join("config.invalid.json").exists());
    }
}
