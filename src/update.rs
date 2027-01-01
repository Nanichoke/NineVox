//! Kiểm tra bản mới trên GitHub Releases và, khi người dùng bấm xác nhận, tải file về. Không bao giờ tự tải hay tự cài.
//!
//! Mọi việc chờ mạng chạy ở luồng riêng; `Updates` chỉ nhận kết quả trong `poll`. Không dùng địa chỉ nào do máy chủ trả
//! về: trang và file luôn nằm trong [`REPOSITORY`], ghép từ tên đã được kiểm tra.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::logging::log;
use crate::platform::hash::Sha256;
use crate::platform::http::{Failure, Web};

/// Kho GitHub phát hành NineVox, dạng `chủ/kho`. Đổi nơi phát hành thì chỉ sửa dòng này.
pub const REPOSITORY: &str = "Nanichoke/NineVox";
const API: &str = "https://api.github.com/repos/";
const SITE: &str = "https://github.com/";

/// App tự kiểm tra nhiều nhất một lần trong bấy lâu, giây, tính cả lần không tới được mạng.
const INTERVAL: u64 = 24 * 60 * 60;
/// Câu trả lời và file `.sha256` dài hơn mức này thì không phải thứ cần đọc.
const MAX_TEXT: usize = 2 << 20;
const MAX_FILE: u64 = 512 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    /// Bản đang chạy, lấy từ Cargo.
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("version trong Cargo.toml")
    }

    /// `v0.6.2` hoặc `0.6.2`. Bản thử kiểu `0.7.0-beta` không phải bản phát hành nên không nhận.
    pub fn parse(tag: &str) -> Option<Self> {
        let mut parts = tag.strip_prefix(['v', 'V']).unwrap_or(tag).split('.');
        let mut number = || {
            let part = parts.next()?;
            let digits = (1..=6).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
            part.parse().ok().filter(|_| digits)
        };
        let version = [number()?, number()?, number()?];
        parts.next().is_none().then_some(Self(version))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    tag: String,
    package: Option<Package>,
}

/// File cài của một bản phát hành.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    pub bytes: u64,
    /// Bản phát hành có kèm `<name>.sha256`.
    pub has_checksum: bool,
}

/// Tên dùng được trong cả địa chỉ lẫn tên file, không thoát ra khỏi thư mục nào.
fn plain(name: &str) -> bool {
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"._-+".contains(&b);
    (1..=120).contains(&name.len()) && !name.starts_with('.') && name.bytes().all(allowed)
}

impl Release {
    /// Đọc câu trả lời của `/releases/latest`.
    fn parse(json: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Answer {
            tag_name: String,
            #[serde(default)]
            assets: Vec<Asset>,
        }
        #[derive(Deserialize)]
        struct Asset {
            name: String,
            size: u64,
        }
        let answer: Answer = serde_json::from_slice(json).ok()?;
        let has = |name: &str| answer.assets.iter().any(|a| a.name == name);
        let zip = |a: &&Asset| a.name.to_ascii_lowercase().ends_with(".zip");
        let package = answer.assets.iter().find(zip).map(|a| Package {
            name: a.name.clone(),
            bytes: a.size,
            has_checksum: has(&format!("{}.sha256", a.name)),
        });
        let release = Self {
            tag: answer.tag_name,
            package,
        };
        release.checked()
    }

    /// Bỏ mọi tên không dùng an toàn được, kể cả khi đọc lại từ đĩa.
    fn checked(mut self) -> Option<Self> {
        self.package = self
            .package
            .filter(|p| plain(&p.name) && (1..=MAX_FILE).contains(&p.bytes));
        (plain(&self.tag) && Version::parse(&self.tag).is_some()).then_some(self)
    }

    pub fn version(&self) -> Version {
        Version::parse(&self.tag).unwrap_or(Version([0; 3]))
    }

    pub fn package(&self) -> Option<&Package> {
        self.package.as_ref()
    }

    /// Trang của bản phát hành này.
    pub fn page(&self) -> String {
        format!("{SITE}{REPOSITORY}/releases/tag/{}", self.tag)
    }

    fn file_url(&self, name: &str) -> String {
        format!("{SITE}{REPOSITORY}/releases/download/{}/{name}", self.tag)
    }
}

