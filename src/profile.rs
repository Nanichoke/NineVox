//! Profile người dùng: ảnh chụp thông số DSP và độ trễ, có tên.
//!
//! Thiết bị, Mute và A/B cố ý không nằm trong profile: đổi profile giữa cuộc gọi không được đổi
//! micro hay tự mở mic, và file chia sẻ không mang theo tên thiết bị của máy.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ai::library::ModelVoice;
use crate::audio::latency::LatencyMode;
use crate::config::clamp_buffer;
use crate::dsp::settings::{DspSettings, Eq, EqPreset};
use crate::i18n::{Text, text};

pub const MAX_NAME: usize = 40;
/// 2: các thanh EQ đơn giản dùng thang của bản 0.3.2. File version 1 vẫn nhập được.
const FILE_VERSION: u32 = 2;
/// Profile thật chỉ vài KB; chặn sớm việc chọn nhầm file lớn.
pub const MAX_FILE_BYTES: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileSettings {
    #[serde(default)]
    pub latency_mode: LatencyMode,
    #[serde(default)]
    pub buffer_ms: Option<u32>,
    /// Model trong thư viện của máy này mà giọng AI của profile dùng. `None`: profile không dùng giọng AI, hoặc được lưu
    /// trước khi có thư viện. Không đi theo file xuất ra.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_model: Option<u32>,
    pub dsp: DspSettings,
}

impl ProfileSettings {
    /// Dùng để thu tiếng nguyên bản: không khâu nào đổi tiếng và Output gain 0 dB. Nhận ra bằng thông số chứ không
    /// bằng tên, nên người dùng đổi tên profile thoải mái.
    pub fn is_faithful(&self) -> bool {
        self.dsp.coloring().is_empty() && self.dsp.output_gain_db == 0.0
    }

    /// `now`, thông số đang chạy, có cho ra đúng tiếng của profile này không.
    ///
    /// Không bên nào chọn giọng AI thì các thanh của nó không tính: chúng thuộc về model, và đổi model không làm profile
    /// Game thành "đã sửa". Profile lưu trước khi có thư viện thì khớp với mọi model.
    pub fn matches(&self, now: &Self) -> bool {
        let mut now = *now;
        if !self.dsp.voice.ai.chosen && !now.dsp.voice.ai.chosen {
            ModelVoice::of(&self.dsp.voice.ai).apply(&mut now.dsp.voice.ai);
        }
        now.ai_model = self.ai_model.and(now.ai_model);
        *self == now
    }

