//! Kiểm chứng ghi soundtest bằng micro thật, qua đúng `Session` mà giao diện dùng.
//!
//! ```text
//! soundtest_check ghi     # ba lần ghi: 10 giây, 30 giây, và dừng sớm; khoảng một phút
//! soundtest_check duong   # đổi profile, ghi A/B và nghe thử trong lúc ghi soundtest; khoảng 40 giây
//! ```
//!
//! Dùng bản sao cấu hình trong `target\soundtest-check`, nên cấu hình thật không bị chạm. Luôn Mute: đầu ra chỉ nhận im
//! lặng. File ghi được nằm trong thư mục đó cho tới khi bạn xóa; đó là tiếng thật trong phòng.
//!
//! Công cụ tự thu cùng micro song song bằng luồng RAW (chỉ trong RAM) rồi so từng mẫu với file. Khớp hết nghĩa là file
//! chỉ khác micro ở Input gain: không normalize, không khử noise, không mất mẫu.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ninevox::audio::devices::ComGuard;
use ninevox::audio::engine::Status;
use ninevox::audio::stats::{Stats, db_to_linear};
use ninevox::config;
use ninevox::recording::{RecordKind, RecordStatus};
use ninevox::session::{MonitorView, Session};
use ninevox::soundtest::{self, Take};
use wasapi::{
    AudioClientProperties, DeviceEnumerator, Direction, SampleType, StreamMode, StreamOption,
    WaveFormat,
};

type Check = Result<(), String>;

/// Tiếng RAW của micro, mọi kênh xen kẽ, từ lúc bắt đầu tới khi `stop`. Kèm số kênh.
fn reference(id: &str, ready: &mpsc::Sender<()>, stop: &AtomicBool) -> (Vec<f32>, usize) {
    let _com = ComGuard::new().expect("COM");
    let device = DeviceEnumerator::new().unwrap().get_device(id).unwrap();
    let mut client = device.get_iaudioclient().unwrap();
    let raw = AudioClientProperties::new().set_option(StreamOption::Raw);
    client.set_properties(raw).unwrap();
    let mix = client.get_mixformat().unwrap();
    let channels = usize::from(mix.get_nchannels());
    let mask = Some(mix.get_dwchannelmask());
    let format = WaveFormat::new(32, 32, SampleType::Float, 48_000, channels, mask);
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: 1_000_000,
    };
    client
        .initialize_client(&format, Direction::Capture, mode, None)
        .unwrap();
    let event = client.set_get_eventhandle().unwrap();
    let capture = client.get_audiocaptureclient().unwrap();
    let mut bytes = vec![0u8; 48_000 * channels * 4];
    let mut out = Vec::with_capacity(48_000 * 120 * channels);
    client.start_stream().unwrap();
    let _ = ready.send(());
    while !stop.load(Relaxed) {
        let _ = event.wait_for_event(100);
        while capture.get_next_packet_size().unwrap().unwrap_or(0) > 0 {
            let (n, _) = capture.read_from_device(&mut bytes).unwrap();
            let samples = bytes[..n as usize * channels * 4].as_chunks::<4>().0;
            out.extend(samples.iter().map(|b| f32::from_le_bytes(*b)));
        }
    }
    let _ = client.stop_stream();
    (out, channels)
}

/// So file với tiếng thu song song đã nhân Input gain, mọi kênh. Trả về số mẫu khác nhau.
fn compare(samples: &[i32], reference: &(Vec<f32>, usize), gain: f32) -> Option<usize> {
    let (reference, channels) = reference;
    let expected: Vec<i32> = reference
        .iter()
        .map(|v| (f64::from(v * gain) * 8_388_608.0).round() as i32)
        .collect();
    let head = samples.get(..480)?;
    // Đoạn đầu có thể trùng ở nhiều chỗ khi nền rất im: lấy chỗ khớp nhất.
    let starts = (0..expected.len().checked_sub(480)?).step_by(*channels);
    let matches = starts.filter(|at| expected[*at..].starts_with(head));
    let differing = matches.map(|at| {
        let same = expected[at..].iter().zip(samples);
        let checked = same.len();
        same.filter(|(a, b)| a != b).count() + samples.len() - checked
    });
    differing.min()
}

