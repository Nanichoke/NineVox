//! Giọng nữ AI (thử nghiệm): NineVox nối với một engine chạy ở tiến trình riêng, `ninevox-beatrice.exe`.
//!
//! ```text
//! NineVox                                         ninevox-beatrice.exe
//! luồng capture: `dsp::ai`  <-- bộ nhớ chung -->  luồng tiếng: `engine::Engine`
//! luồng `ninevox-ai`: `host` <-- pipe JSON ---->  luồng điều khiển: `sidecar`
//! ```
//!
//! * `ipc`: kênh tiếng, có giới hạn, không bên nào chờ bên nào.
//! * `host`: mở, theo dõi, khởi động lại và đóng sidecar; chỉ chạy trong NineVox.
//! * `sidecar`, `engine`, `vst3`: chỉ chạy trong sidecar. Thư viện và model của bên thứ ba chỉ được nạp ở đó.
//! * `model`: kiểm tra hai thư mục người dùng chọn. Chỉ đọc danh mục và phần mô tả, không đọc trọng số.
//! * `library`: danh sách model đã thêm, mỗi model giữ các thanh riêng. Chỉ có đường dẫn, không có bản sao nào.
//! * `scout`: ở luồng nền, kiểm tra cả danh sách và tìm lại thư mục đã đổi chỗ.
//!
//! NineVox không kèm engine hay model nào. Engine hiện hỗ trợ là bản VST3 chính thức của Project Beatrice mà người dùng
//! tự tải, gọi qua giao diện VST3 công khai. `beatrice.lib` không được dùng.

pub mod engine;
pub mod host;
pub mod ipc;
pub mod library;
pub mod link;
pub mod model;
pub mod scout;
pub mod sidecar;
pub mod vst3;

use serde::{Deserialize, Serialize};

use crate::i18n::{Text, text};

/// Tên file của sidecar, nằm cạnh `ninevox.exe`.
pub const SIDECAR_EXE: &str = "ninevox-beatrice.exe";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineChoice {
    /// Beatrice VST3 trong thư mục người dùng chọn.
    #[default]
    Beatrice,
    /// Trả lại đúng tiếng đã nhận, để thử đường truyền và fallback khi chưa có engine. Không đổi giọng.
    Passthrough,
}

/// Engine và model trên máy này. Giống thiết bị: không nằm trong profile, không đi theo file xuất ra.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSetup {
    pub engine: EngineChoice,
    /// Thư mục chứa Beatrice VST3.
    pub engine_dir: String,
    /// Thư mục của model đang chọn trong `library::Library`.
    pub model_dir: String,
}

impl AiSetup {
    /// Thứ còn thiếu trong hai thư mục, nếu có. Chỉ xem danh mục và phần mô tả, không nạp gì.
    pub fn problem(&self) -> Option<Problem> {
        match self.engine {
            EngineChoice::Passthrough => None,
            EngineChoice::Beatrice => model::find_plugin(&self.engine_dir)
                .err()
                .or_else(|| model::read_model(&self.model_dir).err()),
        }
    }
}

/// Vì sao giọng AI không chạy. Không bao giờ mang đường dẫn, nên đưa vào log và báo cáo được. Các lỗi về thứ còn thiếu
/// đứng trước; xem `is_setup`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    EngineNotChosen,
    ModelNotChosen,
    FolderNotLocal,
    EngineFolderMissing,
    ModelFolderMissing,
    LeavesFolder,
    PluginMissing,
    PluginAmbiguous,
    PluginTooBig,
    ModelAmbiguous,
    ModelIncomplete,
    ModelTooBig,
    ModelUnreadable,
    PluginNotLoadable,
    NotBeatrice,
    PluginRefused,
    NoSound,
    LatencyTooHigh,
    SidecarMissing,
    SidecarNotStarted,
    SidecarMismatch,
    LoadTimeout,
    Crashed,
    Hung,
    TooSlow,
}

impl Problem {
    /// Chưa đủ thứ để chạy, khác với đã chạy mà hỏng.
    pub fn is_setup(self) -> bool {
        self <= Self::ModelUnreadable
    }

    /// Người dùng chưa chọn gì, khác với đã chọn mà thiếu hay hỏng file.
    pub fn is_choice(self) -> bool {
        matches!(self, Self::EngineNotChosen | Self::ModelNotChosen)
    }

