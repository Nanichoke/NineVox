//! Ghi thử WAV. Chạy trên luồng riêng, nhận mẫu qua ring buffer; audio thread không chạm tới file.

use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use crate::audio::ring_buffer::Consumer;
use crate::audio::stats::SAMPLE_RATE;
use crate::i18n::{Text, text};
use crate::logging::LocalTime;

pub const RECORD_SECONDS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordKind {
    /// Đúng tiếng gửi tới đầu ra, một file.
    Output,
    /// Cùng một đoạn nói thành hai file: tiếng gốc và tiếng đã xử lý.
    Compare,
}

impl RecordKind {
    /// Đuôi tên của từng file, theo thứ tự kênh trong ring.
    fn tags(self) -> &'static [&'static str] {
        match self {
            Self::Output => &[""],
            Self::Compare => &["-goc", "-daxuly"],
        }
    }
}

#[derive(Clone, Debug)]
pub enum RecordStatus {
    Idle,
    Recording { seconds: f32 },
    Done(Recorded),
    Failed(Text),
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub paths: Vec<PathBuf>,
    pub seconds: f32,
    /// Dừng sớm vì đường tiếng dừng giữa chừng.
    pub partial: bool,
}

impl Recorded {
    pub fn names(&self) -> String {
        let names: Vec<_> = self.paths.iter().map(|p| p.display().to_string()).collect();
        names.join(" | ")
    }
}

