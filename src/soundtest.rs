//! Ghi soundtest bàn phím: đếm ngược, WAV 48 kHz 24-bit, dừng sớm, đỉnh và RMS tính trên đúng các mẫu trong file.
//!
//! Chạy trên luồng ghi, nhận mẫu qua ring buffer; audio thread không chạm tới file. Tiếng chỉ qua Input gain và
//! limiter an toàn. Không normalize, không dither, không cắt khoảng lặng, không khử noise. Engine lấy tiếng từ một luồng
//! RAW riêng nếu micro cho phép, để hiệu ứng của Windows cũng không chen vào.

use std::fs::{self, File};
use std::io::{BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::audio::ring_buffer::Consumer;
use crate::audio::stats::SAMPLE_RATE;
use crate::dsp::dynamics::Limiter;
use crate::dsp::settings::{self, Stage};
use crate::i18n::{Text, text};
use crate::logging::LocalTime;
use crate::recording::create_unique;

/// Các thời lượng cho chọn, giây.
pub const LENGTHS: [u32; 3] = [10, 30, 60];
/// Đủ để tay rời chuột sau khi bấm nút, nên tiếng click không nằm trong file.
pub const COUNTDOWN: Duration = Duration::from_secs(3);
pub const BITS: u16 = 24;
/// Số ký tự tối đa của nhãn trong tên file.
pub const MAX_LABEL: usize = 40;

/// Thang của PCM 24-bit. Mẫu nguyên 24-bit của micro đi qua float32 rồi về đây vẫn đúng từng bit.
const FULL_SCALE: f64 = 8_388_608.0;
/// Không có mẫu nào trong khoảng này thì coi như micro đã ngừng gửi.
const SILENT_SOURCE: Duration = Duration::from_secs(3);
/// Số khung có tiếng phải giống hệt nhau ở hai kênh mới kết luận là driver chép đôi: 0,1 giây.
const ENOUGH_FRAMES: u64 = SAMPLE_RATE as u64 / 10;
/// Số mẫu tối đa lấy ra mỗi lần. Chẵn để không bao giờ xé đôi một khung stereo.
const BLOCK: usize = 1920;

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub seconds: u32,
    pub countdown: Duration,
    /// Nhãn người dùng gõ, chưa làm sạch.
    pub label: String,
}

/// Số kênh của file và lý do, để không bao giờ gọi bản mono là stereo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channels {
    /// Micro chỉ có một kênh.
    Mono,
    /// Micro báo hai kênh nhưng mọi mẫu giống hệt nhau, nên chỉ ghi một.
    Duplicated,
    /// Hai kênh khác nhau thật, ghi cả hai.
    Stereo,
    /// Đang có khâu xử lý, mà chuỗi xử lý chạy mono.
    Processed,
    /// Micro nhiều hơn hai kênh: ghi bản trộn trung bình.
    Mixed,
}