    pub fn text(self) -> Text {
        match self {
            Self::EngineNotChosen => text!(
                "Chưa chọn thư mục engine Beatrice VST3",
                "No Beatrice VST3 engine folder chosen"
            ),
            Self::ModelNotChosen => text!(
                "Chưa chọn model trong Thư viện giọng",
                "No model chosen in the Voice library"
            ),
            Self::FolderNotLocal => text!(
                "Thư mục phải nằm trên ổ đĩa của máy này, không phải đường dẫn mạng hay tương đối",
                "The folder must be on a drive of this PC, not a network or relative path"
            ),
            Self::EngineFolderMissing => text!(
                "Không mở được thư mục engine",
                "The engine folder could not be opened"
            ),
            Self::ModelFolderMissing => text!(
                "Không mở được thư mục model",
                "The model folder could not be opened"
            ),
            Self::LeavesFolder => text!(
                "Có file trỏ ra ngoài thư mục đã chọn nên NineVox không dùng",
                "A file points outside the chosen folder, so NineVox will not use it"
            ),
            Self::PluginMissing => text!(
                "Thư mục engine không có file .vst3 cho Windows 64-bit",
                "The engine folder has no .vst3 file for 64-bit Windows"
            ),
            Self::PluginAmbiguous => text!(
                "Thư mục engine có nhiều file .vst3; hãy chọn đúng thư mục của Beatrice",
                "The engine folder has several .vst3 files; choose the Beatrice folder itself"
            ),
            Self::PluginTooBig => text!(
                "File engine lớn bất thường nên NineVox không nạp",
                "The engine file is unusually large, so NineVox will not load it"
            ),
            Self::ModelAmbiguous => text!(
                "Thư mục model cần đúng một file .toml",
                "The model folder needs exactly one .toml file"
            ),
            Self::ModelIncomplete => text!(
                "Model thiếu file .bin hoặc có file rỗng",
                "The model is missing a .bin file or has an empty one"
            ),
            Self::ModelTooBig => text!(
                "File model lớn bất thường nên NineVox không nạp",
                "A model file is unusually large, so NineVox will not load it"
            ),
            Self::ModelUnreadable => text!(
                "File mô tả của model không đọc được",
                "The model description could not be read"
            ),
            Self::PluginNotLoadable => text!(
                "Windows không nạp được file engine",
                "Windows could not load the engine file"
            ),
            Self::NotBeatrice => text!(
                "File .vst3 này không phải Beatrice; NineVox không chạy plugin khác",
                "This .vst3 file is not Beatrice; NineVox does not run other plugins"
            ),
            Self::PluginRefused => text!(
                "Engine từ chối cấu hình 48 kHz mono",
                "The engine refused 48 kHz mono"
            ),
            Self::NoSound => text!(
                "Engine không ra tiếng: model có thể hỏng hoặc không hợp phiên bản engine",
                "The engine gives no sound: the model may be broken or not match the engine version"
            ),
            Self::LatencyTooHigh => text!(
                "Engine báo độ trễ cao hơn mức NineVox nhận",
                "The engine reports more latency than NineVox accepts"
            ),
            Self::SidecarMissing => text!(
                "Không thấy {SIDECAR_EXE} cạnh NineVox",
                "{SIDECAR_EXE} is not next to NineVox"
            ),
            Self::SidecarNotStarted => text!(
                "Windows không mở được {SIDECAR_EXE}",
                "Windows could not start {SIDECAR_EXE}"
            ),
            Self::SidecarMismatch => text!(
                "{SIDECAR_EXE} khác phiên bản với NineVox",
                "{SIDECAR_EXE} is a different version from NineVox"
            ),
            Self::LoadTimeout => text!("Engine nạp quá lâu", "The engine took too long to load"),
            Self::Crashed => text!(
                "Tiến trình AI dừng bất ngờ",
                "The AI process stopped unexpectedly"
            ),
            Self::Hung => text!("Tiến trình AI bị treo", "The AI process stopped responding"),
            Self::TooSlow => text!(
                "Engine không theo kịp thời gian thật trên máy này",
                "The engine cannot keep up with real time on this PC"
            ),
        }
    }
}
