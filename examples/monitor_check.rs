//! Kiểm chứng nghe thử trực tiếp trên thiết bị thật, bằng cách thu loopback ở tai nghe và ở cáp ảo.
//!
//! ```text
//! monitor_check "<micro>" "<đầu ra>" "<tai nghe>" "<thiết bị phát thứ hai>"
//! monitor_check "CABLE Output" "<đầu ra không dùng>" "<tai nghe>" "<thiết bị phát thứ hai>" "CABLE Input"
//! monitor_check muted "<micro>" "<đầu ra>" "<tai nghe>" "<thiết bị phát thứ hai>" [low]
//! monitor_check watch "<micro>" "<đầu ra>" "<tai nghe>" <giây>
//! ```
//!
//! `muted` làm mọi thao tác của người dùng trong lúc đường gửi đi luôn Mute, nên chạy được cả khi đang gọi
//! Discord. `watch` chỉ bật nghe thử rồi in trạng thái, để rút hoặc tắt tai nghe trong lúc chạy; đường gửi đi luôn
//! Mute. Hai lệnh đầu gửi tiếng ra đầu ra thật sự, nên từ chối chạy khi đầu ra hoặc tham số thứ năm là cáp mà có ứng
//! dụng đang thu từ cáp. Lúc đó dùng một đầu ra không ai nghe, ví dụ "Steam Streaming Speakers".
//!
//! Tham số thứ năm là nơi phát một nhiễu trắng nhỏ (-57 dBFS) làm tín hiệu biết trước, thay cho tiếng
//! phòng có thể im hoàn toàn. Loopback nằm sau âm lượng Windows nên chỉ so mức tương đối.
//!
//! Dùng thư mục dữ liệu tạm: không chạm tới cấu hình đang dùng. Âm thanh chỉ nằm trong RAM.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use ninevox::audio::devices::{ComGuard, DeviceInfo, list_devices};
use ninevox::audio::engine::Status;
use ninevox::audio::latency::LatencyMode;
use ninevox::audio::stats::linear_to_db;
use ninevox::dsp::settings::{BandKind, DspSettings};
use ninevox::session::{MonitorView, Session, to_ref};
use wasapi::{
    DeviceEnumerator, Direction, SampleType, SessionState, StreamMode, WasapiError, WaveFormat,
};

const RATE: usize = 48_000;

fn find(devices: &[DeviceInfo], text: &str) -> Result<DeviceInfo, String> {
    let hit = devices
        .iter()
        .find(|d| d.name.to_lowercase().contains(&text.to_lowercase()));
    hit.cloned()
        .ok_or_else(|| format!("không có thiết bị nào chứa \"{text}\""))
}

/// Có ứng dụng nào đang thu từ cáp không.
fn cable_is_used(inputs: &[DeviceInfo]) -> Result<bool, WasapiError> {
    for cable in inputs.iter().filter(|d| d.name.contains("CABLE Output")) {
        let device = DeviceEnumerator::new()?.get_device(&cable.id)?;
        let sessions = device
            .get_iaudiosessionmanager()?
            .get_audiosessionenumerator()?;
        for i in 0..sessions.get_count()? {
            if matches!(sessions.get_session(i)?.get_state()?, SessionState::Active) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

struct Heard {
    start_100ns: u64,
    samples: Vec<f32>,
}

fn listen(id: &str, done: &AtomicBool) -> Result<Heard, WasapiError> {
    let _com = ComGuard::new().expect("COM");
    let mut client = DeviceEnumerator::new()?
        .get_device(id)?
        .get_iaudioclient()?;
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
    let mode = StreamMode::PollingShared {
        autoconvert: true,
        buffer_duration_hns: 2_000_000,
    };
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    let capture = client.get_audiocaptureclient()?;
    let mut bytes = vec![0u8; client.get_buffer_size()? as usize * 8];
    client.start_stream()?;
    let mut heard = Heard {
        start_100ns: 0,
        samples: Vec::new(),
    };
    while !done.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(5));
        while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            let (n, info) = capture.read_from_device(&mut bytes)?;
            if heard.samples.is_empty() {
                heard.start_100ns = info.timestamp;
            }
            for frame in bytes[..n as usize * 8].as_chunks::<8>().0 {
                heard
                    .samples
                    .push(f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]));
            }
        }
    }
    Ok(heard)
}