impl Channels {
    pub fn count(self) -> u16 {
        if self == Self::Stereo { 2 } else { 1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    /// Đủ thời lượng đã chọn.
    Complete,
    /// Người dùng bấm dừng.
    Stopped,
    /// Đường tiếng dừng, micro mất hoặc không ghi được nữa. File giữ phần đã ghi.
    Interrupted(Text),
}

/// Tính trên các mẫu 24-bit đã ghi, mọi kênh; 0 dBFS là mức lớn nhất của file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub peak_db: f32,
    pub rms_db: f32,
}

/// Một lần ghi đã xong.
#[derive(Clone, Debug)]
pub struct Take {
    pub path: PathBuf,
    pub seconds: f32,
    pub channels: Channels,
    /// `None` khi mọi mẫu trong file đều bằng 0.
    pub level: Option<Level>,
    /// Mức giảm lớn nhất của limiter trong lúc ghi, dB dương. Khác 0 nghĩa là phím đã chạm trần.
    pub limited_db: f32,
    /// Số chỗ micro hoặc máy làm mất mẫu trong lúc ghi.
    pub gaps: u64,
    /// Tiếng lấy từ luồng RAW của micro. Nếu không, hiệu ứng của Windows có thể đã đổi nó trước khi tới NineVox.
    pub bypasses_windows: bool,
    /// Các khâu của NineVox đã xử lý tiếng trong file. Rỗng: bản trung thực.
    pub stages: Vec<Stage>,
    pub ending: Ending,
}

impl Take {
    pub fn file_name(&self) -> String {
        let name = self.path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// Một dòng cho log.
    pub fn describe(&self) -> String {
        let level = self.level.map_or("im lặng tuyệt đối".into(), |l| {
            format!("đỉnh {:.2} dBFS, RMS {:.2} dBFS", l.peak_db, l.rms_db)
        });
        let ending = match &self.ending {
            Ending::Complete => "đủ thời lượng".into(),
            Ending::Stopped => "người dùng dừng sớm".into(),
            Ending::Interrupted(why) => format!("PHẦN ĐÃ GHI, bị ngắt: {}", why.for_log()),
        };
        let stream = if self.bypasses_windows {
            "RAW"
        } else {
            "thường"
        };
        format!(
            "{:.2} giây từ luồng {stream} của micro, 48 kHz {BITS}-bit, {} kênh ({:?}), {level}, limiter giảm tối đa \
             {:.2} dB, {} chỗ mất mẫu, khâu xử lý {:?}, {ending}: {}",
            self.seconds,
            self.channels.count(),
            self.channels,
            self.limited_db.abs(),
            self.gaps,
            self.stages,
            self.path.display()
        )
    }
}

#[derive(Clone, Debug, Default)]
pub enum Status {
    #[default]
    Idle,
    Countdown {
        left: f32,
    },
    Recording {
        seconds: f32,
        total: u32,
        /// Đỉnh của phần đã ghi.
        peak_db: f32,
    },
    Done(Box<Take>),
    Failed(Text),
}

impl Status {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Countdown { .. } | Self::Recording { .. })
    }
}

/// Nhãn dùng được trong tên file Windows: giữ chữ có dấu, thay ký tự cấm và khoảng trắng bằng `-`.
pub fn clean_label(label: &str) -> String {
    // Ký tự vô hình, gồm cả loại đảo chiều chữ có thể làm tên file trông như đuôi khác.
    let invisible = |c| matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let mut clean = String::new();
    for c in label.chars().filter(|c| !invisible(*c)) {
        let bad = c.is_whitespace() || c.is_control() || r#"<>:"/\|?*"#.contains(c);
        let c = if bad { '-' } else { c };
        if c != '-' || !clean.ends_with('-') {
            clean.push(c);
        }
    }
    let edge = ['-', '.', ' '];
    let clean: String = clean
        .trim_start_matches(edge)
        .chars()
        .take(MAX_LABEL)
        .collect();
    clean.trim_end_matches(edge).into()
}

fn to_pcm(sample: f32) -> i32 {
    let scaled = (f64::from(sample) * FULL_SCALE).round();
    scaled.clamp(-FULL_SCALE, FULL_SCALE - 1.0) as i32
}

fn dbfs(ratio: f64) -> f32 {
    (20.0 * ratio.log10()) as f32
}

/// Đỉnh và RMS của các mẫu nguyên.
#[derive(Clone, Copy, Default)]
struct Meter {
    peak: u32,
    squares: f64,
    samples: u64,
}

impl Meter {
    fn add(&mut self, sample: i32) {
        self.peak = self.peak.max(sample.unsigned_abs());
        self.squares += f64::from(sample).powi(2);
        self.samples += 1;
    }

    fn level(&self) -> Option<Level> {
        (self.peak > 0).then(|| Level {
            peak_db: dbfs(f64::from(self.peak) / FULL_SCALE),
            rms_db: dbfs((self.squares / self.samples as f64).sqrt() / FULL_SCALE),
        })
    }
}

/// Bằng chứng về hai kênh của micro. Driver của nhiều micro mono chép một kênh thành hai; khi đó mọi mẫu giống hệt
/// nhau, còn micro stereo thật luôn khác nhau ở nhiễu nền.
#[derive(Default)]
struct Evidence {
    differing: u64,
    same: u64,
}

impl Evidence {
    fn add(&mut self, block: &[f32]) {
        for [left, right] in block.as_chunks::<2>().0 {
            if left != right {
                self.differing += 1;
            } else if *left != 0.0 {
                // Hai kênh cùng bằng 0 không nói lên điều gì.
                self.same += 1;
            }
        }
    }

