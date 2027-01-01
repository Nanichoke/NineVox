//! Kiểm tra hai thư mục người dùng chọn: engine VST3 và model. Chỉ liệt kê file và đọc phần mô tả của model.

use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

use super::Problem;

/// Beatrice VST3 khoảng 10-20 MB. Mức chặn đủ rộng cho bản sau mà vẫn không nạp nhầm file khổng lồ.
const MAX_PLUGIN: u64 = 512 << 20;
/// Mỗi file trọng số; model JVS lớn nhất là 23 MB.
const MAX_WEIGHTS: u64 = 1 << 30;
const MAX_TOML: u64 = 4 << 20;
/// Thư mục có quá nhiều mục thì không phải thư mục engine/model; dừng sớm để không quét cả ổ đĩa.
const MAX_ENTRIES: usize = 500;
/// Beatrice có tối đa 256 giọng trong một model.
pub const MAX_VOICES: usize = 256;
const MAX_NAME: usize = 60;

/// Trọng số mà mọi model Beatrice 2 đều có. Bản `2.0.0-rc.0` còn thêm `embedding_setter.bin`.
const WEIGHTS: [&str; 4] = [
    "phone_extractor.bin",
    "pitch_estimator.bin",
    "speaker_embeddings.bin",
    "waveform_generator.bin",
];

