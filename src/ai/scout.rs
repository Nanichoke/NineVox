//! Kiểm tra engine và mọi model trong thư viện, và tìm lại thư mục đã đổi chỗ. Chạy ở luồng nền riêng, không đụng tới giao
//! diện hay đường tiếng.
//!
//! Chỉ xem đúng vài chỗ, không bao giờ quét ổ đĩa:
//!
//! * cùng đường dẫn đó trên các ổ cố định khác (`E:\Model\jvs` thành `D:\Model\jvs`);
//! * phần đuôi của đường dẫn đó, tính từ thư mục NineVox và từ thư mục cha của nó.
//!
//! Chỉ tự đổi đường dẫn khi có đúng một nơi dùng được và cấu trúc khớp rõ ràng. Còn lại chỉ gợi ý, người dùng tự chọn.

use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::WindowsProgramming::DRIVE_FIXED;
use windows::core::HSTRING;

use super::Problem;
use super::library::same_dir;
use super::model::{ModelInfo, PluginFile, find_plugin, read_model};
use crate::config::app_dir;

/// Tìm lâu hơn mức này thì dừng, và những gì đã thấy chỉ là gợi ý.
const LIMIT: Duration = Duration::from_secs(3);
/// Giới hạn khi cộng dung lượng một thư mục. Vượt quá thì đó không phải thư mục engine hay model.
const MAX_DEPTH: usize = 4;
const MAX_FILES: usize = 2000;

/// Những nơi được phép tìm.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Places {
    /// Gốc của các ổ cố định, như `D:\`.
    pub drives: Vec<PathBuf>,
    /// Thư mục NineVox và cha của nó.
    pub near: Vec<PathBuf>,
}

impl Places {
    pub fn here() -> Self {
        let home = app_dir();
        Self {
            drives: fixed_drives(),
            near: home.ancestors().take(2).map(Path::to_path_buf).collect(),
        }
    }
}

/// Ổ mạng, USB và ổ quang không tính: chạm vào chúng có thể treo lâu, và thứ nằm ở đó hay biến mất.
fn fixed_drives() -> Vec<PathBuf> {
    // SAFETY: hai lệnh chỉ hỏi Windows; chuỗi gốc ổ đĩa sống suốt lệnh gọi.
    let present = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|n| present & (1 << n) != 0)
        .map(|n| format!("{}:\\", char::from(b'A' + n)))
        .filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root.as_str())) } == DRIVE_FIXED)
        .map(PathBuf::from)
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub engine_dir: String,
    /// Id, thư mục, và dung lượng đã biết (0: chưa biết) của từng model.
    pub models: Vec<(u32, String, u64)>,
}

/// Kết quả kiểm tra một thư mục.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder<T> {
    /// Thư mục đã kiểm tra.
    pub dir: String,
    pub found: Result<T, Problem>,
    /// Dung lượng của cả thư mục, nếu đo được.
    pub bytes: Option<u64>,
    /// Khi `dir` không mở được: những nơi khác đang có đúng thứ đó.
    pub candidates: Vec<String>,
    /// Nơi duy nhất và chắc chắn; `None` thì để người dùng chọn.
    pub moved: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub engine: Option<Folder<PluginFile>>,
    pub models: Vec<(u32, Folder<ModelInfo>)>,
}

/// Làm `job` ở luồng nền; kết quả tới qua `Receiver`.
pub fn start(job: Job, places: Places) -> Receiver<Report> {
    let (tx, rx) = channel();
    let work = move || {
        let _ = tx.send(run(&job, &places));
    };
    // Không tạo được luồng thì đầu gửi bị bỏ, và bên nhận thấy như một lần kiểm tra không có kết quả.
    let _ = std::thread::Builder::new()
        .name("ninevox-library".into())
        .spawn(work);
    rx
}

