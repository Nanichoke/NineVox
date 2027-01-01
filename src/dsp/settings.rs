//! Tham số DSP: giá trị, khoảng hợp lệ, preset, và cách chuyển sang audio thread không khóa.

use std::ops::RangeInclusive;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use serde::{Deserialize, Serialize};

use crate::i18n::{Text, t, text};

pub const BANDS: usize = 10;

/// Khoảng hợp lệ của từng tham số, dùng chung cho UI và việc kiểm tra file cấu hình.
pub mod range {
    use super::RangeInclusive;
    type R = RangeInclusive<f32>;
    pub const INPUT_GAIN: R = -12.0..=24.0;
    pub const OUTPUT_GAIN: R = -40.0..=12.0;
    pub const HIGH_PASS: R = 40.0..=150.0;
    pub const PERCENT: R = 0.0..=100.0;
    pub const TONE: R = -100.0..=100.0;
    pub const GATE_THRESHOLD: R = -80.0..=-20.0;
    pub const GATE_RANGE: R = 0.0..=40.0;
    pub const GATE_ATTACK: R = 0.5..=50.0;
    pub const GATE_HOLD: R = 0.0..=1000.0;
    pub const GATE_RELEASE: R = 20.0..=1000.0;
    pub const FREQ: R = 20.0..=20_000.0;
    pub const GAIN: R = -18.0..=18.0;
    pub const Q: R = 0.1..=10.0;
    pub const COMP_THRESHOLD: R = -60.0..=0.0;
    pub const COMP_RATIO: R = 1.0..=10.0;
    pub const COMP_ATTACK: R = 0.5..=100.0;
    pub const COMP_RELEASE: R = 20.0..=1000.0;
    pub const COMP_KNEE: R = 0.0..=24.0;
    pub const COMP_MAKEUP: R = 0.0..=12.0;
    pub const CEILING: R = -12.0..=-0.3;
    pub const LIMIT_RELEASE: R = 20.0..=500.0;
    /// Trên 100 là khoảng mở rộng: giao diện ghi rõ là dễ méo dấu và ù.
    pub const VOICE_DEPTH: R = 0.0..=150.0;
    /// Bán cung. Trên 9 là khoảng mở rộng.
    pub const VOICE_PITCH: R = 0.0..=12.0;
    /// Ba khoảng của engine AI, theo tham số mà Beatrice công bố.
    pub const AI_PITCH: R = -24.0..=24.0;
    pub const AI_FORMANT: R = -2.0..=2.0;
    pub const AI_INTONATION: R = -1.0..=3.0;
    pub const AI_NEIGHBORS: std::ops::RangeInclusive<u8> = 0..=8;
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HighPass {
    pub enabled: bool,
    pub freq: f32,
}

impl Default for HighPass {
    fn default() -> Self {
        Self {
            enabled: true,
            freq: 70.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Denoise {
    pub enabled: bool,
    /// 0–100%. Phần còn lại là tiếng gốc đã căn trễ, nên nền luôn giảm tối đa có giới hạn.
    pub amount: f32,
}

impl Denoise {
    /// Tên và mức khử của từng nút chọn nhanh.
    pub fn presets() -> [(&'static str, f32); 3] {
        [
            (t!("Nhẹ", "Light"), 50.0),
            (t!("Cân bằng", "Balanced"), 75.0),
            (t!("Mạnh", "Strong"), 100.0),
        ]
    }
}

impl Default for Denoise {
    fn default() -> Self {
        Self {
            enabled: true,
            amount: 75.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub enabled: bool,
    pub threshold_db: f32,
    /// Mức giảm tối đa khi đóng.
    pub range_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
    /// Cho RNNoise mở gate khi nhận ra giọng nói, kể cả khi giọng nhỏ hơn ngưỡng.
    pub use_vad: bool,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold_db: -50.0,
            range_db: 10.0,
            attack_ms: 3.0,
            hold_ms: 200.0,
            release_ms: 250.0,
            use_vad: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    Peaking,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
}

impl BandKind {
    pub const ALL: [Self; 5] = [
        Self::Peaking,
        Self::LowShelf,
        Self::HighShelf,
        Self::HighPass,
        Self::LowPass,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Peaking => "Peaking",
            Self::LowShelf => "Low shelf",
            Self::HighShelf => "High shelf",
            Self::HighPass => "High-pass",
            Self::LowPass => "Low-pass",
        }
    }
    pub fn has_gain(self) -> bool {
        !matches!(self, Self::HighPass | Self::LowPass)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub enabled: bool,
    pub kind: BandKind,
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Band {
    const fn new(enabled: bool, kind: BandKind, freq: f32, gain_db: f32, q: f32) -> Self {
        Self {
            enabled,
            kind,
            freq,
            gain_db,
            q,
        }
    }
}

/// Mười band phẳng, trải đều dải nghe. Bật sẵn để kéo được ngay.
pub const FLAT_BANDS: [Band; BANDS] = {
    use BandKind::{HighShelf, LowShelf, Peaking};
    [
        Band::new(true, LowShelf, 80.0, 0.0, 0.7),
        Band::new(true, Peaking, 160.0, 0.0, 1.0),
        Band::new(true, Peaking, 320.0, 0.0, 1.0),
        Band::new(true, Peaking, 640.0, 0.0, 1.0),
        Band::new(true, Peaking, 1250.0, 0.0, 1.0),
        Band::new(true, Peaking, 2500.0, 0.0, 1.0),
        Band::new(true, Peaking, 4000.0, 0.0, 1.0),
        Band::new(true, Peaking, 6300.0, 0.0, 1.0),
        Band::new(true, Peaking, 9000.0, 0.0, 1.0),
        Band::new(true, HighShelf, 12_000.0, 0.0, 0.7),
    ]
};

/// Các thanh chỉnh đơn giản. `rumble` và `hiss` chỉ giảm (0–100), còn lại -100..100.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tone {
    pub warmth: f32,
    pub clarity: f32,
    pub presence: f32,
    pub air: f32,
    pub rumble: f32,
    pub hiss: f32,
}

/// Gain của band khi thanh ở mức 100, dB. Ở giữa thì tỉ lệ thuận: với trần 8 dB, kéo 25, 50 và 100 điểm
/// cho 2, 4 và 8 dB, nên không cần thêm đường cong nào.
impl Tone {
    pub const WARMTH_DB: f32 = 8.0;
    pub const CLARITY_DB: f32 = 8.0;
    /// 350 Hz đi ngược chiều Độ rõ, để lời rõ lên mà không đục.
    pub const CLARITY_LOW_DB: f32 = -4.0;
    pub const PRESENCE_DB: f32 = 8.0;
    pub const AIR_DB: f32 = 8.0;
    pub const RUMBLE_DB: f32 = -12.0;
    pub const HISS_DB: f32 = -8.0;

    /// Gain ứng với thanh ở mức `value`, dB.
    pub fn gain_db(ceiling: f32, value: f32) -> f32 {
        ceiling * 0.01 * value
    }

    /// Ánh xạ cố định sang PEQ. Ba band cuối luôn tắt.
    pub fn bands(&self) -> [Band; BANDS] {
        use BandKind::{HighShelf, LowShelf, Peaking};
        let mut b = FLAT_BANDS;
        let db = Self::gain_db;
        let (rumble, warmth) = (
            db(Self::RUMBLE_DB, self.rumble),
            db(Self::WARMTH_DB, self.warmth),
        );
        let low = db(Self::CLARITY_LOW_DB, self.clarity);
        let clarity = db(Self::CLARITY_DB, self.clarity);
        let presence = db(Self::PRESENCE_DB, self.presence);
        let (hiss, air) = (db(Self::HISS_DB, self.hiss), db(Self::AIR_DB, self.air));
        b[0] = Band::new(true, LowShelf, 100.0, rumble, 0.7);
        b[1] = Band::new(true, Peaking, 200.0, warmth, 0.7);
        b[2] = Band::new(true, Peaking, 350.0, low, 1.0);
        b[3] = Band::new(true, Peaking, 2500.0, clarity, 0.8);
        b[4] = Band::new(true, Peaking, 4500.0, presence, 0.9);
        b[5] = Band::new(true, Peaking, 7200.0, hiss, 2.0);
        b[6] = Band::new(true, HighShelf, 10_000.0, air, 0.7);
        for band in &mut b[7..] {
            band.enabled = false;
        }
        b
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqPreset {
    Natural,
    Clear,
    Warm,
    Bright,
    Podcast,
    Gaming,
    /// PEQ chỉnh tay; các thanh đơn giản không có tác dụng.
    Custom,
}

impl EqPreset {
    pub const ALL: [Self; 7] = [
        Self::Natural,
        Self::Clear,
        Self::Warm,
        Self::Bright,
        Self::Podcast,
        Self::Gaming,
        Self::Custom,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Natural => t!("Tự nhiên", "Natural"),
            Self::Clear => t!("Rõ lời", "Clear"),
            Self::Warm => t!("Ấm", "Warm"),
            Self::Bright => t!("Sáng", "Bright"),
            Self::Podcast => "Podcast",
            Self::Gaming => "Gaming",
            Self::Custom => "Custom",
        }
    }
    pub fn tone(self) -> Tone {
        let [rumble, warmth, clarity, presence, air, hiss] = match self {
            Self::Natural | Self::Custom => [0.0; 6],
            Self::Clear => [42.0, -25.0, 50.0, 31.0, 12.0, 0.0],
            Self::Warm => [0.0, 56.0, 12.0, -19.0, 0.0, 0.0],
            Self::Bright => [0.0, -19.0, 31.0, 50.0, 62.0, 31.0],
            Self::Podcast => [42.0, 38.0, 44.0, 38.0, 25.0, 38.0],
            Self::Gaming => [67.0, -50.0, 62.0, 62.0, 0.0, 25.0],
        };
        Tone {
            warmth,
            clarity,
            presence,
            air,
            rumble,
            hiss,
        }
    }

    /// Giá trị của preset tới bản 0.3.1, chỉ để nhận ra chúng trong cấu hình cũ.
    pub(crate) fn tone_until_0_3_1(self) -> Tone {
        let [rumble, warmth, clarity, presence, air, hiss] = match self {
            Self::Natural | Self::Custom => [0.0; 6],
            Self::Clear => [30.0, -15.0, 45.0, 25.0, 10.0, 0.0],
            Self::Warm => [0.0, 50.0, 10.0, -10.0, 0.0, 0.0],
            Self::Bright => [0.0, -10.0, 15.0, 30.0, 45.0, 20.0],
            Self::Podcast => [30.0, 30.0, 30.0, 20.0, 15.0, 25.0],
            Self::Gaming => [60.0, -35.0, 50.0, 40.0, 0.0, 15.0],
        };
        Tone {
            warmth,
            clarity,
            presence,
            air,
            rumble,
            hiss,
        }
    }
}

/// EQ hai lớp trên cùng một bộ PEQ: preset khác `Custom` thì band sinh từ `tone`, còn `Custom`
/// dùng `custom`. Nhờ vậy lớp đơn giản không bao giờ ghi đè band chỉnh tay.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eq {
    pub enabled: bool,
    pub preset: EqPreset,
    pub tone: Tone,
    pub custom: [Band; BANDS],
}

impl Default for Eq {
    fn default() -> Self {
        Self {
            enabled: true,
            preset: EqPreset::Natural,
            tone: Tone::default(),
            custom: FLAT_BANDS,
        }
    }
}

impl Eq {
    /// Band đang có hiệu lực.
    pub fn bands(&self) -> [Band; BANDS] {
        if self.preset == EqPreset::Custom {
            self.custom
        } else {
            self.tone.bands()
        }
    }

    /// Chọn preset. `Custom` lấy lại PEQ chỉnh tay gần nhất.
    pub fn select(&mut self, preset: EqPreset) {
        self.preset = preset;
        if preset != EqPreset::Custom {
            self.tone = preset.tone();
        }
    }

    /// Sửa PEQ thủ công: chuyển sang `Custom`, bắt đầu từ đúng đường EQ đang nghe.
    pub fn edit_bands(&mut self, bands: [Band; BANDS]) {
        self.preset = EqPreset::Custom;
        self.custom = bands;
    }

    /// Chuyển các thanh từ thang của bản 0.3.1 trở về trước. Gọi đúng một lần cho mỗi file cũ, sau `sanitize`;
    /// nơi gọi dựa vào version của file.
    ///
    /// Thanh còn đúng bằng preset cũ thì nhận preset mới. Thanh đã chỉnh khác thì đổi số để giữ nguyên tiếng
    /// đang nghe. Bộ `custom` không bao giờ bị đụng tới.
    pub(crate) fn upgrade_from_0_3_1(&mut self) {
        if self.tone == self.preset.tone_until_0_3_1() {
            self.tone = self.preset.tone();
            return;
        }
        let t = &mut self.tone;
        // Trần cũ của từng thanh. Giảm ù và Giảm xì không đổi thang. Mọi trần cũ đều thấp hơn trần mới nên số
        // mới luôn nằm trong khoảng.
        for (value, old, new) in [
            (&mut t.warmth, 6.0, Tone::WARMTH_DB),
            (&mut t.clarity, 4.5, Tone::CLARITY_DB),
            (&mut t.presence, 5.0, Tone::PRESENCE_DB),
            (&mut t.air, 6.0, Tone::AIR_DB),
        ] {
            // Thanh trượt chỉ giữ số nguyên: để lẻ thì vừa mở trang EQ là cấu hình đã đổi. Làm tròn lệch tối
            // đa 0,04 dB.
            *value = (*value * old / new).round();
        }
    }
}

/// Dạng JSON để chép EQ giữa các máy hoặc lưu riêng.
#[derive(Serialize, Deserialize)]
struct EqFile {
    ninevox_eq: u32,
    bands: Vec<Band>,
}

pub fn export_bands(bands: &[Band; BANDS]) -> String {
    let file = EqFile {
        ninevox_eq: 1,
        bands: bands.to_vec(),
    };
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

/// Đọc JSON từ `export_bands`. Số ngoài khoảng bị đưa về khoảng hợp lệ.
pub fn import_bands(json: &str) -> Result<[Band; BANDS], Text> {
    let file: EqFile = serde_json::from_str(json.trim())
        .map_err(|e| text!("JSON EQ không hợp lệ: {e}", "Invalid EQ JSON: {e}"))?;
    if file.ninevox_eq != 1 {
        return Err(text!(
            "EQ version {} chưa được hỗ trợ",
            "EQ version {} is not supported",
            file.ninevox_eq
        ));
    }
    let bands: [Band; BANDS] = file.bands.try_into().map_err(|b: Vec<Band>| {
        text!(
            "Cần đúng {BANDS} band, file có {}",
            "Exactly {BANDS} bands are needed; the file has {}",
            b.len()
        )
    })?;
    let mut checked = DspSettings::default();
    checked.eq.custom = bands;
    checked.sanitize();
    Ok(checked.eq.custom)
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Compressor {
    pub enabled: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
}

impl Default for Compressor {
    fn default() -> Self {
        Self {
            enabled: true,
            threshold_db: -22.0,
            ratio: 2.2,
            attack_ms: 10.0,
            release_ms: 180.0,
            knee_db: 10.0,
            makeup_db: 2.0,
        }
    }
}

/// Hướng đổi giọng bằng DSP. Giọng nữ AI nằm riêng, ở `AiVoice`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceMode {
    #[default]
    Deep,
    Female,
}

impl VoiceMode {
    pub const ALL: [Self; 2] = [Self::Deep, Self::Female];

    pub fn label(self) -> &'static str {
        match self {
            Self::Deep => t!("Giọng trầm", "Deep voice"),
            Self::Female => t!("Giọng nữ nhanh", "Fast female voice"),
        }
    }
}

/// Giọng trầm. Các thanh từ 0 tới 100; Độ trầm kéo được tới 150.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeepVoice {
    pub depth: f32,
    pub clarity: f32,
    pub chest: f32,
}

impl Default for DeepVoice {
    fn default() -> Self {
        Self::presets()[0].1
    }
}

impl DeepVoice {
    /// Quá mức này thì dấu dễ méo và tiếng dễ ù.
    pub const MODERATE_DEPTH: f32 = 100.0;

    pub fn presets() -> [(&'static str, Self); 3] {
        let of = |depth, clarity, chest| Self {
            depth,
            clarity,
            chest,
        };
        [
            (t!("Trầm tự nhiên", "Natural deep"), of(45.0, 35.0, 15.0)),
            (t!("Trầm ấm", "Warm deep"), of(60.0, 20.0, 60.0)),
            (t!("Trầm radio", "Radio deep"), of(75.0, 70.0, 40.0)),
        ]
    }

    /// Độ trầm 100 hạ cao độ 5 bán cung và formant 2,4 bán cung.
    pub fn pitch_semitones(&self) -> f32 {
        -0.05 * self.depth
    }

    pub fn formant_semitones(&self) -> f32 {
        -0.024 * self.depth
    }
}

/// Giọng nữ nhanh bằng DSP.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FemaleVoice {
    /// Bán cung.
    pub pitch: f32,
    pub formant: f32,
    pub brightness: f32,
}

impl Default for FemaleVoice {
    fn default() -> Self {
        Self::presets()[0].1
    }
}

impl FemaleVoice {
    /// Quá mức này thì dễ thành giọng sóc chuột.
    pub const MODERATE_PITCH: f32 = 9.0;

    pub fn presets() -> [(&'static str, Self); 3] {
        let of = |pitch, formant, brightness| Self {
            pitch,
            formant,
            brightness,
        };
        [
            (t!("Nữ nhẹ", "Light female"), of(5.0, 40.0, 30.0)),
            (t!("Nữ sáng", "Bright female"), of(7.0, 60.0, 55.0)),
            (t!("Anime/vui", "Anime/fun"), of(10.0, 85.0, 70.0)),
        ]
    }

    /// Độ nữ 100 nâng formant 4 bán cung.
    pub fn formant_semitones(&self) -> f32 {
        0.04 * self.formant
    }
}

/// Giọng nữ AI, chạy ở `ninevox-beatrice.exe`. Engine và model nằm ở `Config::ai` vì thuộc về máy, không thuộc về giọng.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiVoice {
    /// Chỉ `VoiceChanger` được đổi hai cờ này, để AI và DSP luôn loại trừ nhau.
    pub enabled: bool,
    /// Người dùng đang chọn giọng AI, kể cả khi đã tắt đổi giọng.
    pub chosen: bool,
    /// Số thứ tự giọng trong model.
    pub speaker: u8,
    /// Bán cung.
    pub pitch: f32,
    /// Bán cung.
    pub formant: f32,
    /// Độ lên xuống của câu: 1 là như người nói, 0 là đều đều.
    pub intonation: f32,
    /// `VQNeighborCount` của Beatrice; 0 là tắt.
    pub neighbors: u8,
    /// Khi AI không chạy được thì phát giọng DSP đang chọn ở `VoiceChanger::mode` thay vì giọng của người dùng.
    pub dsp_fallback: bool,
}

impl Default for AiVoice {
    /// Điểm khởi đầu để thử, chưa phải lựa chọn đã chốt: giọng nữ đầu tiên của model JVS, cao hơn 10 bán cung.
    fn default() -> Self {
        Self {
            enabled: false,
            chosen: false,
            speaker: 1,
            pitch: 10.0,
            formant: 0.0,
            intonation: 1.0,
            neighbors: 0,
            dsp_fallback: false,
        }
    }
}

impl AiVoice {
    pub fn sanitize(&mut self) {
        self.visit(&mut sanitize_param);
    }

    fn visit(&mut self, f: &mut impl FnMut(Param)) {
        use Param::{Count, Flag, Number};
        f(Flag(&mut self.enabled));
        f(Flag(&mut self.chosen));
        f(Count(&mut self.speaker, 0..=u8::MAX));
        f(Number(&mut self.pitch, range::AI_PITCH));
        f(Number(&mut self.formant, range::AI_FORMANT));
        f(Number(&mut self.intonation, range::AI_INTONATION));
        f(Count(&mut self.neighbors, range::AI_NEIGHBORS));
        f(Flag(&mut self.dsp_fallback));
    }
}

/// Mọi giọng chọn được, loại trừ nhau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceKind {
    Dsp(VoiceMode),
    Ai,
}

impl VoiceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dsp(mode) => mode.label(),
            Self::Ai => t!("Giọng nữ AI (thử nghiệm)", "AI female voice (experimental)"),
        }
    }
}

/// Voice changer. Mỗi hướng giữ bộ thanh riêng, nên đổi qua lại không mất chỉnh sửa. Mặc định tắt.
///
/// `enabled` là DSP, `ai.enabled` là AI; không bao giờ cùng bật, để hai bộ đổi cao độ không chồng lên một tiếng. Vì AI là
/// cờ riêng nên bản NineVox cũ đọc file này thì bỏ qua nó và để giọng gốc, thay vì gặp một hướng lạ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceChanger {
    pub enabled: bool,
    pub mode: VoiceMode,
    pub deep: DeepVoice,
    pub female: FemaleVoice,
    pub ai: AiVoice,
}

impl VoiceChanger {
    pub fn is_on(&self) -> bool {
        self.enabled || self.ai.enabled
    }

