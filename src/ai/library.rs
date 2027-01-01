//! Thư viện giọng: các model mà người dùng đã thêm trên máy này.
//!
//! Chỉ giữ đường dẫn và thông tin đi kèm. File model luôn nằm yên ở chỗ của nó: thêm không chép, bỏ khỏi thư viện không
//! xóa. Danh sách nằm trong cấu hình của máy, không vào profile hay file xuất ra.

use serde::{Deserialize, Serialize};

use super::model::Voice;
use crate::dsp::settings::AiVoice;
use crate::i18n::{Text, t, text};

/// Mỗi model được kiểm tra lại khi mở app, nên danh sách có giới hạn.
pub const MAX_MODELS: usize = 64;
pub const MAX_NAME: usize = 40;
pub const MAX_SOURCE: usize = 160;

/// Các thanh của giọng AI, giữ riêng cho từng model vì giọng số 5 hay +10 bán cung ở hai model là hai thứ khác nhau.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelVoice {
    pub speaker: u8,
    pub pitch: f32,
    pub formant: f32,
    pub intonation: f32,
    pub neighbors: u8,
}

impl Default for ModelVoice {
    fn default() -> Self {
        Self::of(&AiVoice::default())
    }
}

impl ModelVoice {
    pub fn of(voice: &AiVoice) -> Self {
        Self {
            speaker: voice.speaker,
            pitch: voice.pitch,
            formant: voice.formant,
            intonation: voice.intonation,
            neighbors: voice.neighbors,
        }
    }

    /// Đặt các thanh vào `voice`. Việc bật, chọn AI và tiếng dự phòng không thuộc về model nên giữ nguyên.
    pub fn apply(self, voice: &mut AiVoice) {
        voice.speaker = self.speaker;
        voice.pitch = self.pitch;
        voice.formant = self.formant;
        voice.intonation = self.intonation;
        voice.neighbors = self.neighbors;
    }

    /// Model không có giọng mang số này thì lấy giọng đầu tiên của nó.
    pub fn fit(&mut self, voices: &[Voice]) {
        if let Some(first) = voices.first()
            && !voices.iter().any(|v| v.index == self.speaker)
        {
            self.speaker = first.index;
        }
    }