/// Kết quả của lần kiểm tra gần nhất đã xong.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    #[default]
    Never,
    Answered,
    NoRelease,
    Unreachable,
}

/// Phần nhớ qua các lần mở app, nằm trong file riêng chứ không trong cấu hình: khôi phục bản chụp hay hoàn tác không được
/// làm app quên mất đã kiểm tra lúc nào.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// Giây từ 1970, lúc bắt đầu lần kiểm tra gần nhất.
    checked_at: u64,
    outcome: Outcome,
    /// Bản mới nhất đã biết, giữ cả khi lần sau mất mạng.
    release: Option<Release>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Never,
    Checking,
    Latest,
    Newer,
    /// Chưa có kho hoặc chưa có bản phát hành nào.
    NoRelease,
    Unreachable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Unreachable,
    /// Có file `.sha256` nhưng không đọc được mã trong đó.
    BadChecksum,
    /// File tải về không khớp mã SHA-256 của bản phát hành.
    Mismatch,
    /// Không ghi được file. Kèm câu lỗi của Windows.
    Disk(String),
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub path: PathBuf,
    /// Đã so khớp SHA-256; `false` khi bản phát hành không kèm mã.
    pub verified: bool,
}

/// Số byte đã nhận và nút dừng, dùng chung với luồng tải.
#[derive(Default)]
struct Progress {
    received: AtomicU64,
    stop: AtomicBool,
}

#[derive(Default)]
enum Job {
    #[default]
    Idle,
    Running {
        progress: Arc<Progress>,
        bytes: u64,
        end: Receiver<Result<Saved, Trouble>>,
    },
    Ended(Result<Saved, Trouble>),
}

/// Việc tải, nhìn từ giao diện.
pub enum Download<'a> {
    None,
    /// Phần đã nhận, 0..1.
    Running(f32),
    Done(&'a Saved),
    Failed(&'a Trouble),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Updates {
    /// Không có thì không bao giờ ra mạng.
    web: Option<Arc<dyn Web>>,
    wake: Wake,
    file: PathBuf,
    folder: PathBuf,
    memory: Memory,
    checking: Option<Receiver<Result<Release, Outcome>>>,
    job: Job,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.as_secs())
}

impl Updates {
    /// `file` nhớ lần kiểm tra gần nhất, `folder` là nơi để file tải về.
    pub fn open(file: PathBuf, folder: PathBuf, web: Option<Arc<dyn Web>>, wake: Wake) -> Self {
        let text = fs::read(&file).unwrap_or_default();
        let mut memory: Memory = serde_json::from_slice(&text).unwrap_or_default();
        memory.release = memory.release.and_then(Release::checked);
        Self {
            web,
            wake,
            file,
            folder,
            memory,
            checking: None,
            job: Job::Idle,
        }
    }

    /// Không có mạng, không nhớ gì.
    pub fn offline() -> Self {
        Self::open(PathBuf::new(), PathBuf::new(), None, Arc::new(|| {}))
    }

    /// Bản mới hơn bản đang chạy. Vừa cài bản mới thì tự hết.
    pub fn newer(&self) -> Option<&Release> {
        let release = self.memory.release.as_ref();
        release.filter(|r| r.version() > Version::current())
    }

    pub fn status(&self) -> Status {
        match self.memory.outcome {
            _ if self.checking.is_some() => Status::Checking,
            Outcome::Never => Status::Never,
            Outcome::NoRelease => Status::NoRelease,
            Outcome::Unreachable => Status::Unreachable,
            Outcome::Answered if self.newer().is_some() => Status::Newer,
            Outcome::Answered => Status::Latest,
        }
    }

    /// Bấy nhiêu giây từ lần kiểm tra gần nhất; `None` khi chưa có lần nào, hoặc đồng hồ máy đã bị lùi lại.
    pub fn since_check(&self, now: u64) -> Option<u64> {
        let at = self.memory.checked_at;
        now.checked_sub(at).filter(|_| at > 0)
    }

    /// Kiểm tra lúc mở app, nếu lần trước đã đủ lâu.
    pub fn check_if_due(&mut self, now: u64) {
        if self.since_check(now).is_none_or(|since| since >= INTERVAL) {
            self.check(now);
        }
    }