pub fn run(job: &Job, places: &Places) -> Report {
    let mut search = Search {
        places,
        taken: Vec::new(),
        deadline: Instant::now() + LIMIT,
    };
    let engine = (!job.engine_dir.trim().is_empty()).then(|| {
        let missing = Problem::EngineFolderMissing;
        search.check(&job.engine_dir, missing, find_plugin, |_| true)
    });
    search.taken = job.models.iter().map(|(_, dir, _)| &**dir).collect();
    let models = job.models.iter().map(|(id, dir, bytes)| {
        let same = |info: &ModelInfo| *bytes == 0 || info.bytes == *bytes;
        let missing = Problem::ModelFolderMissing;
        (*id, search.check(dir, missing, read_model, same))
    });
    let models = models.collect();
    Report { engine, models }
}

struct Search<'a> {
    places: &'a Places,
    /// Thư mục đã thuộc về một mục trong thư viện, nên không phải chỗ mới của mục khác.
    taken: Vec<&'a str>,
    deadline: Instant,
}

impl Search<'_> {
    /// Kiểm tra `dir`; không mở được thì tìm chỗ mới. `same`: thứ tìm thấy đúng là thứ đang thiếu.
    fn check<T>(
        &self,
        dir: &str,
        missing: Problem,
        read: impl Fn(&str) -> Result<T, Problem>,
        same: impl Fn(&T) -> bool,
    ) -> Folder<T> {
        let found = read(dir);
        let is_missing = found.as_ref().err() == Some(&missing);
        let mut folder = Folder {
            dir: dir.into(),
            bytes: found
                .as_ref()
                .ok()
                .and_then(|_| folder_bytes(Path::new(dir))),
            found,
            candidates: Vec::new(),
            moved: None,
        };
        // Thư mục còn đó mà thiếu file hay hỏng thì phải sửa tại chỗ, không âm thầm chuyển sang bản khác.
        if !is_missing {
            return folder;
        }
        let mut seen: Vec<PathBuf> = Vec::new();
        let mut sure = true;
        for (new, clear) in candidates(dir, self.places) {
            if Instant::now() > self.deadline {
                sure = false;
                break;
            }
            let text = new.to_string_lossy();
            if self.taken.iter().any(|dir| same_dir(dir, &text)) {
                continue;
            }
            let Ok(what) = read(&text) else {
                continue;
            };
            // Hai đường dẫn tới cùng một thư mục chỉ là một nơi.
            let real = fs::canonicalize(&new).unwrap_or_else(|_| new.clone());
            if seen.contains(&real) {
                continue;
            }
            seen.push(real);
            sure &= clear && same(&what);
            folder.candidates.push(text.into_owned());
        }
        if let [only] = &folder.candidates[..]
            && sure
        {
            folder.moved = Some(only.clone());
        }
        folder
    }
}

/// Những đường dẫn đáng thử, kèm việc cấu trúc có khớp rõ ràng không. Nơi khớp nhiều hơn đứng trước.
fn candidates(dir: &str, places: &Places) -> Vec<(PathBuf, bool)> {
    let path = Path::new(dir.trim());
    let mut parts = Vec::new();
    let mut drive = None;
    for part in path.components() {
        match part {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    drive = Some(letter.to_ascii_uppercase());
                }
                _ => return Vec::new(),
            },
            Component::RootDir => {}
            Component::Normal(name) => parts.push(name),
            // Đường dẫn có `..` thì không ghép vào đâu cả.
            Component::CurDir | Component::ParentDir => return Vec::new(),
        }
    }
    let Some(drive) = drive.filter(|_| path.is_absolute() && !parts.is_empty()) else {
        return Vec::new();
    };
    let own = format!("{}:\\", char::from(drive));
    let join = |base: &Path, skip: usize| base.join(parts[skip..].iter().collect::<PathBuf>());
    let others = places.drives.iter().filter(|d| **d != Path::new(&own));
    let mut found: Vec<_> = others.map(|drive| (join(drive, 0), true)).collect();
    for base in &places.near {
        // Chỉ trùng mỗi tên thư mục cuối thì chưa đủ chắc.
        let tails = (0..parts.len()).map(|skip| (join(base, skip), parts.len() - skip > 1));
        found.extend(tails);
    }
    found
}