#[derive(Clone, Debug, PartialEq)]
pub struct PluginFile {
    /// File DLL thật, trong bundle nếu là bundle.
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Voice {
    pub index: u8,
    pub name: String,
    /// Cao độ trung bình của giọng theo số nốt MIDI, như model ghi.
    pub pitch: Option<f32>,
}

impl Voice {
    pub fn hertz(&self) -> Option<f32> {
        self.pitch.map(|p| 440.0 * ((p - 69.0) / 12.0).exp2())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    /// File .toml; engine tự tìm các file .bin cạnh nó.
    pub path: PathBuf,
    pub name: String,
    pub version: String,
    pub voices: Vec<Voice>,
    /// Tổng dung lượng của mô tả và trọng số.
    pub bytes: u64,
}

/// Thư mục trên ổ đĩa của máy, ở dạng đã giải hết liên kết. Đường dẫn mạng bị từ chối trước khi chạm tới, vì chỉ mở nó
/// cũng đủ để Windows gửi thông tin đăng nhập sang máy khác.
fn local_folder(dir: &str, missing: Problem) -> Result<PathBuf, Problem> {
    let path = Path::new(dir.trim());
    let on_disk = |path: &Path| {
        matches!(
            path.components().next(),
            Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        )
    };
    if !on_disk(path) || !path.is_absolute() {
        return Err(Problem::FolderNotLocal);
    }
    let real = fs::canonicalize(path).map_err(|_| missing)?;
    if !on_disk(&real) {
        return Err(Problem::FolderNotLocal);
    }
    if real.is_dir() {
        Ok(real)
    } else {
        Err(missing)
    }
}

/// `path` sau khi giải liên kết, miễn là vẫn nằm trong `root`.
fn inside(root: &Path, path: &Path) -> Result<PathBuf, Problem> {
    let real = fs::canonicalize(path).map_err(|_| Problem::LeavesFolder)?;
    if real.starts_with(root) {
        Ok(real)
    } else {
        Err(Problem::LeavesFolder)
    }
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(wanted))
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let read = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<PathBuf> = read.take(MAX_ENTRIES).map(|e| e.path()).collect();
    found.sort();
    found
}

/// Bỏ tiền tố `\\?\` mà `canonicalize` thêm vào; nhiều plugin không hiểu nó.
pub fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// DLL trong một mục `.vst3`: chính nó nếu là file, hoặc file cho Windows 64-bit trong bundle.
fn plugin_binary(root: &Path, item: &Path) -> Result<Option<PathBuf>, Problem> {
    let item = inside(root, item)?;
    if item.is_file() {
        return Ok(Some(item));
    }
    let platform = item.join("Contents").join("x86_64-win");
    let mut found = entries(&platform);
    found.retain(|p| has_extension(p, "vst3") && p.is_file());
    match &found[..] {
        [] => Ok(None),
        [one] => inside(root, one).map(Some),
        _ => Err(Problem::PluginAmbiguous),
    }
}

/// Tìm đúng một VST3 trong thư mục: chính nó là bundle, nằm ngay trong đó, hoặc sâu thêm một tầng như khi giải nén zip.
pub fn find_plugin(dir: &str) -> Result<PluginFile, Problem> {
    if dir.trim().is_empty() {
        return Err(Problem::EngineNotChosen);
    }
    let root = local_folder(dir, Problem::EngineFolderMissing)?;
    let mut items = Vec::new();
    if has_extension(&root, "vst3") {
        items.push(root.clone());
    } else {
        let children = entries(&root);
        items.extend(
            children
                .iter()
                .filter(|p| has_extension(p, "vst3"))
                .cloned(),
        );
        if items.is_empty() {
            let folders = children.iter().filter(|p| p.is_dir());
            items = folders
                .flat_map(|p| entries(p))
                .filter(|p| has_extension(p, "vst3"))
                .collect();
        }
    }
    let mut found = Vec::new();
    for item in items {
        found.extend(plugin_binary(&root, &item)?);
    }
    let path = match found.len() {
        0 => return Err(Problem::PluginMissing),
        1 => found.remove(0),
        _ => return Err(Problem::PluginAmbiguous),
    };
    let bytes = fs::metadata(&path).map_or(0, |m| m.len());
    match bytes {
        0 => Err(Problem::PluginMissing),
        1..=MAX_PLUGIN => Ok(PluginFile {
            path: plain(&path),
            bytes,
        }),
        _ => Err(Problem::PluginTooBig),
    }
}

/// Kiểm tra model: đúng một file mô tả, đủ file trọng số, không file nào rỗng, quá lớn hay trỏ ra ngoài thư mục.
pub fn read_model(dir: &str) -> Result<ModelInfo, Problem> {
    if dir.trim().is_empty() {
        return Err(Problem::ModelNotChosen);
    }
    let root = local_folder(dir, Problem::ModelFolderMissing)?;
    let mut descriptions = entries(&root);
    descriptions.retain(|p| has_extension(p, "toml") && p.is_file());
    let [description] = &descriptions[..] else {
        return Err(Problem::ModelAmbiguous);
    };
    let path = inside(&root, description)?;
    let size = |path: &Path| fs::metadata(path).map(|m| m.len()).ok();
    let mut bytes = size(&path).ok_or(Problem::ModelUnreadable)?;
    if bytes > MAX_TOML {
        return Err(Problem::ModelTooBig);
    }
    let text = fs::read_to_string(&path).map_err(|_| Problem::ModelUnreadable)?;
    let Description {
        name,
        version,
        voices,
    } = Description::parse(&text).ok_or(Problem::ModelUnreadable)?;
    let extra = (version == "2.0.0-rc.0").then_some("embedding_setter.bin");
    for weights in WEIGHTS.into_iter().chain(extra) {
        let file = root.join(weights);
        if !file.is_file() {
            return Err(Problem::ModelIncomplete);
        }
        match size(&inside(&root, &file)?) {
            None | Some(0) => return Err(Problem::ModelIncomplete),
            Some(n) if n > MAX_WEIGHTS => return Err(Problem::ModelTooBig),
            Some(n) => bytes += n,
        }
    }
    Ok(ModelInfo {
        path: plain(&path),
        name,
        version,
        voices,
        bytes,
    })
}

#[derive(Debug, Default, PartialEq)]
struct Description {
    name: String,
    version: String,
    voices: Vec<Voice>,
}

/// Một dòng `khóa = giá trị`; giá trị chỉ cần chuỗi một dòng và số.
fn string(value: &str) -> Option<String> {
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let mut out = String::new();
    let mut chars = value[1..].chars();
    loop {
        match chars.next()? {
            c if c == quote => break,
            '\\' if quote == '"' => match chars.next()? {
                c @ ('"' | '\\') => out.push(c),
                'n' | 't' | 'r' => out.push(' '),
                'u' => {
                    let code: String = chars.by_ref().take(4).collect();
                    out.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
                }
                _ => {}
            },
            c => out.push(c),
        }
    }
    // Tên đi thẳng lên giao diện: bỏ ký tự điều khiển và cắt ngắn.
    let clean = out.chars().filter(|c| !c.is_control()).take(MAX_NAME);
    Some(clean.collect::<String>().trim().to_owned())
}

impl Description {
    /// Phần TOML mà NineVox cần: `[model]` và `[voice.N]`. Các mục khác, nhất là đường dẫn ảnh, bị bỏ qua.
    fn parse(text: &str) -> Option<Self> {
        let mut found = Self::default();
        let mut section = "";
        // Dấu đóng của chuỗi nhiều dòng đang đọc dở.
        let mut inside: Option<&str> = None;
        for line in text.lines() {
            if let Some(end) = inside {
                if line.contains(end) {
                    inside = None;
                }
                continue;
            }
            let line = line.trim();
            if line.starts_with('[') {
                section = line.trim_start_matches('[').split(']').next()?.trim();
                if let Some(index) = section.strip_prefix("voice.")
                    && let Ok(index) = index.parse::<usize>()
                {
                    if index >= MAX_VOICES || found.voices.len() >= MAX_VOICES {
                        return None;
                    }
                    found.voices.push(Voice {
                        index: index as u8,
                        name: String::new(),
                        pitch: None,
                    });
                }
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            if let Some(quote) = [r#"""""#, "'''"].into_iter().find(|q| value.starts_with(q)) {
                if !value[3..].contains(quote) {
                    inside = Some(quote);
                }
                continue;
            }
            let voice = section
                .strip_prefix("voice.")
                .filter(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|_| found.voices.last_mut());
            match (section, key, voice) {
                ("model", "name", _) => found.name = string(value)?,
                ("model", "version", _) => found.version = string(value)?,
                (_, "name", Some(voice)) => voice.name = string(value)?,
                (_, "average_pitch", Some(voice)) => {
                    let number = value.split('#').next()?.trim().parse::<f32>().ok()?;
                    voice.pitch = (0.0..=128.0).contains(&number).then_some(number);
                }
                _ => {}
            }
        }
        found.voices.sort_by_key(|v| v.index);
        found.voices.dedup_by_key(|v| v.index);
        for voice in &mut found.voices {
            if voice.name.is_empty() {
                voice.name = format!("#{}", voice.index);
            }
        }
        let usable =
            inside.is_none() && found.version.starts_with("2.") && !found.voices.is_empty();
        usable.then_some(found)
    }
}

/// Thư mục giả đúng cấu trúc, để test không cần Beatrice hay model thật.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub const TOML: &str = r#"
[model]
version = "2.0.0-rc.0"
name = "Model thử"
description = """
[voice.99]
name = "không phải giọng"
"""

[voice.0]
name = "một"
average_pitch = 49.875

[voice.0.portrait]
path = "..\\..\\bi-mat.png"

[voice.1]
name = "hai \"nữ\""
average_pitch = 57 # nốt MIDI
"#;