    pub fn check(&mut self, now: u64) {
        let Some(web) = self.web.clone().filter(|_| self.checking.is_none()) else {
            return;
        };
        // Ghi ngay lúc bắt đầu: app bị tắt giữa chừng rồi mở lại cũng không hỏi dồn.
        self.memory.checked_at = now;
        self.remember();
        let (send, receive) = channel();
        let wake = self.wake.clone();
        self.checking = Some(receive);
        spawn(move || {
            let _ = send.send(ask(&*web));
            wake();
        });
    }

    fn remember(&self) {
        let json = serde_json::to_vec_pretty(&self.memory).unwrap_or_default();
        let parent = self.file.parent().unwrap_or(Path::new(""));
        let written = fs::create_dir_all(parent).and_then(|()| fs::write(&self.file, json));
        if let Err(e) = written {
            log(&format!("Không ghi được lần kiểm tra cập nhật: {e}"));
        }
    }

    /// Nhận kết quả từ luồng nền. Gọi mỗi khung hình; không bao giờ chờ.
    pub fn poll(&mut self) {
        if let Some(answer) = self.checking.as_ref().and_then(received) {
            self.checking = None;
            // Luồng nền hỏng thì coi như không tới được.
            match answer.unwrap_or(Err(Outcome::Unreachable)) {
                Ok(release) => {
                    log(&format!(
                        "Kiểm tra cập nhật: bản phát hành mới nhất là {}",
                        release.version()
                    ));
                    self.memory.outcome = Outcome::Answered;
                    self.memory.release = Some(release);
                }
                Err(outcome) => {
                    self.memory.outcome = outcome;
                    if outcome == Outcome::NoRelease {
                        self.memory.release = None;
                    }
                }
            }
            self.remember();
        }
        if let Job::Running { end, .. } = &self.job
            && let Some(end) = received(end)
        {
            let end = end.unwrap_or(Err(Trouble::Stopped));
            match &end {
                Ok(saved) => log(&format!(
                    "Đã tải bản mới, SHA-256 {}",
                    if saved.verified {
                        "khớp"
                    } else {
                        "không có để kiểm tra"
                    }
                )),
                Err(trouble) => log(&format!("Không tải được bản mới: {trouble:?}")),
            }
            self.job = match end {
                Err(Trouble::Stopped) => Job::Idle,
                end => Job::Ended(end),
            };
        }
    }

    pub fn download(&self) -> Download<'_> {
        match &self.job {
            Job::Idle => Download::None,
            Job::Running {
                progress, bytes, ..
            } => {
                let part = progress.received.load(Relaxed) as f32 / (*bytes).max(1) as f32;
                Download::Running(part.min(1.0))
            }
            Job::Ended(Ok(saved)) => Download::Done(saved),
            Job::Ended(Err(trouble)) => Download::Failed(trouble),
        }
    }

    /// Tải file của bản mới. Chỉ gọi sau khi người dùng đã xác nhận.
    pub fn start_download(&mut self) {
        let Some((web, release)) = self.web.clone().zip(self.newer().cloned()) else {
            return;
        };
        let Some(package) = release.package.clone() else {
            return;
        };
        if matches!(self.job, Job::Running { .. }) {
            return;
        }
        let (send, end) = channel();
        let progress = Arc::new(Progress::default());
        self.job = Job::Running {
            progress: progress.clone(),
            bytes: package.bytes,
            end,
        };
        let (folder, wake) = (self.folder.clone(), self.wake.clone());
        spawn(move || {
            let _ = send.send(fetch(&*web, &release, &package, &folder, &progress));
            wake();
        });
    }

    pub fn stop_download(&self) {
        if let Job::Running { progress, .. } = &self.job {
            progress.stop.store(true, Relaxed);
        }
    }
}

impl Drop for Updates {
    fn drop(&mut self) {
        self.stop_download();
    }
}

fn spawn(work: impl FnOnce() + Send + 'static) {
    // Không tạo được luồng thì đầu gửi bị hủy, và `poll` thấy việc đã hỏng.
    let _ = std::thread::Builder::new()
        .name("cap-nhat".into())
        .spawn(work);
}

/// `None` khi chưa có gì; `Some(None)` khi luồng nền đã chết mà không trả lời.
fn received<T>(from: &Receiver<T>) -> Option<Option<T>> {
    match from.try_recv() {
        Ok(value) => Some(Some(value)),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(None),
    }
}