/// Tổng dung lượng file trong thư mục, không đi theo liên kết. `None` khi thư mục quá lớn hoặc không đọc hết được.
fn folder_bytes(dir: &Path) -> Option<u64> {
    fn add(dir: &Path, depth: usize, files: &mut usize, total: &mut u64) -> Option<()> {
        for entry in fs::read_dir(dir).ok()? {
            let entry = entry.ok()?;
            *files += 1;
            if *files > MAX_FILES || depth > MAX_DEPTH {
                return None;
            }
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                add(&entry.path(), depth + 1, files, total)?;
            } else if kind.is_file() {
                *total += entry.metadata().ok()?.len();
            }
        }
        Some(())
    }
    let mut total = 0;
    add(dir, 0, &mut 0, &mut total)?;
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::super::model::fixtures;
    use super::*;
    use crate::test_util::TempDir;

    /// Ổ `E:` giả đã biến mất. Tên thư mục không thể có thật, nên kết quả không phụ thuộc máy đang chạy test.
    const OLD: &str = r"E:\ninevox-test-khong-co-that\model\jvs";
    const TAIL: &str = r"ninevox-test-khong-co-that\model\jvs";

    fn places(drives: &[&Path], near: &[&Path]) -> Places {
        let own = |list: &[&Path]| list.iter().map(|p| p.to_path_buf()).collect();
        Places {
            drives: own(drives),
            near: own(near),
        }
    }

    fn find(bytes: u64, places: &Places) -> Folder<ModelInfo> {
        let job = Job {
            models: vec![(3, OLD.into(), bytes)],
            ..Default::default()
        };
        let mut report = run(&job, places);
        assert_eq!(
            report.engine, None,
            "chưa chọn engine thì không có gì để kiểm tra"
        );
        let (id, folder) = report.models.remove(0);
        assert_eq!((id, &*folder.dir), (3, OLD));
        assert_eq!(folder.found, Err(Problem::ModelFolderMissing));
        folder
    }

    fn text(path: &Path) -> String {
        path.to_str().unwrap().into()
    }

    #[test]
    fn a_model_that_changed_drives_is_found_again() {
        let dir = TempDir::new("scout-drive");
        let (d, f) = (dir.0.join("D"), dir.0.join("F"));
        std::fs::create_dir_all(&f).unwrap();
        fixtures::model(&d.join(TAIL));
        let bytes = read_model(&text(&d.join(TAIL))).unwrap().bytes;
        let places = places(&[&d, &f], &[]);
        for known in [0, bytes] {
            let folder = find(known, &places);
            assert_eq!(folder.moved, Some(text(&d.join(TAIL))));
        }
        // Cùng đường dẫn nhưng dung lượng khác: có thể là model khác, để người dùng quyết định.
        let folder = find(bytes + 1, &places);
        assert_eq!((folder.moved, folder.candidates.len()), (None, 1));
    }

    #[test]
    fn several_matches_are_only_suggested() {
        let dir = TempDir::new("scout-nhieu");
        let (d, f) = (dir.0.join("D"), dir.0.join("F"));
        for drive in [&d, &f] {
            fixtures::model(&drive.join(TAIL));
        }
        let folder = find(0, &places(&[&d, &f], &[]));
        assert_eq!(folder.moved, None);
        assert_eq!(
            folder.candidates,
            [text(&d.join(TAIL)), text(&f.join(TAIL))]
        );
    }

    #[test]
    fn folders_near_ninevox_need_a_clear_match() {
        let dir = TempDir::new("scout-gan");
        let home = dir.0.join("NineVox");
        std::fs::create_dir_all(&home).unwrap();
        let near = places(&[], &[&home, &dir.0]);
        assert_eq!(find(0, &near).candidates, [""; 0]);

        // Chỉ trùng tên cuối: gợi ý.
        let alone = dir.0.join("jvs");
        fixtures::model(&alone);
        let folder = find(0, &near);
        assert_eq!(
            (folder.moved, folder.candidates),
            (None, vec![text(&alone)])
        );
        std::fs::remove_dir_all(&alone).unwrap();

        // Trùng cả thư mục cha: đủ chắc.
        let clear = dir.0.join(r"model\jvs");
        fixtures::model(&clear);
        let folder = find(0, &near);
        assert_eq!(folder.moved, Some(text(&clear)));
    }

    /// Tới cùng một thư mục bằng hai đường thì vẫn là một nơi.
    #[test]
    fn one_folder_reached_twice_is_still_one_place() {
        let dir = TempDir::new("scout-hai-duong");
        let d = dir.0.join("D");
        fixtures::model(&d.join(TAIL));
        let folder = find(0, &places(&[&d], &[&d]));
        assert_eq!(folder.moved, Some(text(&d.join(TAIL))));
    }

    #[test]
    fn broken_or_odd_folders_are_never_used_as_the_new_place() {
        let dir = TempDir::new("scout-hong");
        let d = dir.0.join("D");
        fixtures::model(&d.join(TAIL));
        std::fs::write(d.join(TAIL).join("waveform_generator.bin"), "").unwrap();
        let places = places(&[&d], &[&d]);
        assert_eq!(find(0, &places).candidates, [""; 0], "thiếu trọng số");

        for odd in [
            r"\\may-khac\chia-se\model\jvs",
            r"E:\a\..\model\jvs",
            r"..\model\jvs",
            r"E:\",
            "",
        ] {
            assert_eq!(candidates(odd, &places), [], "{odd}");
        }
        // Còn thư mục nhưng thiếu file thì báo đúng lỗi, không tìm bản khác.
        let here = text(&d.join(TAIL));
        let job = Job {
            models: vec![(1, here, 0)],
            ..Default::default()
        };
        let folder = &run(&job, &places).models[0].1;
        assert_eq!(folder.found, Err(Problem::ModelIncomplete));
        assert!(folder.candidates.is_empty() && folder.moved.is_none());
    }

    #[test]
    fn a_place_owned_by_another_model_is_not_taken() {
        let dir = TempDir::new("scout-da-co");
        let d = dir.0.join("D");
        let there = fixtures::model(&d.join(TAIL));
        let job = Job {
            models: vec![(1, OLD.into(), 0), (2, there, 0)],
            ..Default::default()
        };
        let report = run(&job, &places(&[&d], &[]));
        assert!(report.models[0].1.candidates.is_empty());
        assert!(report.models[1].1.found.is_ok());
    }

    #[test]
    fn engines_move_too_and_folders_are_measured() {
        let dir = TempDir::new("scout-engine");
        let d = dir.0.join("D");
        let old = r"E:\ninevox-test-khong-co-that\engine";
        let new = fixtures::plugin(&d.join(r"ninevox-test-khong-co-that\engine"));
        std::fs::write(Path::new(&new).join("readme.txt"), [0; 100]).unwrap();
        let places = places(&[&d], &[]);
        let look = |engine_dir: &str| {
            let job = Job {
                engine_dir: engine_dir.into(),
                ..Default::default()
            };
            run(&job, &places).engine.unwrap()
        };
        let folder = look(old);
        assert_eq!(folder.found, Err(Problem::EngineFolderMissing));
        assert_eq!((folder.moved, folder.bytes), (Some(new.clone()), None));
        let folder = look(&new);
        assert_eq!(folder.found.unwrap().bytes, 2);
        assert_eq!((folder.moved, folder.bytes), (None, Some(102)));
    }

    #[test]
    fn this_pc_has_a_fixed_drive() {
        let drives = fixed_drives();
        assert!(!drives.is_empty() && drives.iter().all(|d| d.is_absolute()));
    }

    /// Hết giờ giữa chừng: chưa xem hết thì không được coi là "chỉ có một nơi".
    #[test]
    fn a_search_cut_short_never_moves_anything() {
        let dir = TempDir::new("scout-het-gio");
        let d = dir.0.join("D");
        fixtures::model(&d.join(TAIL));
        let places = places(&[&d], &[]);
        let search = Search {
            places: &places,
            taken: Vec::new(),
            deadline: Instant::now() - Duration::from_millis(1),
        };
        let missing = Problem::ModelFolderMissing;
        let folder = search.check(OLD, missing, read_model, |_| true);
        assert_eq!((folder.moved, folder.candidates.len()), (None, 0));
    }
}