    pub fn model(dir: &Path) -> String {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("thu.toml"), TOML).unwrap();
        for name in WEIGHTS.into_iter().chain(["embedding_setter.bin"]) {
            fs::write(dir.join(name), [1; 64]).unwrap();
        }
        dir.to_str().unwrap().into()
    }

    pub fn plugin(dir: &Path) -> String {
        let platform = dir.join(r"Beatrice.vst3\Contents\x86_64-win");
        fs::create_dir_all(&platform).unwrap();
        fs::write(platform.join("Beatrice.vst3"), "MZ").unwrap();
        dir.to_str().unwrap().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;
    use std::fs::File;

    #[test]
    fn a_complete_model_lists_its_voices() {
        let dir = TempDir::new("ai-model");
        let info = read_model(&fixtures::model(&dir.0)).unwrap();
        assert_eq!((&*info.name, &*info.version), ("Model thử", "2.0.0-rc.0"));
        let voices: Vec<_> = info.voices.iter().map(|v| (v.index, &*v.name)).collect();
        assert_eq!(voices, [(0, "một"), (1, "hai \"nữ\"")]);
        assert_eq!(info.voices[1].hertz(), Some(220.0));
        assert_eq!(info.bytes, fixtures::TOML.len() as u64 + 5 * 64);
        assert!(!info.path.to_str().unwrap().starts_with(r"\\?\"));
    }

    #[test]
    fn broken_models_are_refused_with_a_reason() {
        let dir = TempDir::new("ai-model-hong");
        let path = fixtures::model(&dir.0);
        assert_eq!(read_model(""), Err(Problem::ModelNotChosen));
        assert_eq!(read_model(r"Z:\khong\co"), Err(Problem::ModelFolderMissing));

        let bin = dir.0.join("waveform_generator.bin");
        fs::write(&bin, "").unwrap();
        assert_eq!(
            read_model(&path),
            Err(Problem::ModelIncomplete),
            "file rỗng"
        );
        fs::remove_file(&bin).unwrap();
        assert_eq!(read_model(&path), Err(Problem::ModelIncomplete), "thiếu");
        // File thưa: có dung lượng trên giấy tờ nhưng không tốn đĩa.
        File::create(&bin)
            .unwrap()
            .set_len(MAX_WEIGHTS + 1)
            .unwrap();
        assert_eq!(read_model(&path), Err(Problem::ModelTooBig));
        fs::write(&bin, "x").unwrap();
        assert!(read_model(&path).is_ok());

        fs::write(dir.0.join("nua.toml"), "").unwrap();
        assert_eq!(read_model(&path), Err(Problem::ModelAmbiguous));
        fs::remove_file(dir.0.join("nua.toml")).unwrap();
        let toml = dir.0.join("thu.toml");
        for bad in [
            "",
            "không phải toml",
            "[model]\nversion = \"1.0\"\n[voice.0]\nname = \"a\"",
            "[model]\nversion = \"2.0.0\"",
            "[model]\nversion = \"2.0.0\"\n[voice.999]\nname = \"a\"",
            "[model]\nversion = \"2.0.0\"\n[voice.0]\nname = \"chưa đóng",
            "[model]\nversion = \"2.0.0\"\n[voice.0]\ndescription = \"\"\"chưa đóng",
        ] {
            fs::write(&toml, bad).unwrap();
            assert_eq!(read_model(&path), Err(Problem::ModelUnreadable), "{bad}");
        }
        fs::write(&toml, [0xff, 0xfe, 0x00]).unwrap();
        assert_eq!(
            read_model(&path),
            Err(Problem::ModelUnreadable),
            "không phải chữ"
        );
        File::create(&toml).unwrap().set_len(MAX_TOML + 1).unwrap();
        assert_eq!(read_model(&path), Err(Problem::ModelTooBig));
        fs::remove_file(&toml).unwrap();
        assert_eq!(read_model(&path), Err(Problem::ModelAmbiguous));
    }

    #[test]
    fn plugins_are_found_as_bundles_or_files() {
        let dir = TempDir::new("ai-plugin");
        assert_eq!(find_plugin(" "), Err(Problem::EngineNotChosen));
        let empty = dir.0.to_str().unwrap();
        assert_eq!(find_plugin(empty), Err(Problem::PluginMissing));

        // Bundle, ở ngay trong thư mục, trong thư mục giải nén, hoặc chính là thư mục được chọn.
        let bundle = fixtures::plugin(&dir.0.join("zip"));
        for chosen in [&*bundle, empty, &format!(r"{bundle}\Beatrice.vst3")] {
            let found = find_plugin(chosen).unwrap();
            assert!(found.path.ends_with(r"Contents\x86_64-win\Beatrice.vst3"));
            assert_eq!(found.bytes, 2);
        }
        // Bản cho hệ khác không tính.
        let mac = dir.0.join(r"mac\B.vst3\Contents\MacOS");
        fs::create_dir_all(&mac).unwrap();
        fs::write(mac.join("B"), "x").unwrap();
        let mac = dir.0.join("mac");
        assert_eq!(
            find_plugin(mac.to_str().unwrap()),
            Err(Problem::PluginMissing)
        );
        assert!(
            find_plugin(empty).is_ok(),
            "bundle hỏng không cản bundle tốt"
        );

        // File đơn.
        let single = dir.0.join("don");
        fs::create_dir_all(&single).unwrap();
        fs::write(single.join("beatrice.VST3"), "MZ").unwrap();
        assert!(find_plugin(single.to_str().unwrap()).is_ok());
        fs::write(single.join("khac.vst3"), "MZ").unwrap();
        assert_eq!(
            find_plugin(single.to_str().unwrap()),
            Err(Problem::PluginAmbiguous)
        );
        assert_eq!(find_plugin(empty), Err(Problem::PluginAmbiguous));
    }

    #[test]
    fn paths_never_leave_the_chosen_folder_or_this_pc() {
        for bad in [
            r"\\may-khac\chia-se\model",
            r"\\?\UNC\may-khac\chia-se",
            r"\\.\pipe\x",
            r"model\jvs",
            r"..\model",
            "/model",
            r"C:model",
        ] {
            assert_eq!(read_model(bad), Err(Problem::FolderNotLocal), "{bad}");
            assert_eq!(find_plugin(bad), Err(Problem::FolderNotLocal), "{bad}");
        }

        // Junction không cần quyền admin nên ai cũng đặt được vào thư mục engine.
        let dir = TempDir::new("ai-lien-ket");
        let outside = dir.0.join("ngoai");
        fixtures::plugin(&outside);
        let chosen = dir.0.join("chon");
        fs::create_dir_all(&chosen).unwrap();
        let link = chosen.join("Beatrice.vst3");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([&link, &outside.join("Beatrice.vst3")])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let result = find_plugin(chosen.to_str().unwrap());
        // Gỡ liên kết trước khi thư mục tạm bị xóa.
        fs::remove_dir(&link).unwrap();
        assert_eq!(result, Err(Problem::LeavesFolder));
    }
}