fn read_text(web: &dyn Web, url: &str) -> Result<Vec<u8>, Failure> {
    let mut all = Vec::new();
    web.get(url, &mut |part| {
        all.extend_from_slice(part);
        all.len() <= MAX_TEXT
    })?;
    Ok(all)
}

fn ask(web: &dyn Web) -> Result<Release, Outcome> {
    let problem = match read_text(web, &format!("{API}{REPOSITORY}/releases/latest")) {
        Ok(json) => match Release::parse(&json) {
            Some(release) => return Ok(release),
            None => "câu trả lời không đọc được".to_owned(),
        },
        Err(Failure::Status(404)) => {
            log("Kiểm tra cập nhật: chưa có bản phát hành nào");
            return Err(Outcome::NoRelease);
        }
        Err(e) => format!("{e:?}"),
    };
    log(&format!("Kiểm tra cập nhật: không được, {problem}"));
    Err(Outcome::Unreachable)
}

/// Mã SHA-256 của `name` trong file `.sha256`: mỗi dòng là mã, khoảng trắng, rồi tên file. Chỉ có mã thì cũng nhận.
fn checksum(text: &str, name: &str) -> Option<[u8; 32]> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .find_map(|line| {
            let (hex, file) = line
                .trim()
                .split_once(char::is_whitespace)
                .unwrap_or((line.trim(), ""));
            let file = file.trim().trim_start_matches('*');
            if hex.len() != 64 || !hex.is_ascii() || !(file.is_empty() || file == name) {
                return None;
            }
            let mut digest = [0; 32];
            for (i, byte) in digest.iter_mut().enumerate() {
                *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
            }
            Some(digest)
        })
}