    fn sanitize(&mut self) {
        let mut voice = AiVoice::default();
        self.apply(&mut voice);
        voice.sanitize();
        *self = Self::of(&voice);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceModel {
    /// Từ 1 trở lên, không dùng lại khi còn profile nhắc tới nó.
    pub id: u32,
    pub dir: String,
    /// Tên người dùng đặt. Rỗng: dùng tên mà model tự ghi.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub favorite: bool,
    /// Nguồn và giấy phép do người dùng ghi. Rỗng: chưa rõ.
    #[serde(default)]
    pub source: String,
    /// Dung lượng mô tả và trọng số ở lần kiểm tra gần nhất, để nhận ra đúng model đó khi nó đổi chỗ. 0: chưa biết.
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub voice: ModelVoice,
}

impl VoiceModel {
    pub fn new(id: u32, dir: &str) -> Self {
        Self {
            id,
            dir: dir.trim().into(),
            name: String::new(),
            favorite: false,
            source: String::new(),
            bytes: 0,
            voice: ModelVoice::default(),
        }
    }

    /// Tên để hiện ra; `own` là tên model tự ghi, khi đã đọc được.
    pub fn title(&self, own: Option<&str>) -> String {
        let folder = || self.dir.trim_end_matches(['\\', '/']).rsplit(['\\', '/']);
        let own = own.filter(|name| !name.is_empty());
        match (&*self.name, own) {
            ("", Some(own)) => own.into(),
            ("", None) => folder().next().unwrap_or_default().into(),
            (name, _) => name.into(),
        }
    }

    pub fn source(&self) -> &str {
        if self.source.is_empty() {
            unknown_source()
        } else {
            &self.source
        }
    }

    pub fn sanitize(&mut self) {
        self.dir = self.dir.trim().into();
        self.name = clean(&self.name, MAX_NAME);
        self.source = clean(&self.source, MAX_SOURCE);
        self.voice.sanitize();
    }
}

pub fn unknown_source() -> &'static str {
    t!("chưa rõ — chỉ dùng cá nhân", "unknown — personal use only")
}

/// Một dòng chữ người dùng gõ: gộp khoảng trắng, bỏ ký tự điều khiển, cắt ngắn.
fn clean(text: &str, max: usize) -> String {
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    let kept: String = words.join(" ").chars().take(max).collect();
    kept.trim_end().into()
}

/// Dạng để so hai đường dẫn bằng chữ: hoa thường, kiểu gạch chéo và gạch chéo cuối không tính.
fn key(dir: &str) -> String {
    let dir = dir.trim().replace('/', "\\").to_lowercase();
    let dir = dir.strip_prefix(r"\\?\").unwrap_or(&dir);
    dir.trim_end_matches('\\').into()
}

pub fn same_dir(a: &str, b: &str) -> bool {
    key(a) == key(b)
}

/// Phần sau ký tự ổ đĩa.
fn without_drive(key: &str) -> &str {
    key.split_once(':').map_or(key, |(_, rest)| rest)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Library {
    pub models: Vec<VoiceModel>,
}

impl Library {
    pub fn find(&self, id: u32) -> Option<&VoiceModel> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn find_mut(&mut self, id: u32) -> Option<&mut VoiceModel> {
        self.models.iter_mut().find(|m| m.id == id)
    }

    pub fn at_dir(&self, dir: &str) -> Option<&VoiceModel> {
        let wanted = key(dir);
        self.models.iter().find(|m| key(&m.dir) == wanted)
    }

    /// Như `at_dir`, nhưng cũng nhận model cùng đường dẫn ở ổ khác: bản chụp cũ có thể ghi ổ đĩa trước khi dời.
    pub fn at_place(&self, dir: &str) -> Option<&VoiceModel> {
        let wanted = key(dir);
        let moved = |m: &&VoiceModel| without_drive(&key(&m.dir)) == without_drive(&wanted);
        self.at_dir(dir).or_else(|| self.models.iter().find(moved))
    }

    /// Thêm model ở `dir`. `mentioned`: id mà các profile đang nhắc tới; id mới phải khác mọi số đó, để một profile cũ
    /// không bỗng trỏ sang model khác.
    pub fn add(
        &mut self,
        dir: &str,
        mentioned: impl Iterator<Item = u32>,
    ) -> Result<&mut VoiceModel, Text> {
        if self.models.len() >= MAX_MODELS {
            return Err(text!(
                "Thư viện đã đủ {MAX_MODELS} model",
                "The library already has {MAX_MODELS} models"
            ));
        }
        let ids = self.models.iter().map(|m| m.id).chain(mentioned);
        let id = ids.max().unwrap_or(0) + 1;
        self.models.push(VoiceModel::new(id, dir));
        Ok(self.models.last_mut().expect("vừa thêm"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_compared_the_way_windows_does() {
        for same in [
            r"D:\Model\JVS",
            r"d:\model\jvs\",
            "D:/Model/jvs",
            r"\\?\D:\Model\JVS",
            r"  D:\Model\JVS ",
        ] {
            assert!(same_dir(same, r"D:\Model\JVS"), "{same}");
        }
        assert!(!same_dir(r"E:\Model\JVS", r"D:\Model\JVS"));
        assert!(!same_dir(r"D:\Model\JVS2", r"D:\Model\JVS"));

        let mut library = Library::default();
        library.add(r"D:\Model\JVS", [].into_iter()).unwrap();
        assert!(library.at_dir(r"E:\Model\JVS").is_none());
        assert!(library.at_place(r"E:\model\jvs").is_some());
        assert!(library.at_place(r"E:\jvs").is_none());
        assert!(library.at_place("").is_none());
    }

    #[test]
    fn ids_never_collide_with_a_model_some_profile_remembers() {
        let mut library = Library::default();
        assert_eq!(library.add(r"D:\a", [].into_iter()).unwrap().id, 1);
        assert_eq!(library.add(r"D:\b", [1, 7].into_iter()).unwrap().id, 8);
        library.models.clear();
        assert_eq!(library.add(r"D:\c", [8, 1].into_iter()).unwrap().id, 9);
        while library.models.len() < MAX_MODELS {
            library.add(r"D:\d", [].into_iter()).unwrap();
        }
        assert!(library.add(r"D:\e", [].into_iter()).is_err());
    }

    #[test]
    fn names_and_notes_have_safe_fallbacks() {
        let mut model = VoiceModel::new(1, r"D:\Giọng\jvs-corpus\");
        assert_eq!(model.title(None), "jvs-corpus");
        assert_eq!(model.title(Some("")), "jvs-corpus");
        assert_eq!(model.title(Some("JVS corpus")), "JVS corpus");
        assert_eq!(model.source(), "chưa rõ — chỉ dùng cá nhân");
        model.name = "  Giọng\n\u{7}  trong trẻo  ".into();
        model.source = "x".repeat(1000);
        model.voice.pitch = f32::NAN;
        model.voice.neighbors = 200;
        model.sanitize();
        assert_eq!(model.title(Some("JVS corpus")), "Giọng trong trẻo");
        assert_eq!(model.source().len(), MAX_SOURCE);
        assert_eq!((model.voice.pitch, model.voice.neighbors), (0.0, 8));
    }

    #[test]
    fn a_voice_missing_from_the_model_becomes_its_first() {
        let voice = |index| Voice {
            index,
            name: String::new(),
            pitch: None,
        };
        let mut mine = ModelVoice::default();
        mine.fit(&[]);
        assert_eq!(mine.speaker, 1, "chưa đọc được model thì giữ nguyên");
        mine.fit(&[voice(0), voice(1)]);
        assert_eq!(mine.speaker, 1);
        mine.fit(&[voice(4), voice(9)]);
        assert_eq!(mine.speaker, 4);
    }
}