    pub fn sanitize(&mut self) {
        self.dsp.sanitize();
        self.buffer_ms = clamp_buffer(self.buffer_ms);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: u32,
    pub name: String,
    #[serde(flatten)]
    pub settings: ProfileSettings,
}

/// Bỏ khoảng trắng thừa; từ chối tên rỗng, quá dài hoặc có ký tự điều khiển.
pub fn clean_name(name: &str) -> Result<String, Text> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(text!(
            "Tên profile không được để trống",
            "The profile name cannot be empty"
        ));
    }
    if name.chars().count() > MAX_NAME {
        return Err(text!(
            "Tên profile dài quá {MAX_NAME} ký tự",
            "The profile name is longer than {MAX_NAME} characters"
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(text!(
            "Tên profile có ký tự không hiển thị được",
            "The profile name has characters that cannot be displayed"
        ));
    }
    Ok(name)
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Thao tác trên danh sách profile. Mọi hàm giữ hai điều: `id` duy nhất, tên duy nhất.
pub trait ProfileList {
    fn list(&self) -> &Vec<Profile>;
    fn list_mut(&mut self) -> &mut Vec<Profile>;

    fn find(&self, id: u32) -> Option<&Profile> {
        self.list().iter().find(|p| p.id == id)
    }

    fn check_name(&self, name: &str, except: Option<u32>) -> Result<String, Text> {
        let name = clean_name(name)?;
        let taken = |p: &&Profile| Some(p.id) != except && same_name(&p.name, &name);
        match self.list().iter().find(taken) {
            Some(p) => Err(text!(
                "Đã có profile tên \"{}\"",
                "A profile named \"{}\" already exists",
                p.name
            )),
            None => Ok(name),
        }
    }

    /// Tên chưa dùng, thêm " (2)", " (3)"... khi trùng.
    fn free_name(&self, wanted: &str) -> String {
        let base = clean_name(wanted).unwrap_or_else(|_| "Profile".into());
        (1..)
            .map(|n| {
                let suffix = if n == 1 {
                    String::new()
                } else {
                    format!(" ({n})")
                };
                let keep = MAX_NAME - suffix.chars().count();
                let head: String = base.chars().take(keep).collect();
                format!("{}{suffix}", head.trim_end())
            })
            .find(|name| self.check_name(name, None).is_ok())
            .expect("luôn còn số chưa dùng")
    }

    fn create(&mut self, name: &str, settings: ProfileSettings) -> Result<u32, Text> {
        let name = self.check_name(name, None)?;
        let id = self.list().iter().map(|p| p.id).max().unwrap_or(0) + 1;
        self.list_mut().push(Profile { id, name, settings });
        Ok(id)
    }

    fn rename(&mut self, id: u32, name: &str) -> Result<(), Text> {
        let name = self.check_name(name, Some(id))?;
        let profile = self.list_mut().iter_mut().find(|p| p.id == id);
        let gone = || text!("Profile không còn tồn tại", "The profile no longer exists");
        profile.ok_or_else(gone)?.name = name;
        Ok(())
    }

    /// Bản sao nằm ngay sau bản gốc.
    fn duplicate(&mut self, id: u32) -> Option<u32> {
        let at = self.list().iter().position(|p| p.id == id)?;
        let source = self.list()[at].clone();
        let new = self
            .create(&self.free_name(&source.name), source.settings)
            .ok()?;
        let copy = self.list_mut().pop()?;
        self.list_mut().insert(at + 1, copy);
        Some(new)
    }

    fn delete(&mut self, id: u32) {
        self.list_mut().retain(|p| p.id != id);
    }

    /// Profile đứng sau `active`, quay vòng. Chưa có profile nào đang dùng thì lấy cái đầu.
    fn next_after(&self, active: Option<u32>) -> Option<u32> {
        let list = self.list();
        let at = active.and_then(|id| list.iter().position(|p| p.id == id));
        let next = at.map_or(0, |i| (i + 1) % list.len());
        list.get(next).map(|p| p.id)
    }
}

impl ProfileList for Vec<Profile> {
    fn list(&self) -> &Vec<Profile> {
        self
    }
    fn list_mut(&mut self) -> &mut Vec<Profile> {
        self
    }
}

/// Soundtest bàn phím: tắt mọi khâu đổi tiếng, limiter chỉ là trần an toàn. Input gain lấy từ `base` vì nó phụ thuộc
/// micro và khoảng cách. PEQ chỉnh tay cũng được mang theo, để áp profile này không làm mất nó; ở preset Tự nhiên nó
/// không có tác dụng.
pub fn keyboard_starter(base: &DspSettings) -> (Text, ProfileSettings) {
    let mut dsp = DspSettings {
        input_gain_db: base.input_gain_db,
        eq: Eq {
            custom: base.eq.custom,
            ..Default::default()
        },
        ..Default::default()
    };
    dsp.high_pass.enabled = false;
    dsp.denoise.enabled = false;
    dsp.gate.enabled = false;
    dsp.compressor.enabled = false;
    let settings = ProfileSettings {
        latency_mode: LatencyMode::Safe,
        buffer_ms: None,
        ai_model: None,
        dsp,
    };
    (text!("Soundtest bàn phím", "Keyboard Sound Test"), settings)
}

/// Game, Họp, Stream: điểm khởi đầu dựng từ các mức mà DSP 0.1 đã có. Gain và limiter lấy từ
/// `base`, vì chúng phụ thuộc micro chứ không phụ thuộc chế độ. Cuối cùng là Soundtest bàn phím.
pub fn starters(base: &DspSettings) -> [(Text, ProfileSettings); 4] {
    let make = |eq: EqPreset, amount: f32, latency_mode| {
        let mut dsp = DspSettings {
            input_gain_db: base.input_gain_db,
            output_gain_db: base.output_gain_db,
            limiter: base.limiter,
            ..Default::default()
        };
        dsp.denoise.amount = amount;
        dsp.eq.select(eq);
        ProfileSettings {
            latency_mode,
            buffer_ms: None,
            ai_model: None,
            dsp,
        }
    };
    let mut game = make(EqPreset::Gaming, 100.0, LatencyMode::Balanced);
    game.dsp.gate.range_db = 16.0;
    let meeting = make(EqPreset::Clear, 75.0, LatencyMode::Balanced);
    let mut stream = make(EqPreset::Podcast, 60.0, LatencyMode::Safe);
    stream.dsp.compressor.ratio = 3.0;
    [
        (Text::raw("Game"), game),
        (text!("Họp", "Meeting"), meeting),
        (Text::raw("Stream"), stream),
        keyboard_starter(base),
    ]
}

#[derive(Serialize, Deserialize)]
struct ProfileFile {
    ninevox_profile: u32,
    name: String,
    #[serde(flatten)]
    settings: ProfileSettings,
}

pub fn export(profile: &Profile) -> String {
    let file = ProfileFile {
        ninevox_profile: FILE_VERSION,
        name: profile.name.clone(),
        settings: ProfileSettings {
            ai_model: None,
            ..profile.settings
        },
    };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// Profile đọc từ file, chưa vào danh sách.
#[derive(Debug, PartialEq)]
pub struct Imported {
    pub name: String,
    pub settings: ProfileSettings,
    /// Có số ngoài khoảng đã được đưa về khoảng hợp lệ.
    pub adjusted: bool,
}

pub fn import(json: &str) -> Result<Imported, Text> {
    let value: Value = serde_json::from_str(json.trim()).map_err(|e| {
        text!(
            "File không phải JSON hợp lệ: {e}",
            "The file is not valid JSON: {e}"
        )
    })?;
    let version = value.get("ninevox_profile").and_then(Value::as_u64);
    match version {
        Some(v) if (1..=u64::from(FILE_VERSION)).contains(&v) => {}
        Some(v) => {
            return Err(text!(
                "Profile version {v} chưa được hỗ trợ",
                "Profile version {v} is not supported"
            ));
        }
        None if value.get("ninevox_eq").is_some() => {
            return Err(text!(
                "Đây là file EQ. Hãy nhập ở trang EQ, phần Nâng cao",
                "This is an EQ file. Import it on the EQ page, under Advanced"
            ));
        }
        None => {
            return Err(text!(
                "File này không phải profile NineVox",
                "This file is not a NineVox profile"
            ));
        }
    }
    if value.get("dsp").is_none() {
        return Err(text!(
            "Profile thiếu phần thông số \"dsp\"",
            "The profile has no \"dsp\" section"
        ));
    }
    let file: ProfileFile = serde_json::from_value(value).map_err(|e| {
        text!(
            "Profile có giá trị sai kiểu: {e}",
            "The profile has a value of the wrong type: {e}"
        )
    })?;
    let mut settings = file.settings;
    settings.sanitize();
    let adjusted = settings != file.settings;
    // Số thứ tự trong thư viện chỉ có nghĩa trên máy đã ghi ra nó.
    settings.ai_model = None;
    if version == Some(1) {
        settings.dsp.eq.upgrade_from_0_3_1();
    }
    Ok(Imported {
        name: clean_name(&file.name)?,
        settings,
        adjusted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::settings::{VoiceKind, VoiceMode};

    fn settings(gain: f32) -> ProfileSettings {
        ProfileSettings {
            latency_mode: LatencyMode::Low,
            buffer_ms: Some(25),
            ai_model: None,
            dsp: DspSettings {
                input_gain_db: gain,
                ..Default::default()
            },
        }
    }

    fn names(list: &[Profile]) -> Vec<&str> {
        list.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn create_rename_duplicate_delete() {
        let mut list = Vec::new();
        let night = list
            .create("  Discord   đêm khuya ", settings(1.0))
            .unwrap();
        let meeting = list.create("Họp rõ lời", settings(2.0)).unwrap();
        assert_eq!(names(&list), ["Discord đêm khuya", "Họp rõ lời"]);

        list.rename(meeting, "Họp công ty 🎧").unwrap();
        let copy = list.duplicate(night).unwrap();
        assert_eq!(
            names(&list),
            [
                "Discord đêm khuya",
                "Discord đêm khuya (2)",
                "Họp công ty 🎧"
            ]
        );
        assert_eq!(list.find(copy).unwrap().settings, settings(1.0));

        list.delete(night);
        assert_eq!(names(&list), ["Discord đêm khuya (2)", "Họp công ty 🎧"]);
        assert!(list.find(night).is_none());
        assert_eq!(list.duplicate(night), None);
        assert!(list.rename(night, "x").is_err());
    }

    #[test]
    fn empty_duplicate_and_unreadable_names_are_refused() {
        let mut list = Vec::new();
        let a = list.create("Ấm áp", settings(0.0)).unwrap();
        let b = list.create("Khác", settings(0.0)).unwrap();
        for bad in ["", "   ", "ấm ÁP", "a\u{7}b", &"x".repeat(MAX_NAME + 1)] {
            assert!(list.create(bad, settings(0.0)).is_err(), "{bad:?}");
            assert!(list.rename(b, bad).is_err(), "{bad:?}");
        }
        // Đổi hoa thường của chính nó thì được.
        list.rename(a, "ẤM ÁP").unwrap();
        assert_eq!(names(&list), ["ẤM ÁP", "Khác"]);
        // Tên dài tối đa vẫn nhân bản được mà không vượt giới hạn.
        let long = list.create(&"đ".repeat(MAX_NAME), settings(0.0)).unwrap();
        let copy = list.duplicate(long).unwrap();
        assert_eq!(
            list.find(copy).unwrap().name.chars().count(),
            MAX_NAME,
            "{}",
            list.find(copy).unwrap().name
        );
    }

    #[test]
    fn next_profile_wraps_around() {
        let mut list: Vec<Profile> = Vec::new();
        assert_eq!(list.next_after(None), None);
        let ids: Vec<u32> = ["a", "b", "c"]
            .map(|n| list.create(n, settings(0.0)).unwrap())
            .into();
        assert_eq!(list.next_after(None), Some(ids[0]));
        assert_eq!(list.next_after(Some(ids[0])), Some(ids[1]));
        assert_eq!(list.next_after(Some(ids[2])), Some(ids[0]));
        assert_eq!(list.next_after(Some(99)), Some(ids[0]));
    }

    #[test]
    fn export_import_round_trips_and_carries_no_device() {
        let profile = Profile {
            id: 7,
            name: "Podcast ấm · đêm".into(),
            settings: starters(&settings(9.0).dsp)[2].1,
        };
        let json = export(&profile);
        assert!(!json.contains("input\"") && !json.contains("muted"));
        assert_eq!(
            import(&json).unwrap(),
            Imported {
                name: profile.name,
                settings: profile.settings,
                adjusted: false
            }
        );
    }

    #[test]
    fn import_explains_what_is_wrong() {
        let eq = crate::dsp::settings::export_bands(&crate::dsp::settings::FLAT_BANDS);
        for (json, part) in [
            ("{", "JSON"),
            ("[]", "không phải profile"),
            (eq.as_str(), "file EQ"),
            (r#"{"ninevox_profile":9,"name":"a","dsp":{}}"#, "version 9"),
            (r#"{"ninevox_profile":1,"name":"a"}"#, "dsp"),
            (
                r#"{"ninevox_profile":1,"name":"a","dsp":{"gate":5}}"#,
                "sai kiểu",
            ),
            (r#"{"ninevox_profile":1,"name":" ","dsp":{}}"#, "để trống"),
        ] {
            let e = import(json).unwrap_err();
            assert!(e.as_str().contains(part), "{json}: {e}");
        }
    }

    #[test]
    fn import_brings_numbers_back_into_range_and_says_so() {
        let p = import(
            r#"{"ninevox_profile":1,"name":"a","buffer_ms":5000,"dsp":{"output_gain_db":90}}"#,
        )
        .unwrap();
        assert!(p.adjusted);
        assert_eq!(p.settings.dsp.output_gain_db, 12.0);
        assert_eq!(p.settings.buffer_ms, Some(100));
    }

    /// File do bản 0.3.1 xuất: preset nhận bản mới, thanh tự kéo giữ tiếng, PEQ chỉnh tay giữ nguyên. File của bản
    /// này thì không quy đổi nữa.
    #[test]
    fn older_files_are_converted_once() {
        let mut settings = settings(0.0);
        settings.dsp.eq.select(EqPreset::Podcast);
        settings.dsp.eq.custom[2].gain_db = 9.5;
        let profile = |settings| Profile {
            id: 1,
            name: "a".into(),
            settings,
        };
        let new = export(&profile(settings));
        assert_eq!(import(&new).unwrap().settings, settings);

        let mut old: Value = serde_json::from_str(&new).unwrap();
        old["ninevox_profile"] = 1.into();
        let tone = EqPreset::Podcast.tone_until_0_3_1();
        old["dsp"]["eq"]["tone"] = serde_json::to_value(tone).unwrap();
        let from_preset = import(&old.to_string()).unwrap();
        assert_eq!(
            (from_preset.settings, from_preset.adjusted),
            (settings, false)
        );

        old["dsp"]["eq"]["tone"]["warmth"] = 60.0.into();
        let edited = import(&old.to_string()).unwrap();
        let eq = edited.settings.dsp.eq;
        assert_eq!((eq.preset, eq.tone.warmth), (EqPreset::Podcast, 45.0));
        assert_eq!(eq.custom, settings.dsp.eq.custom);
        assert_eq!(
            import(&export(&profile(edited.settings))).unwrap().settings,
            edited.settings
        );

        old["dsp"]["eq"]["tone"]["warmth"] = 500.0.into();
        let loud = import(&old.to_string()).unwrap();
        assert!(loud.adjusted);
        assert_eq!(loud.settings.dsp.eq.tone.warmth, 75.0);
    }

    #[test]
    fn starters_keep_microphone_gain_and_stay_in_range() {
        let base = DspSettings {
            input_gain_db: 11.0,
            output_gain_db: -3.0,
            ..Default::default()
        };
        for (i, (name, s)) in starters(&base).into_iter().enumerate() {
            // Soundtest không bù Output gain; ba profile giọng nói giữ mức của người dùng.
            let output = if i == 3 { 0.0 } else { -3.0 };
            assert_eq!((s.dsp.input_gain_db, s.dsp.output_gain_db), (11.0, output));
            assert_eq!(s.is_faithful(), i == 3, "{name}");
            let mut clean = s;
            clean.sanitize();
            assert_eq!(clean, s, "{name}");
        }
    }

    /// Đang bật Voice changer mà tạo lại các profile có sẵn thì chúng vẫn tắt; profile tự lưu thì nhớ đúng trạng thái.
    #[test]
    fn only_profiles_saved_with_the_voice_changer_turn_it_on() {
        let mut mine = settings(0.0);
        mine.dsp.voice.enabled = true;
        mine.dsp.voice.mode = VoiceMode::Female;
        mine.dsp.voice.female.pitch = 8.5;
        for (name, s) in starters(&mine.dsp) {
            assert_eq!(s.dsp.voice, Default::default(), "{name}");
        }
        let json = export(&Profile {
            id: 1,
            name: "Nữ".into(),
            settings: mine,
        });
        let back = import(&json).unwrap();
        assert_eq!((back.settings, back.adjusted), (mine, false));

        // File của 0.3.3 không có nhóm này: mở ra là tắt và không báo đã sửa số.
        let mut old: Value = serde_json::from_str(&json).unwrap();
        old["dsp"].as_object_mut().unwrap().remove("voice").unwrap();
        let old = import(&old.to_string()).unwrap();
        assert!(!old.adjusted);
        assert_eq!(old.settings.dsp.voice, Default::default());
        assert_eq!(old.settings.dsp.eq, mine.dsp.eq);

        // Số ngoài khoảng bị kéo về, hướng lạ bị từ chối chứ không đoán.
        let loud = import(&json.replace("8.5", "40.0")).unwrap();
        assert!(loud.adjusted);
        assert_eq!(loud.settings.dsp.voice.female.pitch, 12.0);
        let mut odd: Value = serde_json::from_str(&json).unwrap();
        odd["dsp"]["voice"]["mode"] = "robot".into();
        assert!(import(&odd.to_string()).is_err());
    }

    /// Profile nhớ model nào trên máy này, nhưng số đó không ra khỏi máy và không vào từ máy khác.
    #[test]
    fn the_ai_model_stays_on_this_pc() {
        let mut mine = settings(0.0);
        mine.dsp.voice.choose(VoiceKind::Ai);
        mine.ai_model = Some(3);
        let json = export(&Profile {
            id: 1,
            name: "AI".into(),
            settings: mine,
        });
        assert!(!json.contains("ai_model"));
        let foreign = json.replacen('{', r#"{"ai_model":3,"#, 1);
        for json in [json, foreign] {
            let file = import(&json).unwrap();
            assert_eq!((file.settings.ai_model, file.adjusted), (None, false));
            assert_eq!(file.settings.dsp, mine.dsp);
        }
    }

    #[test]
    fn matching_ignores_ai_sliders_only_while_nobody_uses_the_ai() {
        let game = settings(0.0);
        let mut now = game;
        now.dsp.voice.ai.pitch = 3.0;
        assert!(game.matches(&now));
        now.dsp.output_gain_db = 1.0;
        assert!(!game.matches(&now));

        let mut ai = game;
        ai.dsp.voice.choose(VoiceKind::Ai);
        assert!(!game.matches(&ai) && !ai.matches(&game));
        let old = ai;
        ai.ai_model = Some(2);
        assert!(
            ai.matches(&ai) && old.matches(&ai),
            "profile cũ hợp với mọi model"
        );
        let mut other = ai;
        other.ai_model = Some(1);
        assert!(!ai.matches(&other));
        other = ai;
        other.dsp.voice.ai.pitch = 3.0;
        assert!(!ai.matches(&other));
    }

    #[test]
    fn keyboard_starter_leaves_the_sound_alone() {
        let mut base = starters(&DspSettings::default())[0].1.dsp;
        base.input_gain_db = 7.5;
        base.output_gain_db = 6.0;
        base.limiter.ceiling_db = -5.0;
        let mut bands = base.eq.bands();
        bands[3].gain_db = 12.0;
        base.eq.edit_bands(bands);
        let (name, s) = keyboard_starter(&base);
        assert_eq!(name.get(crate::i18n::Lang::Vi), "Soundtest bàn phím");
        assert_eq!(name.get(crate::i18n::Lang::En), "Keyboard Sound Test");
        let d = &s.dsp;
        assert!(!d.denoise.enabled && !d.gate.enabled && !d.compressor.enabled);
        assert!(!d.high_pass.enabled);
        assert_eq!(
            (d.eq.preset, d.eq.tone),
            (EqPreset::Natural, Default::default())
        );
        assert!(d.eq.bands().iter().all(|b| b.gain_db == 0.0));
        assert_eq!(d.eq.custom, bands, "PEQ chỉnh tay không bị mất");
        assert_eq!((d.input_gain_db, d.output_gain_db), (7.5, 0.0));
        assert_eq!(d.limiter.ceiling_db, -1.0);
        assert_eq!((s.latency_mode, s.buffer_ms), (LatencyMode::Safe, None));
        assert!(s.is_faithful());
    }
}