/// Phát nhiễu trắng nhỏ, lặp lại được, cho tới khi `done`.
fn play_noise(id: &str, done: &AtomicBool) -> Result<(), WasapiError> {
    let _com = ComGuard::new().expect("COM");
    let mut client = DeviceEnumerator::new()?
        .get_device(id)?
        .get_iaudioclient()?;
    let format = WaveFormat::new(32, 32, SampleType::Float, RATE, 2, None);
    let mode = StreamMode::PollingShared {
        autoconvert: true,
        buffer_duration_hns: 1_000_000,
    };
    client.initialize_client(&format, Direction::Render, mode, None)?;
    let render = client.get_audiorenderclient()?;
    let mut seed = 0x1234_5678u32;
    let mut started = false;
    while !done.load(Relaxed) {
        let n = client.get_available_space_in_frames()? as usize;
        let mut bytes = Vec::with_capacity(n * 8);
        for _ in 0..n {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let v = ((f64::from(seed) / f64::from(u32::MAX) - 0.5) * 0.005) as f32;
            bytes.extend_from_slice(&v.to_le_bytes());
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        if n > 0 {
            render.write_to_device(&bytes, None)?;
        }
        if !started {
            client.start_stream()?;
            started = true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    client.stop_stream()
}

/// Thu cùng lúc ở nhiều thiết bị phát.
fn hear<const N: usize>(ids: [&str; N], seconds: f32) -> Result<[Heard; N], String> {
    let done = Arc::new(AtomicBool::new(false));
    let threads = ids.map(|id| {
        let (id, done) = (id.to_owned(), done.clone());
        std::thread::spawn(move || listen(&id, &done).map_err(|e| e.to_string()))
    });
    std::thread::sleep(Duration::from_secs_f32(seconds));
    done.store(true, Relaxed);
    let mut heard = Vec::new();
    for t in threads {
        heard.push(t.join().expect("luồng nghe")?);
    }
    heard.try_into().map_err(|_| "thiếu thiết bị".into())
}

fn rms_db(x: &[f32]) -> f32 {
    let mean = x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / x.len().max(1) as f64;
    linear_to_db(mean.sqrt() as f32)
}

/// (tương quan, mức của `a` so với `b` theo dB, `a` trễ hơn `b` bao nhiêu ms). Trung vị của các đoạn
/// 0,25 giây: hai thiết bị lệch clock nên đoạn dài hơn sẽ trôi khỏi nhau.
fn compare(a: &Heard, b: &Heard) -> Option<(f64, f64, f64)> {
    const N: usize = RATE / 4;
    const LAG: i64 = RATE as i64 / 10;
    let shift = ((a.start_100ns as f64 - b.start_100ns as f64) * RATE as f64 / 1e7).round() as i64;
    let mut found = Vec::new();
    let mut at = RATE / 2;
    while at + N < a.samples.len() {
        let x = &a.samples[at..at + N];
        let ex: f64 = x.iter().map(|v| f64::from(*v).powi(2)).sum();
        let mut best = (-1.0, 0.0, 0.0);
        for lag in -LAG..LAG {
            let from = at as i64 + shift - lag;
            let Some(y) = usize::try_from(from)
                .ok()
                .and_then(|f| b.samples.get(f..f + N))
            else {
                continue;
            };
            let (mut dot, mut ey) = (0.0f32, 0.0f32);
            for (x, y) in x.iter().zip(y) {
                dot += x * y;
                ey += y * y;
            }
            let (dot, ey) = (f64::from(dot), f64::from(ey));
            let r = dot / (ex * ey).sqrt().max(1e-30);
            if r > best.0 {
                best = (
                    r,
                    20.0 * (dot / ey.max(1e-30)).max(1e-9).log10(),
                    lag as f64 / 48.0,
                );
            }
        }
        found.push(best);
        at += N;
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.get(found.len() / 2).copied()
}

struct Bench {
    s: Session,
    failed: u32,
    counters: [u64; 5],
}

impl Bench {
    fn wait(&mut self, what: &str, done: impl Fn(&Session) -> bool) -> Result<f32, String> {
        let started = Instant::now();
        while !done(&self.s) {
            self.s.poll(false);
            if started.elapsed() > Duration::from_secs(8) {
                return Err(format!(
                    "{what}: quá lâu, {:?}, {:?}",
                    self.s.status(),
                    self.s.monitor()
                ));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(started.elapsed().as_secs_f32() * 1000.0)
    }

    fn settle(&mut self, seconds: f32) {
        let started = Instant::now();
        while started.elapsed().as_secs_f32() < seconds {
            self.s.poll(false);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn check(&mut self, ok: bool, text: String) {
        self.failed += u32::from(!ok);
        println!("{} {text}", if ok { "[ĐẠT]" } else { "[SAI]" });
        // Đường chính không được ngắt vì bất cứ bước nào ở trên.
        let now = self.main_counters();
        if now != self.counters {
            self.failed += 1;
            println!(
                "[SAI] đường chính bị ngắt ở bước này: {:?} -> {now:?}",
                self.counters
            );
            self.counters = now;
        }
    }

    /// underrun, đầu ra cạn, overrun, mẫu bỏ, mic mất gói.
    fn main_counters(&self) -> [u64; 5] {
        self.s.stats().map_or([0; 5], |s| {
            [
                &s.underruns,
                &s.device_dry,
                &s.overruns,
                &s.dropped_samples,
                &s.capture_glitches,
            ]
            .map(|c| c.load(Relaxed))
        })
    }

    /// Kéo thanh âm lượng qua lại như người dùng, mỗi khung hình một nấc, trong `seconds` giây.
    fn drag(&mut self, from: f32, to: f32, seconds: f32) {
        let started = Instant::now();
        while started.elapsed().as_secs_f32() < seconds {
            let t = started.elapsed().as_secs_f32() * std::f32::consts::TAU;
            self.s.config.monitor.volume_db = from + (to - from) * (0.5 - 0.5 * t.cos());
            self.s.poll(true);
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    fn set(&mut self, dsp: DspSettings, bypass: bool, volume: f32) {
        self.s.config.dsp = dsp;
        self.s.set_bypass(bypass);
        self.s.config.monitor.volume_db = volume;
        self.settle(0.6);
    }
}

fn listening(s: &Session) -> bool {
    matches!(s.monitor(), MonitorView::Listening(_))
}

/// Mọi thứ làm im tiếng nền đều tắt, để so được bằng chính tiếng phòng.
fn open_dsp() -> DspSettings {
    let mut dsp = DspSettings::default();
    dsp.denoise.enabled = false;
    dsp.gate.enabled = false;
    dsp.compressor.enabled = false;
    dsp.input_gain_db = 12.0;
    dsp
}

fn main() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let watch = args.first().is_some_and(|a| a == "watch");
    let muted = args.first().is_some_and(|a| a == "muted");
    if watch || muted {
        args.remove(0);
    }
    if args.len() < 4 {
        return Err("cần: <micro> <đầu ra> <tai nghe> <thiết bị thứ hai | số giây>".into());
    }
    let _com = ComGuard::new()?;
    let list = list_devices();
    let mic = find(&list.inputs, &args[0])?;
    let output = find(&list.outputs, &args[1])?;
    let headphones = find(&list.outputs, &args[2])?;
    let data = std::env::temp_dir().join(format!("ninevox-monitor-{}", std::process::id()));
    let mut s = Session::open(data.join("config.json"), || {});
    s.config.input = Some(to_ref(&mic));
    s.config.output = Some(to_ref(&output));
    s.config.monitor.device = Some(to_ref(&headphones));
    let mut b = Bench {
        s,
        failed: 0,
        counters: [0; 5],
    };
    b.wait("danh sách thiết bị", |s| s.devices().generation > 0)?;
    let result = if watch {
        let seconds = args[3].parse().map_err(|_| "số giây không hợp lệ")?;
        run_watch(&mut b, seconds)
    } else if muted {
        if args.get(4).is_some_and(|a| a == "low") {
            b.s.config.latency_mode = LatencyMode::Low;
        }
        let second = find(&list.outputs, &args[3])?;
        run_muted(&mut b, &headphones, &second)
    } else if [args.get(1), args.get(4)]
        .into_iter()
        .flatten()
        .filter_map(|name| find(&list.outputs, name).ok())
        .any(|d| d.name.contains("CABLE"))
        && cable_is_used(&list.inputs).map_err(|e| e.to_string())?
    {
        Err("có ứng dụng đang thu từ CABLE Output nên không gửi tiếng micro vào đó".into())
    } else {
        let second = find(&list.outputs, &args[3])?;
        let signal = args.get(4).map(|a| find(&list.outputs, a)).transpose()?;
        let done = Arc::new(AtomicBool::new(false));
        let player = signal.map(|d| {
            let done = done.clone();
            std::thread::spawn(move || play_noise(&d.id, &done).map_err(|e| e.to_string()))
        });
        let steady = player.is_some();
        let result = run_checks(&mut b, &output, &headphones, &second, steady);
        done.store(true, Relaxed);
        if let Some(Err(e)) = player.map(|p| p.join().expect("luồng phát")) {
            b.failed += 1;
            println!("[SAI] phát tín hiệu thử: {e}");
        }
        result
    };
    b.s.stop();
    let _ = std::fs::remove_dir_all(&data);
    result?;
    println!("{} mục sai", b.failed);
    if b.failed > 0 {
        Err("có mục sai".into())
    } else {
        Ok(())
    }
}

fn run_watch(b: &mut Bench, seconds: u64) -> Result<(), String> {
    b.s.set_muted(true);
    b.s.set_monitor(true);
    let started = Instant::now();
    let mut last = String::new();
    while started.elapsed().as_secs() < seconds {
        b.settle(0.05);
        let monitor = match b.s.monitor() {
            MonitorView::Listening(i) => format!("đang nghe {}", i.name),
            MonitorView::Failed(e) => format!("LỖI: {e}"),
            other => format!("{other:?}"),
        };
        let main = matches!(b.s.status(), Status::Running { .. });
        let line = format!(
            "đường chính chạy: {main}, ngắt {:?} | nghe thử: {monitor}",
            b.main_counters()
        );
        if line != last {
            println!("{:6.2}s {line}", started.elapsed().as_secs_f32());
            last = line;
        }
    }
    let rendered = b.s.stats().map_or(0, |s| s.rendered_frames.load(Relaxed));
    println!(
        "đầu ra chính đã phát {:.1} giây",
        rendered as f64 / RATE as f64
    );
    Ok(())
}

/// Cả dải +12 dB.
fn extreme_dsp() -> DspSettings {
    let mut dsp = open_dsp();
    let mut bands = dsp.eq.bands();
    for band in &mut bands {
        (band.enabled, band.kind, band.gain_db, band.q) = (true, BandKind::Peaking, 12.0, 0.5);
    }
    dsp.eq.edit_bands(bands);
    dsp
}

fn run_muted(b: &mut Bench, headphones: &DeviceInfo, second: &DeviceInfo) -> Result<(), String> {
    b.s.set_muted(true);
    b.s.config.dsp = open_dsp();
    b.s.config.monitor.volume_db = -30.0;
    b.settle(0.1);
    b.s.set_monitor(true);
    let ms = b.wait("bật khi đang dừng", listening)?;
    b.settle(1.5);
    b.counters = b.main_counters();
    let broken = |b: &Bench| b.s.monitor_stats().map_or(0, |s| s.interruptions());
    let sent = |b: &Bench| b.s.stats().map_or(1.0, |s| s.output_peak.take());
    let start = broken(b);
    sent(b);
    b.check(true, format!("bật khi đang dừng: nghe được sau {ms:.0} ms"));

    let (mut loud, mut quiet, mut denoised) = (open_dsp(), open_dsp(), open_dsp());
    loud.output_gain_db = 12.0;
    quiet.output_gain_db = -12.0;
    denoised.denoise.enabled = true;
    for (name, dsp, bypass, volume) in [
        ("A", open_dsp(), true, -30.0),
        ("B", open_dsp(), false, -30.0),
        ("EQ cực đoan", extreme_dsp(), false, -30.0),
        ("EQ về phẳng", open_dsp(), false, -30.0),
        ("bật khử noise", denoised, false, -30.0),
        ("Output gain +12", loud, false, -30.0),
        ("Output gain -12", quiet, false, -30.0),
        ("âm lượng nghe -40", open_dsp(), false, -40.0),
        ("âm lượng nghe -20", open_dsp(), false, -20.0),
    ] {
        b.set(dsp, bypass, volume);
        b.settle(0.9);
        let (own, new) = (sent(b), broken(b) - start);
        b.check(
            own == 0.0 && new == 0,
            format!("{name}: gửi đi đỉnh {own:e}, nghe thử ngắt {new} lần"),
        );
    }
    // Chuỗi mặc định có khử noise và gate, để tiếng phòng không thành tiếng ù lớn trong tai nghe.
    for volume in [0.0, 6.0, 12.0] {
        b.set(DspSettings::default(), false, volume);
        if let Some(s) = b.s.monitor_stats() {
            s.output_peak.take();
        }
        b.settle(0.9);
        let heard = b.s.monitor_stats().map_or(0.0, |s| s.output_peak.take());
        let (own, new) = (sent(b), broken(b) - start);
        b.check(
            own == 0.0 && new == 0 && heard <= 0.8914,
            format!(
                "âm lượng nghe {volume:+.0}: gửi đi đỉnh {own:e}, tai nghe đỉnh {:.1} dBFS, nghe thử ngắt {new} lần",
                linear_to_db(heard)
            ),
        );
    }
    b.drag(0.0, 12.0, 4.0);
    let (own, new) = (sent(b), broken(b) - start);
    b.check(
        own == 0.0 && new == 0,
        format!(
            "kéo thanh 0 -> +12 -> 0 dB trong 4 giây: gửi đi đỉnh {own:e}, nghe thử ngắt {new} lần"
        ),
    );
    b.set(open_dsp(), false, -30.0);
    for device in [second, headphones] {
        b.s.config.monitor.device = Some(to_ref(device));
        b.settle(0.05);
        let ms = b.wait(
            "đổi thiết bị",
            |s| matches!(s.monitor(), MonitorView::Listening(i) if i.name == device.name),
        )?;
        b.settle(2.0);
        let new = broken(b) - start;
        b.check(
            new == 0,
            format!("đổi thiết bị sau {ms:.0} ms, nghe thử ngắt {new} lần"),
        );
    }
    for _ in 0..10 {
        b.s.toggle_monitor();
        b.settle(0.35);
    }
    b.settle(1.5);
    let (own, new) = (sent(b), broken(b) - start);
    b.check(
        own == 0.0 && new == 0 && listening(&b.s),
        format!("bật/tắt liên tục 10 lần: gửi đi đỉnh {own:e}, nghe thử ngắt {new} lần"),
    );
    if let Some((main, ear)) = b.s.stats().zip(b.s.monitor_stats()) {
        println!(
            "      tới CABLE {:.1} ms, tới tai nghe {:.1} ms",
            main.latency().total(),
            main.monitor_latency(ear).total()
        );
    }
    Ok(())
}

fn run_checks(
    b: &mut Bench,
    output: &DeviceInfo,
    headphones: &DeviceInfo,
    second: &DeviceInfo,
    steady: bool,
) -> Result<(), String> {
    let (cable, ears) = (output.id.as_str(), headphones.id.as_str());
    b.s.config.dsp = open_dsp();
    b.s.config.monitor.volume_db = -20.0;
    b.settle(0.1);

    b.s.set_monitor(true);
    let ms = b.wait("bật khi đang dừng", listening)?;
    b.check(
        b.s.is_active(),
        format!("bật khi đang dừng: tự Start và nghe được sau {ms:.0} ms"),
    );
    b.settle(1.5);
    // Số liệu lúc hai thiết bị vừa mở không tính.
    b.counters = b.main_counters();

    // Âm lượng Windows của tai nghe cộng vào mọi mức đo: bước A làm mốc cho các bước sau.
    let mut windows_db = None;
    for (bypass, name) in [(true, "A"), (false, "B")] {
        b.set(open_dsp(), bypass, -20.0);
        let [h, c] = hear([ears, cable], 3.0)?;
        let (r, gain, lag) = compare(&h, &c).ok_or("thiếu mẫu")?;
        let windows = *windows_db.get_or_insert(gain + 20.0);
        let ok = r > 0.95 && (gain + 20.0 - windows).abs() < 1.0;
        b.check(ok, format!("{name}: tai nghe = CABLE (tương quan {r:.3}), mức {gain:+.1} dB (đặt -20, Windows {windows:+.1}), lệch {lag:+.1} ms; CABLE {:.1} dB", rms_db(&c.samples)));
    }

    // Mức do NineVox ghi ra (trước âm lượng Windows) và mức thu được ở cả hai đầu. `steady`: tín hiệu thử không đổi
    // mức, nên tiếng ở CABLE cũng phải đứng yên.
    let windows = windows_db.unwrap_or(0.0);
    let mut first = None;
    for volume in [-5.0f32, 0.0, 6.0, 12.0] {
        b.set(open_dsp(), false, volume);
        let peaks = |b: &Bench| {
            let take = |s: &ninevox::audio::stats::Stats| linear_to_db(s.output_peak.take());
            (
                b.s.stats().map_or(0.0, take),
                b.s.monitor_stats().map_or(0.0, take),
            )
        };
        peaks(b);
        let [h, c] = hear([ears, cable], 2.0)?;
        let (sent, heard) = peaks(b);
        let (r, gain, _) = compare(&h, &c).ok_or("thiếu mẫu")?;
        let level = rms_db(&c.samples);
        let change = level - *first.get_or_insert(level);
        let ok = r > 0.95
            && (gain - f64::from(volume) - windows).abs() < 0.5
            && (!steady || change.abs() < 0.3);
        b.check(
            ok,
            format!(
                "âm lượng nghe {volume:+.0} dB: tai nghe so với CABLE {:+.2} dB (đã trừ Windows), tương quan {r:.3}; \
                 CABLE {level:.2} dB (đổi {change:+.2}); đỉnh NineVox ghi ra: CABLE {sent:.1}, tai nghe {heard:.1} dBFS",
                gain - windows
            ),
        );
    }
    let broken = |b: &Bench| b.s.monitor_stats().map_or(0, |s| s.interruptions());
    let before = broken(b);
    b.set(open_dsp(), false, 0.0);
    let ids = [ears.to_owned(), cable.to_owned()];
    let recorder = std::thread::spawn(move || hear([&ids[0], &ids[1]], 3.0));
    b.drag(0.0, 12.0, 3.0);
    let [_, c] = recorder.join().expect("luồng nghe")?;
    let (level, new) = (rms_db(&c.samples), broken(b) - before);
    let change = level - first.unwrap_or(level);
    b.check(
        new == 0 && (!steady || change.abs() < 0.3),
        format!("kéo thanh 0 -> +12 -> 0 dB trong 3 giây: CABLE đổi {change:+.2} dB, nghe thử ngắt {new} lần"),
    );
    b.set(open_dsp(), false, -5.0);

    b.s.set_muted(true);
    b.settle(0.8);
    let sent = |b: &Bench| b.s.stats().map_or(1.0, |s| s.output_peak.take());
    sent(b);
    let [h, c] = hear([ears, cable], 2.0)?;
    // NineVox phải gửi đúng 0. Loopback đi qua bộ trộn của Windows, nên chỉ đòi dưới -120 dBFS.
    let (own, mixed) = (
        sent(b),
        c.samples.iter().fold(0.0f32, |m, v| m.max(v.abs())),
    );
    b.check(
        own == 0.0 && mixed < 1e-6 && rms_db(&h.samples) > -90.0,
        format!(
            "Mute: NineVox gửi đỉnh {own:e}, loopback của CABLE {mixed:e}, tai nghe vẫn {:.1} dB",
            rms_db(&h.samples)
        ),
    );

    // EQ cực đoan: cả dải +12 dB, rồi về phẳng. Đang Mute nên chỉ tai nghe đổi.
    let [flat] = hear([ears], 1.5)?;
    b.set(extreme_dsp(), false, -5.0);
    let [boosted] = hear([ears], 1.5)?;
    b.set(open_dsp(), false, -5.0);
    let [back] = hear([ears], 1.5)?;
    let (f, e, k) = (
        rms_db(&flat.samples),
        rms_db(&boosted.samples),
        rms_db(&back.samples),
    );
    b.check(
        e > f + 6.0 && (k - f).abs() < 4.0,
        format!("EQ cực đoan: tai nghe {f:.1} -> {e:.1} dB, về phẳng {k:.1} dB"),
    );

    let latency = b.s.stats().zip(b.s.monitor_stats()).map(|(m, h)| {
        (
            m.latency().total(),
            m.monitor_latency(h).total(),
            h.monitor_branch_ms(),
        )
    });
    if let Some((discord, ear, branch)) = latency {
        println!(
            "      trễ ước tính: tới CABLE {discord:.1} ms, tới tai nghe {ear:.1} ms (riêng nhánh {branch:.1})"
        );
    }

    b.s.config.monitor.device = Some(to_ref(second));
    b.settle(0.05);
    let ms = b.wait(
        "đổi thiết bị",
        |s| matches!(s.monitor(), MonitorView::Listening(i) if i.name == second.name),
    )?;
    b.settle(0.8);
    let [new] = hear([second.id.as_str()], 1.5)?;
    b.check(
        rms_db(&new.samples) > -90.0,
        format!(
            "đổi sang thiết bị thứ hai sau {ms:.0} ms, ở đó có tiếng {:.1} dB",
            rms_db(&new.samples)
        ),
    );

    b.s.set_monitor(false);
    b.settle(1.0);
    b.check(b.s.is_active(), "tắt nghe thử: đường chính vẫn chạy".into());
    for _ in 0..8 {
        b.s.toggle_monitor();
        b.settle(0.35);
    }
    b.check(
        b.s.is_active() && !b.s.monitor().is_on(),
        "bật/tắt liên tục 8 lần: đường chính vẫn chạy".into(),
    );
    b.s.set_monitor(true);
    let ms = b.wait("bật khi đang chạy", listening)?;
    b.check(true, format!("bật khi đang chạy: nghe được sau {ms:.0} ms"));
    b.s.config.monitor.device = Some(to_ref(output));
    b.settle(0.3);
    let refused = matches!(b.s.monitor(), MonitorView::Failed(_));
    b.check(
        refused && b.s.is_active(),
        format!(
            "chọn đầu ra chính làm tai nghe bị từ chối: {:?}",
            b.s.last_monitor_error.as_ref().map(ToString::to_string)
        ),
    );
    b.s.config.monitor.device = Some(to_ref(headphones));
    b.s.set_monitor(true);
    b.wait("nghe lại", listening)?;
    b.s.stop();
    b.s.poll(false);
    let off = !b.s.monitor().is_on() && !b.s.is_active();
    b.failed += u32::from(!off);
    println!(
        "{} Stop tắt luôn nghe thử",
        if off { "[ĐẠT]" } else { "[SAI]" }
    );
    Ok(())
}