/// Tải vào file tạm, so mã, rồi mới đổi sang tên thật: file mang tên thật luôn là file đủ và đúng.
fn fetch(
    web: &dyn Web,
    release: &Release,
    package: &Package,
    folder: &Path,
    progress: &Progress,
) -> Result<Saved, Trouble> {
    let network = |e: Failure| match e {
        Failure::Stopped => Trouble::Stopped,
        e => {
            log(&format!("Tải bản mới: {e:?}"));
            Trouble::Unreachable
        }
    };
    let disk = |e: std::io::Error| Trouble::Disk(e.to_string());
    let expected = if package.has_checksum {
        let url = release.file_url(&format!("{}.sha256", package.name));
        let text = read_text(web, &url).map_err(network)?;
        let text = String::from_utf8_lossy(&text);
        Some(checksum(&text, &package.name).ok_or(Trouble::BadChecksum)?)
    } else {
        None
    };
    fs::create_dir_all(folder).map_err(disk)?;
    let path = folder.join(&package.name);
    let part = folder.join(format!("{}.part", package.name));
    let result = save(web, &release.file_url(&package.name), &part, progress)
        .and_then(|digest| match expected {
            Some(expected) if digest != Some(expected) => Err(Trouble::Mismatch),
            _ => fs::rename(&part, &path).map_err(disk),
        })
        .map(|()| Saved {
            path,
            verified: expected.is_some(),
        });
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    return result;

    fn save(
        web: &dyn Web,
        url: &str,
        part: &Path,
        progress: &Progress,
    ) -> Result<Option<[u8; 32]>, Trouble> {
        let mut file = File::create(part).map_err(|e| Trouble::Disk(e.to_string()))?;
        let mut hash = Sha256::new();
        let mut failed = None;
        let got = web.get(url, &mut |data| {
            if let Err(e) = file.write_all(data) {
                failed = Some(Trouble::Disk(e.to_string()));
                return false;
            }
            hash = hash.take().and_then(|mut h| h.add(data).then_some(h));
            let all = progress.received.fetch_add(data.len() as u64, Relaxed) + data.len() as u64;
            all <= MAX_FILE && !progress.stop.load(Relaxed)
        });
        match (failed, got) {
            (Some(trouble), _) => Err(trouble),
            (None, Ok(())) => {
                file.sync_all().map_err(|e| Trouble::Disk(e.to_string()))?;
                Ok(hash.and_then(Sha256::finish))
            }
            (None, Err(Failure::Stopped)) => Err(Trouble::Stopped),
            (None, Err(e)) => {
                log(&format!("Tải bản mới: {e:?}"));
                Err(Trouble::Unreachable)
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::test_util::TempDir;

    /// Internet giả: địa chỉ nào có câu trả lời nấy, không có thì 404.
    #[derive(Default)]
    pub(crate) struct Fake {
        pub pages: Mutex<HashMap<String, Result<Vec<u8>, Failure>>>,
        pub asked: Mutex<Vec<String>>,
    }

    impl Web for Fake {
        fn get(&self, url: &str, sink: Sink) -> Result<(), Failure> {
            self.asked.lock().unwrap().push(url.into());
            let page = self.pages.lock().unwrap().get(url).cloned();
            let page = page.unwrap_or(Err(Failure::Status(404)))?;
            let whole = page.chunks(1000).all(sink);
            whole.then_some(()).ok_or(Failure::Stopped)
        }
    }

    use crate::platform::http::Sink;

    pub(crate) const LATEST: &str =
        "https://api.github.com/repos/Nanichoke/NineVox/releases/latest";
    const ZIP: &str = "NineVox-9.8.7-windows-x64.zip";
    const FILES: &str = "https://github.com/Nanichoke/NineVox/releases/download/v9.8.7/";

    pub(crate) fn answer(tag: &str, files: &[(&str, usize)]) -> Vec<u8> {
        let assets: Vec<_> = files
            .iter()
            .map(|(name, size)| serde_json::json!({ "name": name, "size": size, "browser_download_url": "https://xau.example/a" }))
            .collect();
        serde_json::json!({ "tag_name": tag, "html_url": "https://xau.example", "assets": assets })
            .to_string()
            .into_bytes()
    }

    impl Fake {
        pub(crate) fn with(pages: &[(&str, Result<Vec<u8>, Failure>)]) -> Arc<Self> {
            let fake = Self::default();
            for (url, page) in pages {
                fake.set(url, page.clone());
            }
            Arc::new(fake)
        }

        pub(crate) fn set(&self, url: &str, page: Result<Vec<u8>, Failure>) {
            self.pages.lock().unwrap().insert(url.into(), page);
        }

        fn count(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
    }

    pub(crate) fn open(dir: &TempDir, web: &Arc<Fake>) -> Updates {
        let web: Arc<dyn Web> = web.clone();
        Updates::open(
            dir.0.join("data").join("update.json"),
            dir.0.join("updates"),
            Some(web),
            Arc::new(|| {}),
        )
    }

    pub(crate) fn settle(updates: &mut Updates) {
        let start = Instant::now();
        while updates.checking.is_some() || matches!(updates.job, Job::Running { .. }) {
            assert!(start.elapsed() < Duration::from_secs(10), "chờ quá lâu");
            std::thread::sleep(Duration::from_millis(2));
            updates.poll();
        }
    }

    #[test]
    fn versions_compare_by_number() {
        let v = |text| Version::parse(text).unwrap();
        assert!(v("v0.10.0") > v("0.9.9") && v("1.0.0") > v("v0.99.99"));
        assert_eq!(v("V0.6.1").to_string(), "0.6.1");
        assert_eq!(Version::current().to_string(), env!("CARGO_PKG_VERSION"));
        for bad in [
            "",
            "v",
            "0.6",
            "0.6.1.2",
            "0.7.0-beta",
            "a.b.c",
            "0.+6.1",
            "0.6.9999999",
            "bản 1",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_release_only_keeps_safe_names_and_known_addresses() {
        let sums = format!("{ZIP}.sha256");
        let release =
            Release::parse(&answer("v9.8.7", &[("doc.txt", 5), (&sums, 90), (ZIP, 4)])).unwrap();
        assert_eq!(
            release.page(),
            "https://github.com/Nanichoke/NineVox/releases/tag/v9.8.7"
        );
        let package = release.package().unwrap();
        assert_eq!((package.name.as_str(), package.bytes), (ZIP, 4));
        assert!(package.has_checksum);
        for name in [
            r"..\x.zip",
            "a/b.zip",
            "C:x.zip",
            ".zip",
            "a b.zip",
            "đ.zip",
        ] {
            let release = Release::parse(&answer("v9.8.7", &[(name, 4)])).unwrap();
            assert_eq!(release.package(), None, "{name}");
        }
        for tag in ["v9.8.7/../..", "nightly", "v9.8.7-rc1", ""] {
            assert_eq!(Release::parse(&answer(tag, &[])), None, "{tag}");
        }
        assert_eq!(Release::parse(b"<html>"), None);
    }

    #[test]
    fn checks_once_a_day_and_remembers_the_answer() {
        let dir = TempDir::new("update-day");
        let web = Fake::with(&[(LATEST, Ok(answer("v9.8.7", &[])))]);
        let day = 1_800_000_000;
        let mut updates = open(&dir, &web);
        assert_eq!(updates.status(), Status::Never);
        updates.check_if_due(day);
        assert_eq!(updates.status(), Status::Checking);
        // Đang kiểm tra thì bấm thêm không hỏi thêm.
        updates.check(day);
        settle(&mut updates);
        assert_eq!((updates.status(), web.count()), (Status::Newer, 1));

        for (later, count) in [(60, 1), (INTERVAL - 1, 1), (INTERVAL, 2), (INTERVAL + 5, 2)] {
            let mut updates = open(&dir, &web);
            assert_eq!(updates.newer().unwrap().version().to_string(), "9.8.7");
            updates.check_if_due(day + later);
            settle(&mut updates);
            assert_eq!(web.count(), count, "sau {later} giây");
        }
        // Bấm tay thì hỏi ngay. Đồng hồ bị lùi lại thì coi như đã lâu.
        let mut updates = open(&dir, &web);
        updates.check(day + INTERVAL + 10);
        settle(&mut updates);
        assert_eq!(web.count(), 3);
        updates.check_if_due(day - INTERVAL);
        settle(&mut updates);
        assert_eq!(web.count(), 4);
    }

    #[test]
    fn failures_stay_quiet_and_count_as_the_daily_check() {
        let dir = TempDir::new("update-quiet");
        let web = Fake::with(&[]);
        let mut updates = open(&dir, &web);
        updates.check_if_due(1000);
        settle(&mut updates);
        assert_eq!(updates.status(), Status::NoRelease);
        let gone = Failure::Unreachable("0x80072ee7".into());
        for page in [
            Err(gone.clone()),
            Err(Failure::Status(403)),
            Ok(b"{}".to_vec()),
            Ok(vec![b' '; MAX_TEXT + 5000]),
        ] {
            web.set(LATEST, page);
            updates.check(2000);
            settle(&mut updates);
            assert_eq!(updates.status(), Status::Unreachable);
        }
        let asked = web.count();
        updates.check_if_due(2000 + INTERVAL - 1);
        assert_eq!(
            (updates.status(), web.count()),
            (Status::Unreachable, asked)
        );

        // Đã biết có bản mới mà lần sau mất mạng thì vẫn nhớ; kho không còn bản nào thì thôi.
        web.set(LATEST, Ok(answer("v9.8.7", &[])));
        updates.check(3000);
        settle(&mut updates);
        web.set(LATEST, Err(gone));
        updates.check(4000);
        settle(&mut updates);
        assert_eq!(updates.status(), Status::Unreachable);
        assert!(updates.newer().is_some());
        web.set(LATEST, Err(Failure::Status(404)));
        updates.check(5000);
        settle(&mut updates);
        assert!(updates.newer().is_none());

        // Bản trên mạng bằng hoặc cũ hơn bản đang chạy thì là đã mới nhất.
        for tag in [concat!("v", env!("CARGO_PKG_VERSION")), "v0.0.1"] {
            web.set(LATEST, Ok(answer(tag, &[])));
            updates.check(6000);
            settle(&mut updates);
            assert_eq!(updates.status(), Status::Latest, "{tag}");
        }
    }

    #[test]
    fn a_broken_memory_file_or_no_web_is_harmless() {
        let dir = TempDir::new("update-broken");
        let file = dir.0.join("data").join("update.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        for text in [
            "hỏng",
            r#"{"release":{"tag":"../x","package":null}}"#,
            r#"{"outcome":"la"}"#,
        ] {
            fs::write(&file, text).unwrap();
            let updates = open(&dir, &Fake::with(&[]));
            assert_eq!(updates.status(), Status::Never, "{text}");
            assert!(updates.newer().is_none());
        }
        let mut updates = Updates::offline();
        updates.check_if_due(5);
        updates.start_download();
        assert_eq!(updates.status(), Status::Never);
        assert!(matches!(updates.download(), Download::None));
    }

    #[test]
    fn checksum_files_from_common_tools_are_understood() {
        let hex = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let upper = hex.to_uppercase();
        let digest = checksum(hex, ZIP).unwrap();
        assert_eq!((digest[0], digest[31]), (0xba, 0xad));
        for text in [
            format!("{hex}  {ZIP}\n"),
            format!("{upper} *{ZIP}\r\n"),
            format!("\u{feff}{hex}  {ZIP}"),
            format!("{}  khac.zip\n{hex}  {ZIP}\n", "0".repeat(64)),
        ] {
            assert_eq!(checksum(&text, ZIP), Some(digest), "{text}");
        }
        for text in [
            String::new(),
            hex[1..].into(),
            format!("{hex}  khac.zip"),
            format!("{}zz", &hex[2..]),
            "é".repeat(32),
        ] {
            assert_eq!(checksum(&text, ZIP), None, "{text}");
        }
    }

    #[test]
    fn a_download_is_kept_only_when_it_matches() {
        let data = b"abc".to_vec();
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let sums = format!("{ZIP}.sha256");
        let (zip_url, sum_url) = (format!("{FILES}{ZIP}"), format!("{FILES}{sums}"));
        let cut = Failure::Unreachable("đứt".into());
        let with = |sum: &str| Some(Ok(format!("{sum}  {ZIP}").into_bytes()));
        for (what, sum, page, expected) in [
            ("khớp", with(good), Ok(data.clone()), Ok(true)),
            ("không kèm mã", None, Ok(data.clone()), Ok(false)),
            (
                "sai mã",
                with(&"0".repeat(64)),
                Ok(data.clone()),
                Err(Trouble::Mismatch),
            ),
            (
                "mã hỏng",
                with("zz"),
                Ok(data.clone()),
                Err(Trouble::BadChecksum),
            ),
            (
                "mã không tải được",
                Some(Err(cut.clone())),
                Ok(data.clone()),
                Err(Trouble::Unreachable),
            ),
            (
                "đứt mạng",
                with(good),
                Err(cut.clone()),
                Err(Trouble::Unreachable),
            ),
        ] {
            let dir = TempDir::new("update-file");
            let mut files = vec![(ZIP, data.len())];
            let web = Fake::with(&[(&zip_url, page)]);
            if let Some(sum) = sum {
                files.push((&sums, 90));
                web.set(&sum_url, sum);
            }
            web.set(LATEST, Ok(answer("v9.8.7", &files)));
            let mut updates = open(&dir, &web);
            updates.check(1);
            settle(&mut updates);
            assert!(
                !web.asked.lock().unwrap().contains(&zip_url),
                "{what}: không tự tải"
            );
            updates.start_download();
            settle(&mut updates);
            let kept: Vec<_> = fs::read_dir(dir.0.join("updates"))
                .map(|list| list.map(|f| f.unwrap().file_name()).collect())
                .unwrap_or_default();
            match (updates.download(), expected) {
                (Download::Done(saved), Ok(verified)) => {
                    assert_eq!(saved.verified, verified, "{what}");
                    assert_eq!(fs::read(&saved.path).unwrap(), data, "{what}");
                    assert_eq!(kept, [ZIP], "{what}");
                }
                (Download::Failed(trouble), Err(expected)) => {
                    assert_eq!(*trouble, expected, "{what}");
                    assert!(kept.is_empty(), "{what}: {kept:?}");
                }
                _ => panic!("{what}"),
            }
        }
    }

    #[test]
    fn stopping_a_download_leaves_nothing_behind() {
        let dir = TempDir::new("update-stop");
        let web: Arc<dyn Web> = Fake::with(&[(&format!("{FILES}{ZIP}"), Ok(vec![7; 9000]))]);
        let release = Release::parse(&answer("v9.8.7", &[(ZIP, 9000)])).unwrap();
        let progress = Progress::default();
        progress.stop.store(true, Relaxed);
        let package = release.package().unwrap();
        let end = fetch(&*web, &release, package, &dir.0, &progress);
        assert_eq!(end, Err(Trouble::Stopped));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }
}