    fn duplicated(&self) -> bool {
        self.differing == 0 && self.same >= ENOUGH_FRAMES
    }
}

/// Input gain cố định rồi limiter an toàn. Mỗi kênh một limiter, đều giữ đúng trần; dưới trần thì tiếng đi qua nguyên
/// vẹn từng bit.
struct Safety {
    gain: f32,
    settings: settings::Limiter,
    limiters: Vec<Limiter>,
}

impl Safety {
    /// Trả về mức giảm lớn nhất, dB dương.
    fn process(&mut self, block: &mut [f32]) -> f32 {
        let channels = self.limiters.len();
        let mut one = [0.0; BLOCK];
        let mut deepest = 0.0f32;
        for (channel, limiter) in self.limiters.iter_mut().enumerate() {
            let one = &mut one[..block.len() / channels];
            for (out, frame) in one.iter_mut().zip(block.chunks_exact(channels)) {
                *out = frame[channel] * self.gain;
            }
            deepest = deepest.max(limiter.process(one, &self.settings));
            for (v, frame) in one.iter().zip(block.chunks_exact_mut(channels)) {
                frame[channel] = *v;
            }
        }
        deepest
    }
}

/// Nơi lấy tiếng, chốt lúc bấm nút: đổi gain hay profile giữa chừng không lẫn vào file.
pub struct Source<'a> {
    pub rx: &'a mut Consumer,
    /// Số kênh xen kẽ trong `rx`, 1 hoặc 2.
    pub channels: usize,
    /// Số kênh mà micro báo.
    pub device_channels: usize,
    /// Input gain còn phải nhân; 1.0 khi tiếng đã qua chuỗi xử lý.
    pub gain: f32,
    pub limiter: settings::Limiter,
    /// Xem `Take::bypasses_windows`.
    pub bypasses_windows: bool,
    pub stages: Vec<Stage>,
    /// Tổng số chỗ mất mẫu từ trước tới giờ.
    pub gaps: &'a dyn Fn() -> u64,
}

impl Source<'_> {
    fn layout(&self, evidence: &Evidence) -> Channels {
        match (self.channels, self.device_channels) {
            _ if !self.stages.is_empty() => Channels::Processed,
            (2, _) if evidence.duplicated() => Channels::Duplicated,
            (2, _) => Channels::Stereo,
            (_, 1) => Channels::Mono,
            _ => Channels::Mixed,
        }
    }
}

/// Đếm ngược rồi ghi. `stop`: người dùng bấm hủy hoặc dừng. `closing`: đường tiếng đang dừng.
/// `Ok(None)` khi hủy trong lúc đếm ngược; chưa có file nào được tạo.
pub fn record(
    dir: &Path,
    request: &Request,
    source: Source,
    stop: &AtomicBool,
    closing: &AtomicBool,
    progress: impl FnMut(Status),
) -> Result<Option<Take>, Text> {
    record_with(
        dir,
        request,
        source,
        stop,
        closing,
        progress,
        BufWriter::new,
    )
}