    /// Bật hoặc tắt giọng đang chọn.
    pub fn set_on(&mut self, on: bool) {
        self.enabled = on && !self.ai.chosen;
        self.ai.enabled = on && self.ai.chosen;
    }

    /// Giọng đang chọn, kể cả khi đang tắt.
    pub fn kind(&self) -> VoiceKind {
        if self.ai.chosen {
            VoiceKind::Ai
        } else {
            VoiceKind::Dsp(self.mode)
        }
    }

    /// Chọn giọng khác, vẫn bật hoặc tắt như cũ. Đang dùng một giọng DSP mà chuyển sang AI thì giọng đó thành dự phòng:
    /// AI chưa kịp nạp hay bị lỗi thì người nghe không bỗng nghe thấy giọng thật.
    pub fn choose(&mut self, kind: VoiceKind) {
        let on = self.is_on();
        self.ai.dsp_fallback |= self.enabled && kind == VoiceKind::Ai;
        self.ai.chosen = kind == VoiceKind::Ai;
        if let VoiceKind::Dsp(mode) = kind {
            self.mode = mode;
        }
        self.set_on(on);
    }

    /// File sửa tay có thể bật cả hai loại, hoặc bật loại không được chọn: giữ DSP, vì đó là thứ chạy được ngay.
    fn repair(&mut self) {
        self.ai.enabled &= !self.enabled;
        self.ai.chosen = self.ai.enabled || (self.ai.chosen && !self.enabled);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limiter {
    pub ceiling_db: f32,
    pub release_ms: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        Self {
            ceiling_db: -1.0,
            release_ms: 80.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DspSettings {
    pub input_gain_db: f32,
    pub high_pass: HighPass,
    pub denoise: Denoise,
    pub gate: Gate,
    pub voice: VoiceChanger,
    pub eq: Eq,
    pub compressor: Compressor,
    pub output_gain_db: f32,
    pub limiter: Limiter,
}

/// Khâu làm đổi tiếng của micro. Gain và limiter không tính: chúng chỉ đặt mức và giữ trần.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    HighPass,
    Denoise,
    Gate,
    Voice,
    Eq,
    Compressor,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::HighPass => t!("Giảm ù", "Rumble reduction"),
            Self::Denoise => t!("Khử noise", "Noise reduction"),
            Self::Gate => "Gate",
            Self::Voice => t!("Đổi giọng", "Voice changer"),
            Self::Eq => "EQ",
            Self::Compressor => "Compressor",
        }
    }
}

impl DspSettings {
    /// Các khâu đang thật sự đổi tiếng, theo thứ tự trong chuỗi. Khâu bật nhưng trung tính, như EQ phẳng, không tính.
    pub fn coloring(&self) -> Vec<Stage> {
        let shaped = |b: &Band| b.enabled && (!b.kind.has_gain() || b.gain_db != 0.0);
        let (denoise, gate, c) = (&self.denoise, &self.gate, &self.compressor);
        [
            (Stage::HighPass, self.high_pass.enabled),
            (Stage::Denoise, denoise.enabled && denoise.amount > 0.0),
            (Stage::Gate, gate.enabled && gate.range_db > 0.0),
            (Stage::Voice, self.voice.is_on()),
            (
                Stage::Eq,
                self.eq.enabled && self.eq.bands().iter().any(shaped),
            ),
            (
                Stage::Compressor,
                c.enabled && (c.ratio > 1.0 || c.makeup_db != 0.0),
            ),
        ]
        .into_iter()
        .filter_map(|(stage, on)| on.then_some(stage))
        .collect()
    }
}

/// Một tham số kèm khoảng hợp lệ. Danh sách tham số chỉ khai báo một chỗ, ở `visit`.
enum Param<'a> {
    Number(&'a mut f32, RangeInclusive<f32>),
    Count(&'a mut u8, RangeInclusive<u8>),
    Flag(&'a mut bool),
    Kind(&'a mut BandKind),
    Preset(&'a mut EqPreset),
    Voice(&'a mut VoiceMode),
}

/// NaN/Inf thành số hợp lệ gần 0 nhất.
fn sanitize_param(p: Param) {
    match p {
        Param::Number(v, range) => {
            let finite = if v.is_finite() { *v } else { 0.0 };
            *v = finite.clamp(*range.start(), *range.end());
        }
        Param::Count(v, range) => *v = (*v).clamp(*range.start(), *range.end()),
        _ => {}
    }
}

impl DspSettings {
    fn visit(&mut self, f: &mut impl FnMut(Param)) {
        use Param::{Flag, Kind, Number, Preset, Voice};
        f(Number(&mut self.input_gain_db, range::INPUT_GAIN));
        f(Number(&mut self.output_gain_db, range::OUTPUT_GAIN));
        f(Flag(&mut self.high_pass.enabled));
        f(Number(&mut self.high_pass.freq, range::HIGH_PASS));
        f(Flag(&mut self.denoise.enabled));
        f(Number(&mut self.denoise.amount, range::PERCENT));
        let g = &mut self.gate;
        f(Flag(&mut g.enabled));
        f(Flag(&mut g.use_vad));
        f(Number(&mut g.threshold_db, range::GATE_THRESHOLD));
        f(Number(&mut g.range_db, range::GATE_RANGE));
        f(Number(&mut g.attack_ms, range::GATE_ATTACK));
        f(Number(&mut g.hold_ms, range::GATE_HOLD));
        f(Number(&mut g.release_ms, range::GATE_RELEASE));
        f(Flag(&mut self.eq.enabled));
        f(Preset(&mut self.eq.preset));
        let t = &mut self.eq.tone;
        for v in [&mut t.warmth, &mut t.clarity, &mut t.presence, &mut t.air] {
            f(Number(v, range::TONE));
        }
        f(Number(&mut t.rumble, range::PERCENT));
        f(Number(&mut t.hiss, range::PERCENT));
        for b in &mut self.eq.custom {
            f(Flag(&mut b.enabled));
            f(Kind(&mut b.kind));
            f(Number(&mut b.freq, range::FREQ));
            f(Number(&mut b.gain_db, range::GAIN));
            f(Number(&mut b.q, range::Q));
        }
        let c = &mut self.compressor;
        f(Flag(&mut c.enabled));
        f(Number(&mut c.threshold_db, range::COMP_THRESHOLD));
        f(Number(&mut c.ratio, range::COMP_RATIO));
        f(Number(&mut c.attack_ms, range::COMP_ATTACK));
        f(Number(&mut c.release_ms, range::COMP_RELEASE));
        f(Number(&mut c.knee_db, range::COMP_KNEE));
        f(Number(&mut c.makeup_db, range::COMP_MAKEUP));
        f(Number(&mut self.limiter.ceiling_db, range::CEILING));
        f(Number(&mut self.limiter.release_ms, range::LIMIT_RELEASE));
        let v = &mut self.voice;
        f(Flag(&mut v.enabled));
        f(Voice(&mut v.mode));
        f(Number(&mut v.deep.depth, range::VOICE_DEPTH));
        f(Number(&mut v.deep.clarity, range::PERCENT));
        f(Number(&mut v.deep.chest, range::PERCENT));
        f(Number(&mut v.female.pitch, range::VOICE_PITCH));
        f(Number(&mut v.female.formant, range::PERCENT));
        f(Number(&mut v.female.brightness, range::PERCENT));
        v.ai.visit(f);
    }

    /// Đưa mọi số về khoảng hợp lệ, và chỉ để một loại đổi giọng được bật.
    pub fn sanitize(&mut self) {
        self.visit(&mut sanitize_param);
        self.voice.repair();
    }
}

const WORDS: usize = 104;

/// Truyền `DspSettings` từ UI sang các audio thread bằng seqlock trên atomic. Bên đọc không bao
/// giờ chờ: gặp lúc đang ghi dở thì giữ bản cũ, khung sau đọc lại.
pub struct ParamCell {
    /// Lẻ khi đang ghi.
    seq: AtomicU32,
    words: [AtomicU32; WORDS],
    /// Chỉ bên ghi dùng.
    writer: Mutex<()>,
}

impl ParamCell {
    pub fn new(settings: &DspSettings) -> Self {
        let cell = Self {
            seq: AtomicU32::new(0),
            words: [const { AtomicU32::new(0) }; WORDS],
            writer: Mutex::new(()),
        };
        cell.store(settings);
        cell
    }

    /// Gọi từ UI, không gọi từ audio thread.
    pub fn store(&self, settings: &DspSettings) {
        let _guard = self.writer.lock().unwrap();
        let mut s = *settings;
        s.sanitize();
        let seq = self.seq.load(Ordering::Relaxed);
        self.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        let mut i = 0;
        s.visit(&mut |p| {
            let word = match p {
                Param::Number(v, _) => v.to_bits(),
                Param::Count(v, _) => u32::from(*v),
                Param::Flag(v) => u32::from(*v),
                Param::Kind(v) => *v as u32,
                Param::Preset(v) => *v as u32,
                Param::Voice(v) => *v as u32,
            };
            self.words[i].store(word, Ordering::Relaxed);
            i += 1;
        });
        self.seq.store(seq.wrapping_add(2), Ordering::Release);
    }

    /// Cập nhật `into` nếu có bản mới hơn `reader`. Không khóa, không chờ.
    pub fn load(&self, reader: &mut ParamReader, into: &mut DspSettings) -> bool {
        let seq = self.seq.load(Ordering::Acquire);
        if reader.0 == Some(seq) || seq % 2 == 1 {
            return false;
        }
        let mut fresh = *into;
        let mut i = 0;
        fresh.visit(&mut |p| {
            let word = self.words[i].load(Ordering::Relaxed);
            i += 1;
            match p {
                Param::Number(v, _) => *v = f32::from_bits(word),
                Param::Count(v, _) => *v = word as u8,
                Param::Flag(v) => *v = word != 0,
                Param::Kind(v) => *v = BandKind::ALL[word as usize % BandKind::ALL.len()],
                Param::Preset(v) => *v = EqPreset::ALL[word as usize % EqPreset::ALL.len()],
                Param::Voice(v) => *v = VoiceMode::ALL[word as usize % VoiceMode::ALL.len()],
            }
        });
        fence(Ordering::Acquire);
        if self.seq.load(Ordering::Relaxed) != seq {
            return false;
        }
        *into = fresh;
        reader.0 = Some(seq);
        true
    }
}

/// Bản tham số mới nhất mà một luồng đã đọc.
#[derive(Default)]
pub struct ParamReader(Option<u32>);

#[cfg(test)]
mod tests {
    use super::super::filter::total_response_db;
    use super::*;

    /// Đặt mọi tham số về một giá trị khác mặc định, phụ thuộc `k`.
    fn varied(k: u32) -> DspSettings {
        let mut s = DspSettings::default();
        let mut i = k;
        s.visit(&mut |p| {
            i += 1;
            let t = (i * 37 % 101) as f32 / 100.0;
            match p {
                Param::Number(v, r) => *v = r.start() + (r.end() - r.start()) * t,
                Param::Count(v, r) => *v = r.start() + ((r.end() - r.start()) as f32 * t) as u8,
                Param::Flag(v) => *v = i.is_multiple_of(2),
                Param::Kind(v) => *v = BandKind::ALL[i as usize % 5],
                Param::Preset(v) => *v = EqPreset::ALL[i as usize % 7],
                Param::Voice(v) => *v = VoiceMode::ALL[i as usize % 2],
            }
        });
        s.voice.repair();
        s
    }

    #[test]
    fn only_one_kind_of_voice_is_ever_on() {
        use VoiceKind::{Ai, Dsp};
        let mut v = VoiceChanger::default();
        assert!(!v.is_on());
        for on in [false, true] {
            v.set_on(on);
            for kind in [
                Ai,
                Dsp(VoiceMode::Female),
                Ai,
                Dsp(VoiceMode::Deep),
                Dsp(VoiceMode::Female),
            ] {
                v.choose(kind);
                assert_eq!((v.kind(), v.is_on()), (kind, on));
                assert_eq!(v.ai.enabled, on && kind == Ai);
                assert_eq!(v.enabled, on && kind != Ai);
            }
        }
        v.choose(Ai);
        assert_eq!(v.mode, VoiceMode::Female, "vẫn nhớ hướng DSP");
        v.set_on(false);
        v.set_on(true);
        assert!(v.ai.enabled, "tắt rồi bật lại vẫn là AI");

        // File sửa tay.
        for (enabled, ai, chosen, kind) in [
            (true, true, true, Dsp(VoiceMode::Deep)),
            (true, false, true, Dsp(VoiceMode::Deep)),
            (false, true, false, Ai),
            (false, false, true, Ai),
        ] {
            let mut s = DspSettings::default();
            (s.voice.enabled, s.voice.ai.enabled, s.voice.ai.chosen) = (enabled, ai, chosen);
            s.voice.ai.neighbors = 200;
            s.sanitize();
            assert_eq!(s.voice.kind(), kind);
            assert_eq!(s.voice.is_on(), enabled || ai);
            assert!(!(s.voice.enabled && s.voice.ai.enabled));
            assert_eq!(s.voice.ai.neighbors, 8);
        }
    }

    /// Chuyển từ giọng DSP đang dùng sang AI: giọng DSP đó thành dự phòng. Chỉ xem thử lúc đang tắt thì không.
    #[test]
    fn the_voice_in_use_becomes_the_fallback() {
        let mut v = VoiceChanger::default();
        v.choose(VoiceKind::Ai);
        assert!(!v.ai.dsp_fallback);
        v.choose(VoiceKind::Dsp(VoiceMode::Female));
        v.set_on(true);
        v.choose(VoiceKind::Ai);
        assert!(v.ai.dsp_fallback && v.mode == VoiceMode::Female);
    }

    #[test]
    fn every_parameter_reaches_the_audio_thread() {
        let cell = ParamCell::new(&DspSettings::default());
        let (mut reader, mut s) = (ParamReader::default(), DspSettings::default());
        assert!(cell.load(&mut reader, &mut s));
        assert!(
            !cell.load(&mut reader, &mut s),
            "không đổi thì không đọc lại"
        );
        for k in 0..5 {
            cell.store(&varied(k));
            assert!(cell.load(&mut reader, &mut s));
            assert_eq!(s, varied(k));
        }
        // JSON phải mang đủ mọi trường mà `visit` biết.
        let json = serde_json::to_string(&varied(3)).unwrap();
        assert_eq!(
            serde_json::from_str::<DspSettings>(&json).unwrap(),
            varied(3)
        );
    }

    #[test]
    fn readers_never_see_a_half_written_set() {
        let cell = ParamCell::new(&varied(0));
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for k in 0..20_000 {
                    cell.store(&varied(k % 2));
                }
                stop.store(true, Ordering::Relaxed);
            });
            let (mut reader, mut s) = (ParamReader::default(), varied(0));
            while !stop.load(Ordering::Relaxed) {
                cell.load(&mut reader, &mut s);
                assert!(s == varied(0) || s == varied(1));
            }
        });
    }

    #[test]
    fn sanitize_clamps_and_removes_non_finite_values() {
        let mut s = DspSettings {
            input_gain_db: f32::NAN,
            output_gain_db: 99.0,
            ..Default::default()
        };
        s.gate.attack_ms = f32::INFINITY;
        s.eq.custom[3].freq = -5.0;
        s.eq.custom[3].q = 0.0;
        s.compressor.ratio = 0.0;
        s.sanitize();
        assert_eq!(s.input_gain_db, 0.0);
        assert_eq!(s.output_gain_db, 12.0);
        assert_eq!(s.gate.attack_ms, 0.5);
        assert_eq!((s.eq.custom[3].freq, s.eq.custom[3].q), (20.0, 0.1));
        assert_eq!(s.compressor.ratio, 1.0);
        let mut d = DspSettings::default();
        d.sanitize();
        assert_eq!(d, DspSettings::default(), "mặc định phải nằm trong khoảng");
    }

    #[test]
    fn eq_json_round_trips_and_rejects_bad_input() {
        let bands = EqPreset::Gaming.tone().bands();
        assert_eq!(import_bands(&export_bands(&bands)), Ok(bands));
        let loud = export_bands(&bands).replacen("\"q\": 0.7", "\"q\": 500", 1);
        assert_eq!(import_bands(&loud).unwrap()[0].q, 10.0);
        for bad in [
            "",
            "{}",
            r#"{"ninevox_eq":2,"bands":[]}"#,
            r#"{"ninevox_eq":1,"bands":[]}"#,
        ] {
            assert!(import_bands(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn simple_layer_never_overwrites_custom_bands() {
        let mut eq = Eq::default();
        eq.select(EqPreset::Podcast);
        assert_eq!(eq.bands(), EqPreset::Podcast.tone().bands());
        let mut bands = eq.bands();
        bands[4].gain_db = 7.0;
        eq.edit_bands(bands);
        assert_eq!(eq.preset, EqPreset::Custom);
        assert_eq!(eq.bands(), bands);
        // Thử preset và thanh đơn giản, rồi quay lại Custom: band chỉnh tay còn nguyên.
        eq.select(EqPreset::Bright);
        eq.tone.air = -80.0;
        assert_ne!(eq.bands(), bands);
        eq.select(EqPreset::Custom);
        assert_eq!(eq.bands(), bands);
    }

    /// Gain của bảy band do thanh đơn giản điều khiển, theo thứ tự tần số.
    fn gains(tone: &Tone) -> [f32; 7] {
        let bands = tone.bands();
        assert!(bands[7..].iter().all(|b| !b.enabled));
        std::array::from_fn(|i| bands[i].gain_db)
    }

    /// Mapping của bản 0.3.1, chép nguyên để so đường EQ trước và sau khi nâng cấp.
    fn bands_until_0_3_1(tone: &Tone) -> [Band; BANDS] {
        let mut b = tone.bands();
        let gains = [
            -12.0 * tone.rumble,
            6.0 * tone.warmth,
            -2.5 * tone.clarity,
            4.5 * tone.clarity,
            5.0 * tone.presence,
            -8.0 * tone.hiss,
            6.0 * tone.air,
        ];
        for (band, gain) in b.iter_mut().zip(gains) {
            band.gain_db = gain * 0.01;
        }
        b
    }

    fn sweep() -> impl Iterator<Item = f64> {
        (0..200).map(|i| 20.0 * 1000f64.powf(f64::from(i) / 199.0))
    }

    #[test]
    fn every_slider_gives_the_documented_gain() {
        type Set = fn(&mut Tone, f32);
        // (thanh, band chính, gain ở 100 điểm, có chiều âm không)
        let sliders: [(Set, usize, f32, bool); 6] = [
            (|t, v| t.warmth = v, 1, 8.0, true),
            (|t, v| t.clarity = v, 3, 8.0, true),
            (|t, v| t.presence = v, 4, 8.0, true),
            (|t, v| t.air = v, 6, 8.0, true),
            (|t, v| t.rumble = v, 0, -12.0, false),
            (|t, v| t.hiss = v, 5, -8.0, false),
        ];
        for (set, main, full, both_ways) in sliders {
            let mut previous = None;
            for value in [-100.0, -50.0, -25.0, 0.0, 25.0, 50.0, 100.0] {
                if value < 0.0 && !both_ways {
                    continue;
                }
                let mut tone = Tone::default();
                set(&mut tone, value);
                let all = gains(&tone);
                let expected = full * value / 100.0;
                assert!((all[main] - expected).abs() < 1e-4, "{main}: {all:?}");
                // Chỉ Độ rõ kéo thêm một band, là 350 Hz ngược chiều.
                for (i, gain) in all.into_iter().enumerate() {
                    let side = if main == 3 && i == 2 {
                        -value * 0.04
                    } else {
                        0.0
                    };
                    assert!(i == main || (gain - side).abs() < 1e-4, "{i}: {all:?}");
                    assert!(gain.is_finite() && range::GAIN.contains(&gain));
                }
                // Đơn điệu: kéo thêm thì luôn mạnh thêm, về đúng một chiều.
                if let Some(previous) = previous.replace(all[main]) {
                    assert!((all[main] - previous) * full > 0.0, "{main} tại {value}");
                }
            }
        }
        // Mức mong muốn của các thanh hai chiều: 25 nhận ra được, 50 khác rõ, 100 mạnh.
        for ceiling in [
            Tone::WARMTH_DB,
            Tone::CLARITY_DB,
            Tone::PRESENCE_DB,
            Tone::AIR_DB,
        ] {
            assert!((1.5..=2.5).contains(&Tone::gain_db(ceiling, 25.0)));
            assert!((3.0..=4.5).contains(&Tone::gain_db(ceiling, 50.0)));
            assert!((7.0..=9.0).contains(&Tone::gain_db(ceiling, 100.0)));
        }
    }

    #[test]
    fn presets_hit_their_target_gains() {
        // 100 Hz, 200, 350, 2.5k, 4.5k, 7.2k, 10k. `None`: không đặt mục tiêu, chỉ là band đi kèm Độ rõ.
        let targets = [
            (EqPreset::Natural, [Some(0.0); 7]),
            (
                EqPreset::Clear,
                [-5.0, -2.0, -1.5, 4.0, 2.5, 0.0, 1.0].map(Some),
            ),
            (
                EqPreset::Warm,
                [
                    Some(0.0),
                    Some(4.5),
                    None,
                    Some(1.0),
                    Some(-1.5),
                    Some(0.0),
                    Some(0.0),
                ],
            ),
            (
                EqPreset::Bright,
                [
                    Some(0.0),
                    Some(-1.5),
                    None,
                    Some(2.5),
                    Some(4.0),
                    Some(-2.5),
                    Some(5.0),
                ],
            ),
            (
                EqPreset::Podcast,
                [
                    Some(-5.0),
                    Some(3.0),
                    None,
                    Some(3.5),
                    Some(3.0),
                    Some(-3.0),
                    Some(2.0),
                ],
            ),
            (
                EqPreset::Gaming,
                [
                    Some(-8.0),
                    Some(-4.0),
                    None,
                    Some(5.0),
                    Some(5.0),
                    Some(-2.0),
                    Some(0.0),
                ],
            ),
        ];
        for (preset, target) in targets {
            let real = gains(&preset.tone());
            for (i, (real, target)) in real.into_iter().zip(target).enumerate() {
                // 350 Hz luôn bằng nửa Độ rõ nên Rõ lời lệch 0,5 dB; band khác chỉ lệch do làm tròn.
                let limit = if i == 2 { 0.51 } else { 0.1 };
                let near = target.is_none_or(|t| (real - t).abs() < limit);
                assert!(near, "{preset:?} band {i}: {real} so với {target:?}");
            }
        }
    }

    /// Đổi preset phải nghe ra. Trong dải giọng nói, mọi preset cách Tự nhiên trên 4 dB; hai preset bất kỳ cách nhau
    /// trên 2,5 dB và luôn xa hơn bản 0.3.1. Gần nhau nhất là Rõ lời với Gaming và Rõ lời với Sáng.
    #[test]
    fn presets_differ_clearly_from_each_other() {
        let distance = |a: [Band; BANDS], b: [Band; BANDS]| {
            sweep()
                .filter(|f| (100.0..8000.0).contains(f))
                .map(|f| (total_response_db(&a, f) - total_response_db(&b, f)).abs())
                .fold(0.0, f64::max)
        };
        let simple = &EqPreset::ALL[..6];
        for (i, a) in simple.iter().enumerate() {
            for b in &simple[i + 1..] {
                let new = distance(a.tone().bands(), b.tone().bands());
                let old = |p: &EqPreset| bands_until_0_3_1(&p.tone_until_0_3_1());
                let least = if i == 0 { 4.0 } else { 2.5 };
                assert!(new > least, "{a:?} và {b:?} chỉ khác {new:.1} dB");
                assert!(new > distance(old(a), old(b)), "{a:?} và {b:?}");
            }
        }
    }

    #[test]
    fn upgrade_moves_untouched_presets_to_the_new_ones() {
        for preset in EqPreset::ALL {
            let mut eq = Eq {
                preset,
                tone: preset.tone_until_0_3_1(),
                ..Default::default()
            };
            eq.upgrade_from_0_3_1();
            assert_eq!((eq.preset, eq.tone), (preset, preset.tone()));
        }
        // Số trùng một preset khác nhưng nằm dưới tên Natural là do người dùng tự kéo: giữ tiếng.
        let mut eq = Eq {
            tone: EqPreset::Clear.tone_until_0_3_1(),
            ..Default::default()
        };
        eq.upgrade_from_0_3_1();
        assert_eq!(eq.preset, EqPreset::Natural);
        assert_ne!(eq.tone, EqPreset::Clear.tone());
        assert!((gains(&eq.tone)[3] - 2.025).abs() < 0.05);
    }

    #[test]
    fn upgrade_keeps_the_sound_of_edited_sliders() {
        let steps = [-100.0, -78.0, -33.0, -5.0, 0.0, 1.0, 45.0, 100.0];
        let mut worst = 0.0f64;
        for (i, warmth) in steps.into_iter().enumerate() {
            for (k, clarity) in steps.into_iter().enumerate() {
                let old = Tone {
                    warmth,
                    clarity,
                    presence: steps[(i + 2 * k) % 8],
                    air: steps[(3 * i + k) % 8],
                    rumble: steps[(i + k) % 8].abs(),
                    hiss: steps[(i + 5 * k) % 8].abs(),
                };
                for preset in &EqPreset::ALL[..6] {
                    let mut eq = Eq {
                        preset: *preset,
                        tone: old,
                        ..Default::default()
                    };
                    eq.upgrade_from_0_3_1();
                    assert_eq!(eq.preset, *preset, "tên preset giữ nguyên");
                    let mut s = DspSettings {
                        eq,
                        ..Default::default()
                    };
                    s.sanitize();
                    assert_eq!(s.eq, eq, "luôn nằm trong khoảng");
                    // Thanh trượt làm tròn về số nguyên ngay khi vẽ; số lẻ sẽ tự đổi cấu hình.
                    assert_eq!(eq.tone.clarity, eq.tone.clarity.round());
                    let (before, after) = (bands_until_0_3_1(&old), eq.tone.bands());
                    for f in sweep() {
                        let change = total_response_db(&after, f) - total_response_db(&before, f);
                        worst = worst.max(change.abs());
                    }
                }
            }
        }
        println!("nâng cấp làm đường EQ lệch nhiều nhất {worst:.3} dB");
        assert!(worst < 0.3, "{worst}");
    }

    #[test]
    fn upgrade_never_touches_the_manual_peq() {
        let mut custom = FLAT_BANDS;
        for (band, (freq, gain_db)) in
            custom
                .iter_mut()
                .zip([(200.0, -12.0), (2500.0, 12.0), (4500.0, 12.0)])
        {
            (band.freq, band.gain_db, band.enabled) = (freq, gain_db, freq > 200.0);
        }
        for preset in EqPreset::ALL {
            let mut eq = Eq {
                preset,
                tone: EqPreset::Warm.tone_until_0_3_1(),
                custom,
                enabled: false,
            };
            eq.upgrade_from_0_3_1();
            assert_eq!((eq.custom, eq.enabled), (custom, false));
            eq.select(EqPreset::Custom);
            assert_eq!(eq.bands(), custom);
        }
    }

    /// Vào Nâng cao từ một preset: sửa một band thì các band khác vẫn đúng đường EQ đang nghe.
    #[test]
    fn advanced_starts_from_the_curve_being_heard() {
        for preset in &EqPreset::ALL[..6] {
            let mut eq = Eq::default();
            eq.select(*preset);
            let heard = eq.bands();
            eq.edit_bands(heard);
            assert_eq!(eq.preset, EqPreset::Custom);
            assert_eq!(eq.bands(), heard, "{preset:?}");
            assert_eq!(import_bands(&export_bands(&heard)), Ok(heard));
        }
    }
}