/// Tạo file mới có timestamp; `create_new` bảo đảm không bao giờ ghi đè file cũ.
pub(crate) fn create_unique(
    dir: &Path,
    stamp: &str,
    tag: &str,
) -> std::io::Result<(File, PathBuf)> {
    fs::create_dir_all(dir)?;
    let mut attempt = 1;
    loop {
        let suffix = if attempt == 1 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let path = dir.join(format!("ninevox-{stamp}{tag}{suffix}.wav"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && attempt < 1000 => attempt += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Ghi đúng `frames` mẫu mono 16-bit PCM 48 kHz cho mỗi file, hoặc ít hơn nếu `stop` được bật giữa
/// chừng. Ring chứa các kênh xen kẽ; `finish` xử lý từng block của từng kênh trước khi ghi.
#[allow(clippy::too_many_arguments)]
pub fn record(
    dir: &Path,
    kind: RecordKind,
    frames: usize,
    rx: &mut Consumer,
    tap: &AtomicBool,
    stop: &AtomicBool,
    mut finish: impl FnMut(usize, &mut [f32]),
    mut progress: impl FnMut(f32),
) -> Result<Recorded, Text> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let stamp = LocalTime::now().file_stamp();
    let (mut writers, mut paths) = (Vec::new(), Vec::new());
    for tag in kind.tags() {
        let (file, path) = create_unique(dir, &stamp, tag).map_err(|e| {
            text!(
                "Không tạo được file trong {}: {e}",
                "Could not create a file in {}: {e}",
                dir.display()
            )
        })?;
        let writer = hound::WavWriter::new(BufWriter::new(file), spec)
            .map_err(|e| text!("Lỗi ghi {}: {e}", "Error writing {}: {e}", path.display()))?;
        writers.push(writer);
        paths.push(path);
    }
    let fail = |e: hound::Error| {
        text!(
            "Lỗi ghi WAV trong {}: {e}",
            "Error writing the WAV file in {}: {e}",
            dir.display()
        )
    };
    let channels = writers.len();

    // Bỏ mẫu sót lại từ lần ghi trước rồi mới mở vòi.
    rx.discard(usize::MAX);
    tap.store(true, Relaxed);
    let mut block = [0.0f32; 1024];
    let mut one = [0.0f32; 1024];
    let mut done = 0;
    let mut last_data = Instant::now();
    while done < frames {
        let want = block.len().min((frames - done) * channels);
        // Bên ghi luôn đẩy trọn nhóm kênh, nên số mẫu lấy ra luôn chia hết cho số kênh.
        let n = rx.pop_slice(&mut block[..want]) / channels;
        if n == 0 {
            if stop.load(Relaxed) || last_data.elapsed() > Duration::from_secs(3) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        last_data = Instant::now();
        for (channel, writer) in writers.iter_mut().enumerate() {
            let one = &mut one[..n];
            for (i, v) in one.iter_mut().enumerate() {
                *v = block[i * channels + channel];
            }
            finish(channel, one);
            for s in one {
                let v = (s.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
                writer.write_sample(v).map_err(fail)?;
            }
        }
        done += n;
        progress(done as f32 / SAMPLE_RATE as f32);
    }
    tap.store(false, Relaxed);
    for writer in writers {
        writer.finalize().map_err(fail)?;
    }
    Ok(Recorded {
        paths,
        seconds: done as f32 / SAMPLE_RATE as f32,
        partial: done < frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::ring_buffer::ring_buffer;
    use crate::test_util::TempDir;

    #[test]
    fn records_exact_length_and_content() {
        let dir = TempDir::new("rec-exact");
        let (mut tx, mut rx) = ring_buffer(8192);
        tx.push_slice(&[0.9; 100]); // Mẫu cũ, phải bị bỏ.
        let (tap, stop) = (AtomicBool::new(false), AtomicBool::new(false));
        let done = std::thread::scope(|s| {
            s.spawn(|| {
                while !tap.load(Relaxed) {
                    std::thread::yield_now();
                }
                let mut left = 6000;
                while left > 0 {
                    left -= tx.push_slice(&vec![0.5; left.min(480)]);
                }
            });
            record(
                &dir.0,
                RecordKind::Output,
                5000,
                &mut rx,
                &tap,
                &stop,
                |_, _| {},
                |_| {},
            )
            .unwrap()
        });
        assert!(!done.partial);
        assert!(!tap.load(Relaxed));
        let mut reader = hound::WavReader::open(&done.paths[0]).unwrap();
        assert_eq!(reader.spec().sample_rate, 48_000);
        assert_eq!(reader.spec().channels, 1);
        let samples: Vec<i16> = reader.samples().map(Result::unwrap).collect();
        assert_eq!(samples.len(), 5000);
        assert!(samples.iter().all(|s| *s == 16384));
    }

    #[test]
    fn compare_writes_two_aligned_files() {
        let dir = TempDir::new("rec-ab");
        let (mut tx, mut rx) = ring_buffer(8192);
        let (tap, stop) = (AtomicBool::new(false), AtomicBool::new(false));
        let done = std::thread::scope(|s| {
            s.spawn(|| {
                while !tap.load(Relaxed) {
                    std::thread::yield_now();
                }
                let pairs: Vec<f32> = (0..6000).map(|i| i as f32 / 6000.0).collect();
                tx.push_slice(&pairs);
            });
            record(
                &dir.0,
                RecordKind::Compare,
                3000,
                &mut rx,
                &tap,
                &stop,
                |channel, block| {
                    if channel == 1 {
                        block.iter_mut().for_each(|v| *v = -*v);
                    }
                },
                |_| {},
            )
            .unwrap()
        });
        assert_eq!(done.paths.len(), 2);
        let read = |i: usize| -> Vec<i16> {
            let mut r = hound::WavReader::open(&done.paths[i]).unwrap();
            r.samples().map(Result::unwrap).collect()
        };
        let (dry, wet) = (read(0), read(1));
        assert_eq!((dry.len(), wet.len()), (3000, 3000));
        for (i, (d, w)) in dry.iter().zip(&wet).enumerate() {
            let expected = |k: usize| k as f32 / 6000.0 * 32_767.0;
            assert!((f32::from(*d) - expected(2 * i)).abs() < 1.0);
            assert!((f32::from(*w) + expected(2 * i + 1)).abs() < 1.0);
        }
    }

    #[test]
    fn stop_midway_leaves_valid_partial_file() {
        let dir = TempDir::new("rec-partial");
        let (_tx, mut rx) = ring_buffer(64);
        let (tap, stop) = (AtomicBool::new(false), AtomicBool::new(true));
        let done = record(
            &dir.0,
            RecordKind::Output,
            5000,
            &mut rx,
            &tap,
            &stop,
            |_, _| {},
            |_| {},
        )
        .unwrap();
        assert!(done.partial);
        assert_eq!(hound::WavReader::open(&done.paths[0]).unwrap().len(), 0);
    }

    #[test]
    fn never_overwrites_existing_file() {
        let dir = TempDir::new("rec-unique");
        let (_, a) = create_unique(&dir.0, "20260101-000000", "").unwrap();
        let (_, b) = create_unique(&dir.0, "20260101-000000", "").unwrap();
        assert_ne!(a, b);
    }
}