fn describe(take: &Take, reference: &(Vec<f32>, usize), gain: f32) -> Check {
    let bytes = std::fs::read(&take.path).map_err(|e| e.to_string())?;
    let mut reader = hound::WavReader::open(&take.path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let samples: Vec<i32> = reader.samples().map(Result::unwrap).collect();
    let channels = usize::from(spec.channels);
    let frames = samples.len() / channels;
    println!("  {}", take.file_name());
    println!(
        "  file: {} Hz, {}-bit {:?}, {} kênh ({:?}), {frames} khung = {:.3} giây, {} byte",
        spec.sample_rate,
        spec.bits_per_sample,
        spec.sample_format,
        spec.channels,
        take.channels,
        frames as f64 / 48_000.0,
        bytes.len()
    );
    let full = 8_388_608.0f64;
    let peak = samples
        .iter()
        .map(|s| f64::from(s.abs()))
        .fold(0.0, f64::max)
        / full;
    let power = samples.iter().map(|s| (f64::from(*s) / full).powi(2));
    let rms = (power.sum::<f64>() / samples.len() as f64).sqrt();
    let level = take.level.ok_or("file im lặng tuyệt đối")?;
    let (peak, rms) = (20.0 * peak.log10(), 20.0 * rms.log10());
    println!(
        "  đỉnh/RMS app báo {:.2} / {:.2} dBFS, tính lại từ file {peak:.2} / {rms:.2} dBFS",
        level.peak_db, level.rms_db
    );
    let window = |r: std::ops::Range<usize>| {
        let part = &samples
            [(r.start * channels).min(samples.len())..(r.end * channels).min(samples.len())];
        20.0 * (part.iter().map(|s| f64::from(s.abs())).fold(1.0, f64::max) / full).log10()
    };
    println!(
        "  đỉnh 50 ms đầu {:.1}, 0,5 giây đầu {:.1}, 50 ms cuối {:.1} dBFS",
        window(0..2400),
        window(0..24_000),
        window(frames.saturating_sub(2400)..frames)
    );
    if channels == 2 {
        let (mut ll, mut rr, mut lr, mut differ) = (0.0f64, 0.0, 0.0, 0);
        for [l, r] in samples.as_chunks::<2>().0 {
            let (a, b) = (f64::from(*l), f64::from(*r));
            (ll, rr, lr) = (ll + a * a, rr + b * b, lr + a * b);
            differ += usize::from(l != r);
        }
        println!(
            "  hai kênh: {differ} / {frames} khung khác nhau, phải so với trái {:+.2} dB, tương quan {:.3}",
            10.0 * (rr / ll).log10(),
            lr / (ll * rr).sqrt()
        );
    }
    let different = compare(&samples, reference, gain);
    println!(
        "  luồng RAW {}, limiter giảm {:.2} dB, mất mẫu {}, kết thúc {:?}; so với micro thu song song: {}",
        take.bypasses_windows,
        take.limited_db.abs(),
        take.gaps,
        take.ending,
        match different {
            Some(n) => format!("{n} / {} mẫu khác", samples.len()),
            None => "không tìm thấy đoạn trùng".into(),
        }
    );
    let good = (spec.sample_rate, spec.bits_per_sample) == (48_000, 24)
        && spec.channels == take.channels.count()
        && take.bypasses_windows
        && (f64::from(level.peak_db) - peak).abs() < 0.01
        && (f64::from(level.rms_db) - rms).abs() < 0.01
        && (take.limited_db > 0.0 || different == Some(0));
    good.then_some(())
        .ok_or("file không đúng như app báo".into())
}

fn counters(name: &str, s: &Stats, delay_ms: f32) -> u64 {
    let all = [
        ("underrun", &s.underruns),
        ("đầu ra cạn", &s.device_dry),
        ("overrun", &s.overruns),
        ("bỏ mẫu", &s.dropped_samples),
        ("mic mất gói", &s.capture_glitches),
        ("chặn đỉnh", &s.clipped_samples),
    ];
    let values = all.map(|(name, v)| (name, v.load(Relaxed)));
    let text: Vec<_> = values.iter().map(|(n, v)| format!("{n} {v}")).collect();
    println!("{name}: {delay_ms:.1} ms, {}", text.join(", "));
    values.iter().map(|(_, v)| v).sum()
}

/// In số đếm của đường gửi đi, và của nhánh nghe thử nếu đang nghe. Trả về tổng số lần ngắt và mất mẫu.
fn report(when: &str, s: &Session) -> u64 {
    let main = s.stats().expect("đường tiếng đang chạy");
    let mut bad = counters(
        &format!("{when}, đường gửi đi"),
        main,
        main.latency().total(),
    );
    if let (MonitorView::Listening(_), Some(ears)) = (s.monitor(), s.monitor_stats()) {
        let delay = main.monitor_latency(ears).total();
        bad += counters(&format!("{when}, nghe thử"), ears, delay);
    }
    bad
}

/// Gọi `poll` đều như giao diện, tới khi `done` hoặc hết giờ.
fn wait(s: &mut Session, limit: Duration, mut done: impl FnMut(&Session) -> bool) -> Check {
    let end = Instant::now() + limit;
    while !done(s) {
        if Instant::now() > end {
            return Err("quá thời gian chờ".into());
        }
        if let Status::Error(e) = s.status() {
            return Err(e.to_string());
        }
        std::thread::sleep(Duration::from_millis(20));
        s.poll(false);
    }
    Ok(())
}

fn running(s: &Session) -> bool {
    matches!(s.status(), Status::Running { .. })
}

fn rest(s: &mut Session, seconds: f32) -> Check {
    let end = Instant::now() + Duration::from_secs_f32(seconds);
    wait(s, Duration::from_secs(600), |_| Instant::now() >= end)
}

fn open(data: &Path) -> Result<Session, String> {
    let _ = std::fs::remove_dir_all(data);
    std::fs::create_dir_all(data.join("data")).map_err(|e| e.to_string())?;
    std::fs::copy(config::config_path(), data.join("data/config.json"))
        .map_err(|e| e.to_string())?;
    // SAFETY: chưa có luồng nào khác chạy lúc này.
    unsafe { std::env::set_var("NINEVOX_DATA_DIR", data) };
    let mut s = Session::open(config::config_path(), || {});
    s.set_muted(true);
    let names: Vec<_> = s.config.profiles.iter().map(|p| p.name.clone()).collect();
    println!("config version {}, profile: {names:?}", s.config.version);
    Ok(s)
}

fn takes(s: &mut Session) -> Check {
    let profile = s
        .soundtest_profile()
        .ok_or("không có profile soundtest")?
        .id;
    s.apply_profile(profile);
    let d = &s.config.dsp;
    println!(
        "khử noise {}, gate {}, giảm ù {}, compressor {}, EQ {:?} {:?}, limiter {} dB, Input gain {} dB, Output gain {} dB, {:?}",
        d.denoise.enabled,
        d.gate.enabled,
        d.high_pass.enabled,
        d.compressor.enabled,
        d.eq.preset,
        d.eq.tone,
        d.limiter.ceiling_db,
        d.input_gain_db,
        d.output_gain_db,
        s.config.latency_mode
    );
    let gain = db_to_linear(d.input_gain_db);
    let input = s.config.input.clone().ok_or("chưa chọn micro")?.id;
    s.start();
    wait(s, Duration::from_secs(10), running)?;
    let stop = AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    let (done, reference) = std::thread::scope(|scope| {
        let thread = scope.spawn(|| reference(&input, &tx, &stop));
        let _ = rx.recv();
        let result = (|| {
            let mut done = Vec::new();
            for (seconds, stop_at) in [(10, None), (30, None), (60, Some(4.0))] {
                let asked = Instant::now();
                s.record_soundtest(seconds, "kiểm chứng");
                let busy = |s: &Session| s.soundtest_status().is_busy();
                let recording = |s: &Session| {
                    matches!(s.soundtest_status(), soundtest::Status::Recording { .. })
                };
                wait(s, Duration::from_secs(5), recording)?;
                let countdown = asked.elapsed().as_secs_f32();
                if let Some(at) = stop_at {
                    rest(s, at)?;
                    s.stop_soundtest();
                }
                wait(s, Duration::from_secs(70), |s| !busy(s))?;
                match s.soundtest_status() {
                    soundtest::Status::Done(take) => done.push((seconds, countdown, *take)),
                    other => return Err(format!("{other:?}")),
                }
            }
            Ok(done)
        })();
        stop.store(true, Relaxed);
        (result, thread.join().unwrap())
    });
    let mut result = Ok(());
    for (seconds, countdown, take) in done? {
        println!("Chọn {seconds} giây, bắt đầu ghi sau {countdown:.2} giây");
        if let Err(e) = describe(&take, &reference, gain) {
            result = Err(e);
        }
    }
    report("Cuối phiên", s);
    result
}

fn main_path(s: &mut Session) -> Check {
    let id = |s: &Session, name: &str| {
        let mut profiles = s.config.profiles.iter();
        profiles.find(|p| p.name == name).map(|p| p.id)
    };
    s.config.monitor.volume_db = -40.0;
    s.apply_profile(id(s, "Game").ok_or("không có profile Game")?);
    println!("độ trễ {:?}", s.config.latency_mode);
    s.start();
    wait(s, Duration::from_secs(10), running)?;
    s.set_monitor(true);
    wait(s, Duration::from_secs(10), |s| {
        matches!(s.monitor(), MonitorView::Listening(_))
    })?;
    rest(s, 6.0)?;
    let mut sent = 0.0f32;
    report("Chưa ghi", s);

    // Ở profile Game file phải nói rõ là đã xử lý; ở profile soundtest thì luồng RAW mở thêm bên cạnh. Đổi profile liên
    // tục trong lúc ghi: thông số đã chốt lúc bấm nút, và đường gửi đi không được ngắt.
    let all: Vec<u32> = s.config.profiles.iter().map(|p| p.id).collect();
    let faithful = s.soundtest_profile().ok_or("không có profile soundtest")?;
    for (id, name) in [
        (all[1], "Game".to_owned()),
        (faithful.id, faithful.name.clone()),
    ] {
        s.apply_profile(id);
        s.record_soundtest(10, "");
        rest(s, 0.5)?;
        for id in all.iter().cycle().take(16) {
            s.apply_profile(*id);
            rest(s, 0.5)?;
            sent = sent.max(s.stats().unwrap().output_rms.load());
        }
        s.stop_soundtest();
        wait(s, Duration::from_secs(5), |s| {
            !s.soundtest_status().is_busy()
        })?;
        let soundtest::Status::Done(take) = s.soundtest_status() else {
            return Err("ghi soundtest thất bại".into());
        };
        println!(
            "Ghi ở profile {name}: {:.1} giây, {:?}, luồng RAW {}, khâu {:?}, mất mẫu {}",
            take.seconds, take.channels, take.bypasses_windows, take.stages, take.gaps
        );
        report("Sau khi ghi", s);
    }

    s.apply_profile(all[1]);
    s.record(RecordKind::Compare);
    wait(s, Duration::from_secs(15), |s| {
        matches!(
            s.record_status(),
            RecordStatus::Done(_) | RecordStatus::Failed(_)
        )
    })?;
    let RecordStatus::Done(done) = s.record_status() else {
        return Err("ghi A/B thất bại".into());
    };
    for path in &done.paths {
        let r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
        println!("A/B: {:?}, {} mẫu", r.spec(), r.duration());
    }
    sent = sent.max(s.stats().unwrap().output_rms.load());
    println!("mức lớn nhất gửi tới CABLE khi Mute: {sent}");
    let bad = report("Cuối phiên", s);
    (bad == 0 && sent == 0.0)
        .then_some(())
        .ok_or("có ngắt tiếng hoặc có tiếng lọt sang CABLE".into())
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let data = PathBuf::from("target").join(format!("soundtest-check-{mode}"));
    let data = std::path::absolute(data).unwrap();
    let result = open(&data).and_then(|mut s| {
        let result = match mode.as_str() {
            "ghi" => takes(&mut s),
            "duong" => main_path(&mut s),
            _ => Err("dùng: soundtest_check ghi | duong".into()),
        };
        s.close();
        result
    });
    match result {
        Ok(()) => println!("ĐẠT. File nằm trong {}", data.display()),
        Err(e) => {
            println!("KHÔNG ĐẠT: {e}");
            std::process::exit(1);
        }
    }
}