/// `wrap` cho phép test giả lập ổ đĩa đầy.
fn record_with<W: Write + Seek>(
    dir: &Path,
    request: &Request,
    source: Source,
    stop: &AtomicBool,
    closing: &AtomicBool,
    mut progress: impl FnMut(Status),
    wrap: impl FnOnce(File) -> W,
) -> Result<Option<Take>, Text> {
    let mut safety = Safety {
        gain: source.gain,
        settings: source.limiter,
        limiters: (0..source.channels).map(|_| Limiter::default()).collect(),
    };
    let mut block = [0.0f32; BLOCK];

    // Tiếng trong lúc đếm ngược chỉ dùng để xem micro có mấy kênh thật, rồi bỏ. Giữ lại đúng đoạn mà limiter nhìn
    // trước, để file bắt đầu liền mạch; tiếng lớn trước đó không làm limiter giảm sang phần được ghi.
    let mut evidence = Evidence::default();
    let mut tail = vec![0.0; Limiter::LOOKAHEAD * source.channels];
    let start = Instant::now() + request.countdown;
    loop {
        if stop.load(Relaxed) || closing.load(Relaxed) {
            return Ok(None);
        }
        let n = source.rx.pop_slice(&mut block);
        if source.channels == 2 {
            evidence.add(&block[..n]);
        }
        let recent = &block[n.saturating_sub(tail.len())..n];
        tail.rotate_left(recent.len());
        let from = tail.len() - recent.len();
        tail[from..].copy_from_slice(recent);
        let left = start.saturating_duration_since(Instant::now());
        // Chỉ bắt đầu khi ring đã cạn, để không mẫu nào thu trước mốc này lọt vào file.
        if n == 0 {
            if left.is_zero() {
                break;
            }
            progress(Status::Countdown {
                left: left.as_secs_f32(),
            });
            std::thread::sleep(left.min(Duration::from_millis(5)));
        }
    }

    safety.process(&mut tail);

    let channels = source.layout(&evidence);
    let label = clean_label(&request.label);
    let tag = if label.is_empty() {
        "-keyboard".into()
    } else {
        format!("-keyboard-{label}")
    };
    let (file, path) = create_unique(dir, &LocalTime::now().file_stamp(), &tag).map_err(|e| {
        text!(
            "Không tạo được file trong {}: {e}",
            "Could not create a file in {}: {e}",
            dir.display()
        )
    })?;
    let spec = hound::WavSpec {
        channels: channels.count(),
        sample_rate: SAMPLE_RATE,
        bits_per_sample: BITS,
        sample_format: hound::SampleFormat::Int,
    };
    let write_error = |e: hound::Error| text!("lỗi ghi file: {e}", "could not write the file: {e}");
    let frames = u64::from(request.seconds) * u64::from(SAMPLE_RATE);
    // Bỏ kênh phải khi nó chỉ là bản chép của kênh trái.
    let skip = if channels == Channels::Duplicated {
        2
    } else {
        1
    };
    let gaps = (source.gaps)();
    let (mut meter, mut limited_db, mut done) = (Meter::default(), 0.0f32, 0u64);
    let write = || -> Result<Ending, Text> {
        let mut wav = hound::WavWriter::new(wrap(file), spec).map_err(write_error)?;
        let (mut last_data, mut next_flush) = (Instant::now(), u64::from(SAMPLE_RATE));
        let ending = loop {
            if done == frames {
                break Ending::Complete;
            }
            if stop.load(Relaxed) {
                break Ending::Stopped;
            }
            let room = (frames - done).saturating_mul(source.channels as u64);
            let want = block.len().min(room as usize);
            let block = &mut block[..want];
            let n = source.rx.pop_slice(block);
            if n == 0 {
                if closing.load(Relaxed) {
                    let why = text!("đường tiếng đã dừng", "the audio stopped");
                    break Ending::Interrupted(why);
                }
                if last_data.elapsed() > SILENT_SOURCE {
                    let why = text!("micro ngừng gửi tiếng", "the microphone sent no audio");
                    break Ending::Interrupted(why);
                }
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            last_data = Instant::now();
            let block = &mut block[..n];
            limited_db = limited_db.max(safety.process(block));
            for sample in block.iter().step_by(skip) {
                let sample = to_pcm(*sample);
                wav.write_sample(sample).map_err(write_error)?;
                meter.add(sample);
            }
            done += (n / source.channels) as u64;
            // Mỗi giây cập nhật header một lần: máy tắt đột ngột thì phần đã ghi vẫn mở được.
            if done >= next_flush {
                next_flush += u64::from(SAMPLE_RATE);
                wav.flush().map_err(write_error)?;
            }
            progress(Status::Recording {
                seconds: done as f32 / SAMPLE_RATE as f32,
                total: request.seconds,
                peak_db: meter.level().map_or(f32::NEG_INFINITY, |l| l.peak_db),
            });
        };
        wav.finalize().map_err(write_error)?;
        Ok(ending)
    };
    let ending = write().unwrap_or_else(|why| {
        // Không ghi tiếp được: đọc lại xem file thật sự giữ được bao nhiêu, thay vì tin số mẫu đã gửi đi.
        (done, meter) = salvage(&path);
        Ending::Interrupted(why)
    });
    if done == 0 {
        // File vừa tạo và rỗng; không để lại rác.
        let _ = fs::remove_file(&path);
        return Err(match ending {
            Ending::Interrupted(why) => {
                text!("Chưa ghi được gì: {why}", "Nothing was recorded: {why}")
            }
            _ => text!("Chưa ghi được gì", "Nothing was recorded"),
        });
    }
    Ok(Some(Take {
        path,
        seconds: done as f32 / SAMPLE_RATE as f32,
        channels,
        level: meter.level(),
        limited_db,
        gaps: (source.gaps)().saturating_sub(gaps),
        bypasses_windows: source.bypasses_windows,
        stages: source.stages,
        ending,
    }))
}

/// Số khung và mức của phần đọc được trong file.
fn salvage(path: &Path) -> (u64, Meter) {
    let mut meter = Meter::default();
    let Ok(mut reader) = hound::WavReader::open(path) else {
        return (0, meter);
    };
    let channels = u64::from(reader.spec().channels);
    for sample in reader.samples::<i32>().map_while(Result::ok) {
        meter.add(sample);
    }
    (meter.samples / channels, meter)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::SeekFrom;

    use super::*;
    use crate::audio::ring_buffer::ring_buffer;
    use crate::audio::stats::db_to_linear;
    use crate::dsp::signals::{noise, sine};
    use crate::test_util::TempDir;

    const SECOND: usize = SAMPLE_RATE as usize;

    fn request(seconds: u32, countdown_ms: u64) -> Request {
        Request {
            seconds,
            countdown: Duration::from_millis(countdown_ms),
            label: String::new(),
        }
    }

    /// Một lần ghi: `before` tới trong lúc đếm ngược, `during` tới sau khi bắt đầu ghi.
    struct Run<'a> {
        channels: usize,
        device_channels: usize,
        gain: f32,
        stages: Vec<Stage>,
        before: &'a [f32],
        during: &'a [f32],
        /// Khi `during` hết: bấm dừng, hoặc đường tiếng tắt.
        user_stops: bool,
    }

    impl Default for Run<'_> {
        fn default() -> Self {
            Self {
                channels: 1,
                device_channels: 1,
                gain: 1.0,
                stages: Vec::new(),
                before: &[],
                during: &[],
                user_stops: false,
            }
        }
    }

    impl Run<'_> {
        fn go<W: Write + Seek>(
            self,
            dir: &Path,
            request: &Request,
            wrap: impl FnOnce(File) -> W,
        ) -> Result<Option<Take>, Text> {
            let (mut tx, mut rx) = ring_buffer(1 << 21);
            assert_eq!(tx.push_slice(self.before), self.before.len());
            let (stop, closing) = (AtomicBool::new(false), AtomicBool::new(false));
            let lost = Cell::new(5);
            let gaps = || lost.get();
            let source = Source {
                rx: &mut rx,
                channels: self.channels,
                device_channels: self.device_channels,
                gain: self.gain,
                limiter: settings::Limiter::default(),
                bypasses_windows: true,
                stages: self.stages,
                gaps: &gaps,
            };
            let mut fed = false;
            // `progress` chạy giữa hai lần đọc ring, nên thứ tự luôn xác định dù máy chậm.
            let wrap = |file| {
                assert_eq!(tx.push_slice(self.during), self.during.len());
                wrap(file)
            };
            let progress = |status| {
                if matches!(status, Status::Recording { .. }) && !fed {
                    fed = true;
                    lost.set(7);
                }
            };
            std::thread::scope(|s| {
                let (stop, closing, user) = (&stop, &closing, self.user_stops);
                let take = record_with(dir, request, source, stop, closing, progress, |file| {
                    let file = wrap(file);
                    // Luồng này chỉ báo hết tiếng; ring đã đầy đủ từ trước.
                    s.spawn(move || {
                        std::thread::sleep(Duration::from_millis(150));
                        let flag = if user { stop } else { closing };
                        flag.store(true, Relaxed);
                    });
                    file
                });
                take
            })
        }
    }

    fn read(path: &Path) -> (hound::WavSpec, Vec<i32>) {
        let mut reader = hound::WavReader::open(path).unwrap();
        let samples = reader.samples().map(Result::unwrap).collect();
        (reader.spec(), samples)
    }

    fn level(samples: &[i32]) -> Level {
        let peak = samples
            .iter()
            .map(|s| f64::from(s.abs()))
            .fold(0.0, f64::max);
        let power = samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>();
        Level {
            peak_db: (20.0 * (peak / 8_388_608.0).log10()) as f32,
            rms_db: (10.0 * (power / samples.len() as f64 / 8_388_608f64.powi(2)).log10()) as f32,
        }
    }

    /// Lookahead của limiter: file bắt đầu bằng 48 mẫu cuối của lúc đếm ngược.
    const DELAY: usize = Limiter::LOOKAHEAD;

    #[test]
    fn file_is_24_bit_and_bit_exact_below_the_ceiling() {
        let dir = TempDir::new("st-exact");
        // Mọi giá trị 24-bit nguyên phải quay về đúng chính nó.
        let input: Vec<f32> = (0..SECOND as i32)
            .map(|i| ((i * 137) % 7_000_000 - 3_500_000) as f32 / 8_388_608.0)
            .collect();
        let run = Run {
            before: &[0.25; 4800],
            during: &input,
            ..Default::default()
        };
        let take = run.go(&dir.0, &request(1, 20), BufWriter::new).unwrap();
        let take = take.unwrap();
        let (spec, samples) = read(&take.path);
        assert_eq!(
            (spec.sample_rate, spec.bits_per_sample, spec.channels),
            (48_000, 24, 1)
        );
        assert_eq!(spec.sample_format, hound::SampleFormat::Int);
        assert_eq!(samples.len(), SECOND, "đúng số mẫu đã chọn");
        assert!(samples[..DELAY].iter().all(|s| *s == 2_097_152));
        for (i, s) in samples[DELAY..].iter().enumerate() {
            assert_eq!(*s, (i as i32 * 137) % 7_000_000 - 3_500_000);
        }
        assert_eq!(take.ending, Ending::Complete);
        assert_eq!((take.seconds, take.channels), (1.0, Channels::Mono));
        assert_eq!((take.limited_db, take.gaps), (0.0, 2));
        let (shown, real) = (take.level.unwrap(), level(&samples));
        assert!((shown.peak_db - real.peak_db).abs() < 1e-3);
        assert!((shown.rms_db - real.rms_db).abs() < 1e-3);
        assert!(take.file_name().ends_with("-keyboard.wav"));
    }

    #[test]
    fn conversion_never_wraps_or_clips_early() {
        for (v, expected) in [
            (0.0, 0),
            (0.5, 4_194_304),
            (-1.0, -8_388_608),
            (1.0, 8_388_607),
            (0.999_999_9, 8_388_607),
            (1.5, 8_388_607),
            (-1.5, -8_388_608),
            (f32::NAN, 0),
        ] {
            assert_eq!(to_pcm(v), expected, "{v}");
        }
    }

    /// Không normalize: tiếng nhỏ vẫn nhỏ, chỉ nhân đúng Input gain. Vượt trần thì limiter giữ và báo lại.
    #[test]
    fn gain_is_exact_and_only_the_ceiling_is_limited() {
        let dir = TempDir::new("st-gain");
        for (amplitude, gain_db, peak_db, limited) in [
            (0.01, 0.0, -40.0, false),
            (0.05, 11.0, -15.02, false),
            (0.5, 12.0, -1.0, true),
        ] {
            let input = sine(1000.0, amplitude, SECOND);
            let run = Run {
                gain: db_to_linear(gain_db),
                during: &input,
                ..Default::default()
            };
            let take = run.go(&dir.0, &request(1, 0), BufWriter::new);
            let take = take.unwrap().unwrap();
            let peak = take.level.unwrap().peak_db;
            assert!((peak - peak_db).abs() < 0.03, "{amplitude}: {peak}");
            assert_eq!(take.limited_db > 0.05, limited, "{}", take.limited_db);
        }
    }

    #[test]
    fn channel_count_follows_the_evidence() {
        let dir = TempDir::new("st-channels");
        let (left, right) = (noise(0.2, SECOND), sine(500.0, 0.1, SECOND));
        let pair =
            |r: &[f32]| -> Vec<f32> { left.iter().zip(r).flat_map(|(l, r)| [*l, *r]).collect() };
        let (stereo, copied) = (pair(&right), pair(&left));
        let zeros = vec![0.0; SECOND * 2];
        let record = |before: &[f32], during: &[f32]| {
            let run = Run {
                channels: 2,
                device_channels: 2,
                before,
                during,
                ..Default::default()
            };
            let take = run.go(&dir.0, &request(1, 20), BufWriter::new);
            let take = take.unwrap().unwrap();
            let (spec, samples) = read(&take.path);
            assert_eq!(spec.channels, take.channels.count());
            assert_eq!(samples.len(), SECOND * usize::from(spec.channels));
            assert_eq!(take.seconds, 1.0);
            assert_eq!(
                take.level.map(|l| l.peak_db),
                take.level.map(|_| level(&samples).peak_db)
            );
            (take, samples)
        };

        let (take, samples) = record(&stereo, &stereo);
        assert_eq!(take.channels, Channels::Stereo);
        for (i, [l, r]) in samples.as_chunks::<2>().0[DELAY..].iter().enumerate() {
            assert_eq!((*l, *r), (to_pcm(left[i]), to_pcm(right[i])), "không trộn");
        }

        let (take, samples) = record(&copied, &copied);
        assert_eq!(take.channels, Channels::Duplicated);
        for (s, l) in samples[DELAY..].iter().zip(&left) {
            assert_eq!(*s, to_pcm(*l), "không cộng hay giảm mức");
        }

        // Micro im tuyệt đối lúc đếm ngược: chưa có bằng chứng thì không bỏ kênh nào.
        assert_eq!(record(&zeros, &stereo).0.channels, Channels::Stereo);
        let silent = record(&zeros, &zeros).0;
        assert_eq!((silent.channels, silent.level), (Channels::Stereo, None));

        for (device_channels, stages, expected) in [
            (4, vec![], Channels::Mixed),
            (2, vec![Stage::Denoise], Channels::Processed),
        ] {
            let run = Run {
                device_channels,
                stages: stages.clone(),
                during: &left,
                ..Default::default()
            };
            let take = run.go(&dir.0, &request(1, 0), BufWriter::new);
            let take = take.unwrap().unwrap();
            assert_eq!((take.channels, &take.stages), (expected, &stages));
            assert_eq!(read(&take.path).0.channels, 1);
        }
    }

    #[test]
    fn sound_before_the_countdown_ends_never_reaches_the_file() {
        let dir = TempDir::new("st-click");
        let mut before = vec![0.0; 9600];
        // Tiếng click lúc bấm nút, đủ lớn để limiter phải giảm, ngay sát lúc bắt đầu ghi.
        before[..9500].fill(0.99);
        let run = Run {
            before: &before,
            during: &vec![0.01; SECOND],
            ..Default::default()
        };
        let take = run.go(&dir.0, &request(1, 60), BufWriter::new).unwrap();
        let take = take.unwrap();
        let (_, samples) = read(&take.path);
        assert!(samples[..DELAY].iter().all(|s| *s == 0));
        assert!(samples[DELAY..].iter().all(|s| *s == to_pcm(0.01)));
        assert_eq!(
            take.limited_db, 0.0,
            "không báo chạm trần vì tiếng ngoài file"
        );
    }

    #[test]
    fn stopping_early_and_losing_the_audio_keep_what_was_recorded() {
        let dir = TempDir::new("st-early");
        let input = noise(0.1, 12_000);
        for user_stops in [true, false] {
            let run = Run {
                during: &input,
                user_stops,
                ..Default::default()
            };
            let take = run.go(&dir.0, &request(30, 0), BufWriter::new);
            let take = take.unwrap().unwrap();
            assert_eq!(take.ending == Ending::Stopped, user_stops);
            assert_eq!(
                matches!(take.ending, Ending::Interrupted(_)),
                !user_stops,
                "{:?}",
                take.ending
            );
            assert_eq!(take.seconds, 0.25);
            assert_eq!(read(&take.path).1.len(), 12_000);
        }
        // Mất tiếng trước khi có mẫu nào: báo lỗi và không để lại file rỗng.
        let files = || fs::read_dir(&dir.0).unwrap().count();
        let before = files();
        let empty = Run::default().go(&dir.0, &request(10, 0), BufWriter::new);
        assert!(empty.unwrap_err().as_str().contains("Chưa ghi được gì"));
        assert_eq!(files(), before);
    }

    #[test]
    fn cancelling_the_countdown_creates_nothing() {
        let dir = TempDir::new("st-cancel");
        let (_tx, mut rx) = ring_buffer(64);
        let (stop, closing) = (AtomicBool::new(false), AtomicBool::new(false));
        for flag in [&stop, &closing] {
            let source = Source {
                rx: &mut rx,
                channels: 1,
                device_channels: 1,
                gain: 1.0,
                limiter: settings::Limiter::default(),
                bypasses_windows: true,
                stages: Vec::new(),
                gaps: &|| 0,
            };
            let mut shown = Vec::new();
            let take = record(&dir.0, &request(10, 60_000), source, &stop, &closing, |s| {
                if let Status::Countdown { left } = s {
                    shown.push(left);
                }
                flag.store(true, Relaxed);
            });
            assert!(take.unwrap().is_none());
            assert!((59.0..=60.0).contains(&shown[0]), "{shown:?}");
            flag.store(false, Relaxed);
        }
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }

    /// Ổ đĩa đầy sau `room` byte.
    struct Full {
        file: File,
        room: usize,
    }

    impl Write for Full {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            let end = self.file.stream_position()? as usize + data.len();
            if end > self.room {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            self.file.write(data)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.file.flush()
        }
    }

    impl Seek for Full {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.file.seek(to)
        }
    }

    #[test]
    fn a_full_disk_leaves_a_playable_partial_file() {
        let dir = TempDir::new("st-full");
        let input = noise(0.1, SECOND * 4);
        let full = |room| {
            let run = Run {
                during: &input,
                ..Default::default()
            };
            let wrap = |file| BufWriter::new(Full { file, room });
            run.go(&dir.0, &request(4, 0), wrap)
        };
        // Hết chỗ giữa giây thứ ba.
        let take = full(SECOND * 3 * 5 / 2).unwrap().unwrap();
        assert!(matches!(take.ending, Ending::Interrupted(_)));
        let (_, samples) = read(&take.path);
        assert!(samples.len() >= SECOND * 2, "{}", samples.len());
        assert_eq!(take.seconds, samples.len() as f32 / SAMPLE_RATE as f32);
        let shown = take.level.unwrap();
        assert!((shown.rms_db - level(&samples).rms_db).abs() < 1e-3);
        for (s, v) in samples[DELAY..].iter().zip(&input) {
            assert_eq!(*s, to_pcm(*v));
        }
        // Không ghi được cả header: báo lỗi, không để lại file hỏng.
        assert!(full(10).is_err());
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn labels_become_safe_file_names() {
        for (label, expected) in [
            ("", ""),
            ("  ", ""),
            ("Q1 HMX Violet", "Q1-HMX-Violet"),
            ("Phím cơ · êm", "Phím-cơ-·-êm"),
            (r"C:\Users\ai\..\x", "C-Users-ai-..-x"),
            ("a/b|c?*<d>\"e\"\t\n", "a-b-c-d-e"),
            ("...ẩn", "ẩn"),
            ("tên.wav ", "tên.wav"),
            ("a\u{202e}vaw\u{200b}", "avaw"),
            ("---", ""),
        ] {
            assert_eq!(clean_label(label), expected, "{label:?}");
        }
        let long = clean_label(&"đ ".repeat(100));
        assert!(long.chars().count() <= MAX_LABEL && !long.ends_with('-'));
    }

    #[test]
    fn labelled_files_are_never_overwritten() {
        let dir = TempDir::new("st-name");
        let input = vec![0.1; 480];
        let mut names: Vec<String> = (0..2)
            .map(|_| {
                let request = Request {
                    label: " Q1: HMX? ".into(),
                    ..request(1, 0)
                };
                let run = Run {
                    during: &input,
                    user_stops: true,
                    ..Default::default()
                };
                let take = run.go(&dir.0, &request, BufWriter::new);
                take.unwrap().unwrap().file_name()
            })
            .collect();
        for name in &names {
            assert!(name.starts_with("ninevox-20"), "{name}");
            assert!(name.contains("-keyboard-Q1-HMX"), "{name}");
        }
        names.dedup();
        assert_eq!(names.len(), 2);
    }
}
