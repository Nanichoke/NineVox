//! Đo Voice changer: trên bản ghi giọng nói, và trên thiết bị thật.
//!
//! ```text
//! voice_check file "<bản ghi 48 kHz mono.wav>" ["<thư mục xuất WAV>"]
//! voice_check device "<nơi phát>" "<micro>" "<đầu ra>" "<tai nghe>" ["<thư mục Beatrice VST3>" "<thư mục model>" "<câu nói 48 kHz mono.wav>"]
//! voice_check live "<micro>" "<đầu ra>" "<tai nghe>"
//! voice_check ai "<micro>" "<đầu ra>" "<tai nghe>" ["<thư mục Beatrice VST3>" "<thư mục model>"]
//! voice_check library "<micro>" "<đầu ra>" "<tai nghe>" "<thư mục Beatrice VST3>" "<thư mục model>"
//! voice_check folders "<thư mục Beatrice VST3>" "<thư mục model>"
//! ```
//!
//! `file` đưa bản ghi qua đúng chuỗi xử lý của app khi tắt và với từng preset: mức theo tai, compressor, limiter,
//! đỉnh ra, cao độ trung vị và thời gian mỗi khung. Có thư mục thì ghi thêm WAV để nghe bằng tai.
//!
//! `device` phát một nguyên âm nhân tạo cao độ cố định vào `nơi phát`, cho NineVox thu lại từ `micro` (ví dụ
//! "CABLE Input" và "CABLE Output"), rồi đo cao độ ở loopback của đầu ra và của tai nghe: tắt, giọng trầm, A, giọng
//! nữ, Mute, bản ghi thử, rồi tắt lại. Có thêm ba mục sau thì đo giọng AI thay cho giọng DSP: B, A, Mute, kéo cao độ trong lúc
//! Mute. Khi đó `nơi phát` lặp lại câu nói thay cho nguyên âm, vì AI chỉ đổi đúng tiếng người. Từ chối chạy khi có ứng dụng đang thu từ cáp.
//!
//! `live` dùng micro thật với Mute luôn bật, rồi bật tắt, đổi preset và kéo thanh liên tục để xem đường tiếng có bị
//! ngắt không. Không có gì được gửi đi.
//!
//! `ai` đi qua cả vòng đời của giọng nữ AI như người dùng làm, cũng với Mute luôn bật: chưa cấu hình, bật, A/B, đổi qua lại
//! với giọng DSP, kéo thanh, khởi động lại đường tiếng, tắt, Stop. Không có hai thư mục thì dùng kênh thử.
//!
//! `library` thử thư viện giọng với engine và model thật, cũng với Mute luôn bật: mở cấu hình kiểu 0.5.0 mà cả hai thư mục
//! ghi sai ổ đĩa, đổi qua lại giữa hai mục khi đang chạy, bỏ model đang dùng rồi hoàn tác, kết thúc sidecar, đường dẫn
//! hỏng, rồi mở lại app xem còn nhớ gì. Mục thứ hai là một liên kết tạm tới đúng thư mục model đó: không file nào được chép.
//!
//! `folders` chỉ kiểm tra hai thư mục như app kiểm tra: có đủ file không, model có những giọng nào. Không nạp gì.
//!
//! Dùng thư mục dữ liệu tạm, không chạm tới cấu hình đang dùng. Trừ khi có thư mục xuất, âm thanh chỉ nằm trong RAM.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use ninevox::ai::host::{AiState, label};
use ninevox::ai::model::{find_plugin, read_model};
use ninevox::ai::{AiSetup, EngineChoice, Problem};
use ninevox::audio::devices::{ComGuard, DeviceInfo, list_devices};
use ninevox::audio::engine::Status;
use ninevox::audio::stats::{Controls, SAMPLE_RATE, Stats, linear_to_db};
use ninevox::config::Config;
use ninevox::dsp::chain::{OutputStage, VoiceChain};
use ninevox::dsp::filter::BandFilter;
use ninevox::dsp::settings::{
    Band, BandKind, DeepVoice, DspSettings, FemaleVoice, VoiceKind, VoiceMode,
};
use ninevox::dsp::{FRAME, denoise::RNNOISE_DELAY, psola};
use ninevox::profile::ProfileList;
use ninevox::recording::{RecordKind, RecordStatus};
use ninevox::session::{MonitorView, Session, to_ref};
use wasapi::{
    DeviceEnumerator, Direction, SampleType, SessionState, StreamMode, WasapiError, WaveFormat,
};

/// Cao độ của nguyên âm thử, Hz.
const PITCH: f32 = 130.0;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["file", wav] => run_file(wav, None),
        ["file", wav, folder] => run_file(wav, Some(Path::new(folder))),
        ["device", player, mic, output, ears] => run_device(player, mic, output, ears, None),
        ["device", player, mic, output, ears, engine, model, wav] => {
            run_device(player, mic, output, ears, Some((engine, model, wav)))
        }
        ["live", mic, output, ears] => run_live(mic, output, ears),
        ["folders", engine, model] => check_folders(engine, model),
        ["ai", mic, output, ears] => run_ai(mic, output, ears, None),
        ["ai", mic, output, ears, engine, model] => {
            run_ai(mic, output, ears, Some((engine, model)))
        }
        ["library", mic, output, ears, engine, model] => {
            run_library(mic, output, ears, engine, model)
        }
        _ => Err("xem cách dùng ở đầu examples/voice_check.rs".into()),
    }
}

/// Tắt, rồi từng preset của hai hướng.
fn choices() -> Vec<(&'static str, DspSettings)> {
    let mut list = vec![("tat", DspSettings::default())];
    for (name, deep) in ["tram-tu-nhien", "tram-am", "tram-radio"]
        .into_iter()
        .zip(DeepVoice::presets().map(|p| p.1))
    {
        let mut s = DspSettings::default();
        (s.voice.enabled, s.voice.mode, s.voice.deep) = (true, VoiceMode::Deep, deep);
        list.push((name, s));
    }
    for (name, female) in ["nu-nhe", "nu-sang", "anime"]
        .into_iter()
        .zip(FemaleVoice::presets().map(|p| p.1))
    {
        let mut s = DspSettings::default();
        (s.voice.enabled, s.voice.mode, s.voice.female) = (true, VoiceMode::Female, female);
        list.push((name, s));
    }
    list
}

/// Cao độ trung vị của các đoạn có chu kỳ rõ, Hz.
fn pitch(x: &[f32]) -> Option<f32> {
    const LONGEST: usize = 200;
    // 12 kHz là đủ để dò, rồi nội suy giữa các mẫu.
    let low: Vec<f32> = x.chunks_exact(4).map(|c| c.iter().sum()).collect();
    let loudest = low.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let mut found: Vec<f32> = low
        .windows(LONGEST + 320)
        .step_by(240)
        .filter_map(|w| {
            let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
            if power(&w[..320]) / 320.0 < (loudest * 0.05).powi(2) {
                return None;
            }
            let like: Vec<f32> = (0..LONGEST)
                .map(|lag| {
                    let (a, b) = (&w[..320], &w[lag..lag + 320]);
                    let ab: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
                    ab / (power(a) * power(b)).sqrt().max(1e-12)
                })
                .collect();
            let best = like[24..].iter().copied().fold(0.0, f32::max);
            let lag = (25..LONGEST - 1).find(|&i| {
                like[i] > 0.9 * best && like[i] >= like[i - 1] && like[i] > like[i + 1]
            })?;
            let (a, b, c) = (like[lag - 1], like[lag], like[lag + 1]);
            let place = lag as f32 + 0.5 * (a - c) / (a - 2.0 * b + c);
            (best > 0.8).then_some(SAMPLE_RATE as f32 / 4.0 / place)
        })
        .collect();
    found.sort_by(f32::total_cmp);
    (found.len() > 10).then(|| found[found.len() / 2])
}

fn semitones(from: f32, to: f32) -> f32 {
    12.0 * (to / from).log2()
}

// --- Bản ghi ---

/// Mức theo tai (trọng số K của ITU-R BS.1770, gần đúng) của các khung có giọng, dB.
fn loudness(x: &[f32], speech: &[bool]) -> f32 {
    let band = |kind, freq, gain_db, q| Band {
        enabled: true,
        kind,
        freq,
        gain_db,
        q,
    };
    let mut y = x.to_vec();
    for b in [
        band(BandKind::HighShelf, 1682.0, 4.0, 0.707),
        band(BandKind::HighPass, 38.0, 0.0, 0.5),
    ] {
        BandFilter::new(&b).process(&mut y, &b);
    }
    let frames = y.chunks_exact(FRAME).zip(speech).filter(|(_, s)| **s);
    let (sum, n) = frames.fold((0.0f64, 0u32), |(sum, n), (f, _)| {
        let power: f64 = f.iter().map(|v| f64::from(*v).powi(2)).sum();
        (sum + power, n + FRAME as u32)
    });
    10.0 * (sum / f64::from(n.max(1))).max(1e-12).log10() as f32
}

fn run_file(path: &str, folder: Option<&Path>) -> Result<(), String> {
    let input = read_wav(path)?;
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    println!(
        "{:<15}{:>12}{:>9}{:>16}{:>16}{:>9}{:>6}{:>16}{:>18}",
        "",
        "mức theo tai",
        "so tắt",
        "compressor TB",
        "limiter TB/max",
        "đỉnh ra",
        "chặn",
        "cao độ",
        "DSP TB/p99/max µs"
    );
    let mut reference = None;
    for (name, settings) in choices() {
        let controls = Controls::new(&settings, false, false);
        let stats = Stats::default();
        let mut chain = VoiceChain::new(&controls);
        let mut stage = OutputStage::new(&controls);
        let mut out = input.clone();
        let (mut vad, mut compressor, mut limiter) = (Vec::new(), Vec::new(), Vec::new());
        let mut clipped = 0;
        for frame in out.as_chunks_mut::<FRAME>().0 {
            chain.process(frame, &controls, &stats, |_, _| {});
            let report = stage.process(frame, &controls);
            vad.push(stats.vad.load() > 0.6);
            compressor.push(stats.compressor_reduction.take());
            limiter.push(report.limiter_db);
            clipped += report.clipped;
        }
        let late = RNNOISE_DELAY
            + if settings.voice.enabled {
                psola::DELAY
            } else {
                0
            };
        let mut heard = out[late..].to_vec();
        heard.resize(input.len(), 0.0);
        let level = loudness(&heard, &vad);
        let tone = pitch(&heard).unwrap_or(0.0);
        let &mut (level0, tone0) = reference.get_or_insert((level, tone));
        let spoken = |x: &[f32]| {
            let picked = x.iter().zip(&vad).filter(|(_, s)| **s);
            let (sum, n) = picked.fold((0.0, 0.0), |(s, n), (v, _)| (s + v, n + 1.0));
            sum / f32::max(n, 1.0)
        };
        let time = stats.dsp_time.get();
        let peak = heard.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        println!(
            "{name:<15}{level:>12.1}{:>+9.1}{:>16.1}{:>16}{:>9.1}{clipped:>6}{:>16}{:>18}",
            level - level0,
            spoken(&compressor),
            format!(
                "{:.2}/{:.1}",
                spoken(&limiter),
                limiter.iter().fold(0.0f32, |m, v| m.max(*v))
            ),
            linear_to_db(peak),
            format!("{tone:.0} Hz ({:+.1})", semitones(tone0, tone)),
            format!("{:.0}/{:.0}/{:.0}", time.mean, time.p99, time.max),
        );
        if let Some(folder) = folder {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            let mut wav = hound::WavWriter::create(folder.join(format!("{name}.wav")), spec)
                .map_err(|e| e.to_string())?;
            for v in &heard {
                wav.write_sample((v.clamp(-1.0, 1.0) * 32767.0) as i16)
                    .map_err(|e| e.to_string())?;
            }
            wav.finalize().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// --- Thiết bị thật ---

fn find(devices: &[DeviceInfo], text: &str) -> Result<DeviceInfo, String> {
    let hit = devices
        .iter()
        .find(|d| d.name.to_lowercase().contains(&text.to_lowercase()));
    hit.cloned()
        .ok_or_else(|| format!("không có thiết bị nào chứa \"{text}\""))
}

/// Có ứng dụng nào đang thu từ cáp không.
fn cable_is_used(inputs: &[DeviceInfo]) -> Result<bool, WasapiError> {
    for cable in inputs.iter().filter(|d| d.name.contains("CABLE")) {
        let sessions = DeviceEnumerator::new()?
            .get_device(&cable.id)?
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

fn format() -> (WaveFormat, StreamMode) {
    let format = WaveFormat::new(32, 32, SampleType::Float, SAMPLE_RATE as usize, 2, None);
    let mode = StreamMode::PollingShared {
        autoconvert: true,
        buffer_duration_hns: 2_000_000,
    };
    (format, mode)
}

/// Phát nguyên âm thử, nhịp âm tiết 4 Hz, đỉnh khoảng -18 dB.
fn play(id: &str, sound: &[f32], done: &AtomicBool) -> Result<(), WasapiError> {
    let _com = ComGuard::new().expect("COM");
    let mut client = DeviceEnumerator::new()?
        .get_device(id)?
        .get_iaudioclient()?;
    let (format, mode) = format();
    client.initialize_client(&format, Direction::Render, mode, None)?;
    let render = client.get_audiorenderclient()?;
    let mut samples = sound.iter().cycle();
    let mut started = false;
    while !done.load(Relaxed) {
        let free = client.get_available_space_in_frames()? as usize;
        let mut bytes = Vec::with_capacity(free * 8);
        for v in samples.by_ref().take(free) {
            bytes.extend_from_slice(&v.to_le_bytes());
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        if free > 0 {
            render.write_to_device(&bytes, None)?;
        }
        if !started {
            client.start_stream()?;
            started = true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    client.stop_stream()
}

/// Nguyên âm nhân tạo cao độ cố định, bốn nhịp mỗi giây. Đúng một giây nên lặp lại không có chỗ nối.
fn vowel() -> Vec<f32> {
    use std::f32::consts::TAU;
    let gains: Vec<f32> = (1..=24)
        .map(|h| {
            let formant = |c: f32, w: f32| (-((PITCH * h as f32 - c) / w).powi(2)).exp();
            formant(700.0, 200.0) + 0.5 * formant(2200.0, 400.0) + 0.04
        })
        .collect();
    (0..SAMPLE_RATE)
        .map(|n| {
            let time = n as f32 / SAMPLE_RATE as f32;
            let phase = (PITCH * time).fract();
            let harmonics = gains.iter().enumerate();
            let v: f32 = harmonics
                .map(|(i, g)| g * (TAU * phase * (i + 1) as f32).sin())
                .sum();
            v * 0.04 * (0.55 - 0.45 * (TAU * 4.0 * time).cos())
        })
        .collect()
}

fn read_wav(path: &str) -> Result<Vec<f32>, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if (spec.sample_rate, spec.channels) != (SAMPLE_RATE, 1) {
        return Err("cần file 48 kHz mono".into());
    }
    let samples = reader.samples::<i16>();
    samples
        .map(|s| s.map(|v| f32::from(v) / 32768.0).map_err(|e| e.to_string()))
        .collect()
}

/// Thu loopback của một thiết bị phát trong `seconds` giây, kênh trái.
fn listen(id: &str, seconds: f32) -> Result<Vec<f32>, WasapiError> {
    let _com = ComGuard::new().expect("COM");
    let mut client = DeviceEnumerator::new()?
        .get_device(id)?
        .get_iaudioclient()?;
    let (format, mode) = format();
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    let capture = client.get_audiocaptureclient()?;
    let mut bytes = vec![0u8; client.get_buffer_size()? as usize * 8];
    client.start_stream()?;
    let mut samples = Vec::new();
    let started = Instant::now();
    while started.elapsed().as_secs_f32() < seconds {
        while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            let (frames, info) = capture.read_from_device(&mut bytes)?;
            samples.extend(bytes[..frames as usize * 8].chunks_exact(8).map(|f| {
                let v = f32::from_le_bytes([f[0], f[1], f[2], f[3]]);
                if info.flags.silent { 0.0 } else { v }
            }));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    client.stop_stream()?;
    Ok(samples)
}

/// Chờ, và trả về mức lớn nhất NineVox đã gửi tới đầu ra chính trong lúc đó: RMS chạy 300 ms, đọc mỗi 10 ms. Khi Mute
/// thì phải đúng bằng 0.
fn settle(s: &mut Session, seconds: f32) -> f32 {
    let started = Instant::now();
    let mut sent = 0.0f32;
    while started.elapsed().as_secs_f32() < seconds {
        s.poll(false);
        sent = sent.max(s.stats().map_or(0.0, |s| s.output_rms.load()));
        std::thread::sleep(Duration::from_millis(10));
    }
    sent
}

/// Đường chính: underrun, đầu ra cạn, overrun, mẫu bỏ, mic mất gói, mẫu bị chặn cứng.
fn counters(s: &Stats) -> [u64; 6] {
    [
        &s.underruns,
        &s.device_dry,
        &s.overruns,
        &s.dropped_samples,
        &s.capture_glitches,
        &s.clipped_samples,
    ]
    .map(|c| c.load(Relaxed))
}

/// Chờ hai thiết bị ổn định sau khi mở, giây. Steam Streaming Speakers luôn hụt ba lần trong 1.1 tới 2.5 giây đầu, dù
/// có đổi giọng hay không; tai nghe USB thì không hụt lần nào.
const OPENING: f32 = 4.0;

/// Mở đường tiếng với cấu hình tạm, bật nghe thử, chạy `body` rồi dọn dẹp.
fn with_session(
    devices: [&DeviceInfo; 3],
    muted: bool,
    body: impl FnOnce(&mut Session) -> Result<(), String>,
) -> Result<(), String> {
    with_config(devices, muted, None, body)
}

/// Như `with_session`, bắt đầu từ một cấu hình có sẵn trên đĩa.
fn with_config(
    [mic, output, ears]: [&DeviceInfo; 3],
    muted: bool,
    config: Option<&str>,
    body: impl FnOnce(&mut Session) -> Result<(), String>,
) -> Result<(), String> {
    let data = std::env::temp_dir().join(format!("ninevox-voice-{}", std::process::id()));
    // SAFETY: chưa có luồng nào của app chạy; luồng phát tiếng thử không đọc biến môi trường.
    unsafe { std::env::set_var("NINEVOX_DATA_DIR", &data) };
    if let Some(config) = config {
        std::fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        std::fs::write(data.join("config.json"), config).map_err(|e| e.to_string())?;
    }
    let mut s = Session::open(data.join("config.json"), || {});
    s.set_muted(muted);
    s.config.input = Some(to_ref(mic));
    s.config.output = Some(to_ref(output));
    s.config.monitor.device = Some(to_ref(ears));
    s.config.monitor.volume_db = -30.0;
    let result = (|| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.devices().generation == 0 && Instant::now() < deadline {
            settle(&mut s, 0.05);
        }
        s.set_monitor(true);
        while !matches!(s.monitor(), MonitorView::Listening(_)) {
            if Instant::now() > deadline {
                return Err(format!("không bật được nghe thử: {:?}", s.monitor()));
            }
            settle(&mut s, 0.05);
        }
        // Số đếm lúc hai thiết bị vừa mở không tính.
        settle(&mut s, OPENING);
        body(&mut s)
    })();
    s.stop();
    let _ = std::fs::remove_dir_all(&data);
    result
}

fn total(s: &Session) -> Result<(f32, f32, f32), String> {
    let main = s.stats().ok_or("đường tiếng đã dừng")?;
    let ear = s.monitor_stats().ok_or("nghe thử đã dừng")?;
    let l = main.latency();
    Ok((l.voice, l.total(), main.monitor_latency(ear).total()))
}

fn run_device(
    player: &str,
    mic: &str,
    output: &str,
    ears: &str,
    ai: Option<(&str, &str, &str)>,
) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let sound = match ai {
        Some((.., wav)) => read_wav(wav)?,
        None => vowel(),
    };
    let list = list_devices();
    if cable_is_used(&list.inputs).map_err(|e| e.to_string())? {
        return Err("có ứng dụng đang thu từ cáp và sẽ nghe thấy tiếng thử".into());
    }
    let player = find(&list.outputs, player)?;
    let [mic, output, ears] = [
        find(&list.inputs, mic)?,
        find(&list.outputs, output)?,
        find(&list.outputs, ears)?,
    ];
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    let seconds = sound.len() as f32 / SAMPLE_RATE as f32;
    let playing = std::thread::spawn(move || play(&player.id, &sound, &flag));
    let result = with_session([&mic, &output, &ears], false, |s| {
        let places = [output.id.as_str(), ears.id.as_str()];
        match ai {
            Some((engine, model, _)) => check_ai_pitch(s, places, engine, model, seconds),
            None => check_device(s, places),
        }
    });
    done.store(true, Relaxed);
    playing
        .join()
        .expect("luồng phát")
        .map_err(|e| e.to_string())?;
    result
}

/// Đo ở đầu ra và tai nghe trong `seconds` giây: cao độ (Hz, khi nghe ra) và đỉnh.
fn measure(
    s: &mut Session,
    places: [&str; 2],
    seconds: f32,
) -> Result<[(Option<f32>, f32); 2], String> {
    settle(s, 1.2);
    let threads = places.map(|id| {
        let id = id.to_owned();
        std::thread::spawn(move || listen(&id, seconds))
    });
    settle(s, seconds + 0.1);
    let mut found = [(None, 0.0); 2];
    for (found, thread) in found.iter_mut().zip(threads) {
        let x = thread
            .join()
            .expect("luồng nghe")
            .map_err(|e| e.to_string())?;
        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        *found = (pitch(&x).filter(|_| peak > 1e-5), peak);
    }
    Ok(found)
}

/// So `measure` với cao độ gốc `base`. `None` là phải im lặng tuyệt đối. Trả về những chỗ sai quá `slack` bán cung.
fn hear(
    s: &mut Session,
    places: [&str; 2],
    what: &str,
    wanted: [Option<f32>; 2],
    (base, slack, seconds): (f32, f32, f32),
) -> Result<Vec<String>, String> {
    let mut wrong = Vec::new();
    let mut line = format!("{what:<16}");
    let found = measure(s, places, seconds)?;
    for ((place, wanted), (hertz, peak)) in
        ["đầu ra", "tai nghe"].into_iter().zip(wanted).zip(found)
    {
        let heard = hertz.map(|f| semitones(base, f));
        let text = heard.map_or("không rõ cao độ".to_owned(), |h| {
            format!("{h:+.2} bán cung")
        });
        line += &format!("{place} {text:<16} đỉnh {:6.1} dB   ", linear_to_db(peak));
        let right = match (heard, wanted) {
            (Some(h), Some(w)) => (h - w).abs() < slack,
            (None, None) => peak == 0.0,
            _ => false,
        };
        if !right {
            wrong.push(format!("{what}, {place}: {heard:?} thay vì {wanted:?}"));
        }
    }
    let (voice, main, ear) = total(s)?;
    println!("{line}trễ: đổi giọng {voice:.1}, tới đầu ra {main:.1}, tới tai nghe {ear:.1} ms");
    Ok(wrong)
}

/// Giọng AI thật: B mang giọng mới, A là giọng gốc, Mute chỉ làm im đầu ra. Mỗi lần nghe trọn một vòng của câu nói.
fn check_ai_pitch(
    s: &mut Session,
    places: [&str; 2],
    engine: &str,
    model: &str,
    seconds: f32,
) -> Result<(), String> {
    /// AI không giữ cao độ chính xác như DSP, và cao độ trung vị của một câu nói cũng xê dịch theo chỗ bắt đầu nghe.
    const SLACK: f32 = 1.5;
    s.config.ai = AiSetup {
        engine: EngineChoice::Beatrice,
        engine_dir: engine.into(),
        model_dir: model.into(),
    };
    s.config.dsp.voice.choose(VoiceKind::Ai);
    s.config.dsp.voice.ai.pitch = 10.0;
    let [(base, _), _] = measure(s, places, seconds)?;
    let base = base.ok_or("không nghe ra cao độ của câu nói")?;
    println!("cao độ trung vị của câu nói: {base:.0} Hz");
    let (same, near) = ((base, 0.5, seconds), (base, SLACK, seconds));
    let mut wrong = hear(s, places, "tắt", [Some(0.0); 2], same)?;
    s.toggle_voice();
    until(s, "nạp engine", 30.0, Session::ai_is_heard)?;
    let before = counters(s.stats().ok_or("chưa chạy")?);
    wrong.extend(hear(s, places, "AI +10, B", [Some(10.0); 2], near)?);
    s.set_bypass(true);
    wrong.extend(hear(s, places, "AI +10, A", [Some(0.0); 2], same)?);
    s.set_bypass(false);
    s.set_muted(true);
    let muted = [None, Some(10.0)];
    wrong.extend(hear(s, places, "AI +10, Mute", muted, near)?);
    s.config.dsp.voice.ai.pitch = 5.0;
    wrong.extend(hear(s, places, "AI +5, Mute", [None, Some(5.0)], near)?);
    s.set_muted(false);
    wrong.extend(hear(s, places, "AI +5, B", [Some(5.0); 2], near)?);
    s.toggle_voice();
    wrong.extend(hear(s, places, "tắt lại", [Some(0.0); 2], same)?);
    let after = counters(s.stats().ok_or("đường tiếng đã dừng")?);
    println!(
        "đường chính ngắt {before:?} -> {after:?}; khung AI (gửi, trễ hẹn, hụt tiếng, chuyển dự phòng) {:?}",
        s.controls().ai.counters()
    );
    if after != before {
        wrong.push("có tiếng bị ngắt".into());
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("; "))
    }
}

fn check_device(s: &mut Session, places: [&str; 2]) -> Result<(), String> {
    let mut wrong = Vec::new();
    let mut hear = |s: &mut Session, what: &str, out: Option<f32>, ear: f32| {
        let wanted = [out, Some(ear)];
        wrong.extend(hear(s, places, what, wanted, (PITCH, 0.2, 2.0))?);
        Ok::<(), String>(())
    };
    let deep = DeepVoice::default().pitch_semitones();
    let female = FemaleVoice::default().pitch;
    let before = counters(s.stats().ok_or("chưa chạy")?);
    hear(s, "tắt", Some(0.0), 0.0)?;
    s.config.dsp.voice.enabled = true;
    hear(s, "giọng trầm, B", Some(deep), deep)?;
    s.set_bypass(true);
    hear(s, "giọng trầm, A", Some(0.0), 0.0)?;
    s.set_bypass(false);
    s.config.dsp.voice.mode = VoiceMode::Female;
    hear(s, "giọng nữ, B", Some(female), female)?;
    s.set_muted(true);
    hear(s, "giọng nữ, Mute", None, female)?;
    s.set_muted(false);
    check_recording(s, female)?;
    s.config.dsp.voice.enabled = false;
    hear(s, "tắt lại", Some(0.0), 0.0)?;
    let after = counters(s.stats().ok_or("đường tiếng đã dừng")?);
    println!("đường chính ngắt {before:?} -> {after:?}");
    if after != before {
        wrong.push("có tiếng bị ngắt".into());
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("; "))
    }
}

/// Bản ghi thử cả hai đường: file gốc giữ cao độ thật, file đã xử lý mang giọng mới.
fn check_recording(s: &mut Session, wanted: f32) -> Result<(), String> {
    s.record(RecordKind::Compare);
    let deadline = Instant::now() + Duration::from_secs(15);
    let files = loop {
        settle(s, 0.1);
        match s.record_status() {
            RecordStatus::Done(done) => break done.paths,
            RecordStatus::Failed(e) => return Err(e.as_str().into()),
            _ if Instant::now() > deadline => return Err("ghi thử không xong".into()),
            _ => {}
        }
    };
    for file in files {
        let mut reader = hound::WavReader::open(&file).map_err(|e| e.to_string())?;
        let x: Vec<f32> = reader
            .samples::<i16>()
            .filter_map(Result::ok)
            .map(f32::from)
            .collect();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let heard = semitones(PITCH, pitch(&x).ok_or("file không có tiếng")?);
        println!("bản ghi {name}: {heard:+.2} bán cung");
        let right = if name.contains("goc") { 0.0 } else { wanted };
        if (heard - right).abs() > 0.2 {
            return Err(format!("{name}: sai cao độ"));
        }
    }
    Ok(())
}

fn check_folders(engine: &str, model: &str) -> Result<(), String> {
    match find_plugin(engine) {
        Ok(file) => println!("engine: đủ, {} byte", file.bytes),
        Err(problem) => println!("engine: {}", problem.text()),
    }
    let info = read_model(model).map_err(|problem| format!("model: {}", problem.text()))?;
    println!(
        "model: {} {}, {} giọng, {} byte",
        info.name,
        info.version,
        info.voices.len(),
        info.bytes
    );
    for voice in info.voices.iter().take(5) {
        let hertz = voice.hertz().unwrap_or_default();
        println!("  {}. {} ~{hertz:.0} Hz", voice.index, voice.name);
    }
    Ok(())
}

fn is_alive(pid: u32) -> bool {
    let filter = format!("PID eq {pid}");
    std::process::Command::new("tasklist")
        .args(["/NH", "/FI", &filter])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(&pid.to_string()))
}

/// Chờ tới khi điều kiện đúng, vẫn chạy app như thường. Trả về số giây đã chờ.
fn until(
    s: &mut Session,
    what: &str,
    limit: f32,
    done: impl Fn(&Session) -> bool,
) -> Result<f32, String> {
    let started = Instant::now();
    while !done(s) {
        if started.elapsed().as_secs_f32() > limit {
            return Err(format!("{what}: quá lâu, giọng AI {:?}", s.ai_view().state));
        }
        settle(s, 0.01);
    }
    Ok(started.elapsed().as_secs_f32())
}

fn run_ai(
    mic: &str,
    output: &str,
    ears: &str,
    folders: Option<(&str, &str)>,
) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let list = list_devices();
    let [mic, output, ears] = [
        find(&list.inputs, mic)?,
        find(&list.outputs, output)?,
        find(&list.outputs, ears)?,
    ];
    let setup = match folders {
        Some((engine, model)) => AiSetup {
            engine: EngineChoice::Beatrice,
            engine_dir: engine.into(),
            model_dir: model.into(),
        },
        None => AiSetup {
            engine: EngineChoice::Passthrough,
            ..Default::default()
        },
    };
    with_session([&mic, &output, &ears], true, |s| {
        let mut sent = 0.0f32;
        // Không khâu nào được làm ngắt đường chính hay nhánh tai nghe. Số đếm lúc hai thiết bị vừa mở không tính.
        let opened = std::cell::Cell::new(None);
        let check = |s: &Session, what: &str| {
            let main = s.stats().ok_or("đường tiếng đã dừng")?;
            let ear = s.monitor_stats().ok_or("nghe thử đã dừng")?;
            let l = main.latency();
            println!(
                "{what:<34} AI {:4.1} ms, DSP đổi giọng {:4.1} ms, tới đầu ra {:5.1}, tới tai nghe {:5.1} ms; ngắt {:?}, tai nghe {}",
                l.ai,
                l.voice,
                l.total(),
                main.monitor_latency(ear).total(),
                counters(main),
                ear.interruptions()
            );
            let now = (counters(main), ear.interruptions());
            if opened.replace(Some(now)).is_some_and(|old| old != now) {
                return Err(format!("{what}: có tiếng bị ngắt"));
            }
            if !matches!(s.monitor(), MonitorView::Listening(_)) {
                return Err(format!("{what}: nghe thử đã tắt"));
            }
            Ok(())
        };
        check(s, "tắt")?;

        s.config.dsp.voice.choose(VoiceKind::Ai);
        s.toggle_voice();
        until(s, "chưa cấu hình", 3.0, |s| {
            matches!(s.ai_view().state, AiState::NotConfigured(_))
        })?;
        sent = sent.max(settle(s, 1.0));
        check(s, "bật khi chưa chọn thư mục")?;

        s.config.ai = setup;
        let took = until(s, "nạp engine", 30.0, Session::ai_is_heard)?;
        let view = s.ai_view();
        let pid = view.pid.ok_or("không có sidecar")?;
        let name = view.info.as_ref().map(label).unwrap_or_default();
        println!("nghe được sau {took:.1} giây: {name}");
        sent = sent.max(settle(s, 1.0));
        check(s, "AI bật")?;

        for i in 0..8 {
            s.set_bypass(i % 2 == 0);
            sent = sent.max(settle(s, 0.3));
        }
        check(s, "sau 8 lần A/B")?;

        for i in 0..=60 {
            let ai = &mut s.config.dsp.voice.ai;
            ai.pitch = 24.0 * (i as f32 / 5.0).sin();
            ai.formant = 2.0 * (i as f32 / 7.0).cos();
            ai.speaker = (i / 10) as u8;
            sent = sent.max(settle(s, 0.05));
        }
        check(s, "sau khi kéo thanh và đổi giọng")?;

        for kind in [
            VoiceKind::Dsp(VoiceMode::Deep),
            VoiceKind::Ai,
            VoiceKind::Dsp(VoiceMode::Female),
            VoiceKind::Ai,
        ] {
            s.config.dsp.voice.choose(kind);
            sent = sent.max(settle(s, 0.1));
            let ai = kind == VoiceKind::Ai;
            until(s, "đổi giọng", 10.0, |s| s.ai_is_heard() == ai)?;
            sent = sent.max(settle(s, 1.5));
            let l = s.stats().ok_or("đường tiếng đã dừng")?.latency();
            check(s, kind.label())?;
            if (l.ai > 0.0) == (l.voice > 0.0) {
                return Err("AI và DSP phải loại trừ nhau".into());
            }
        }

        let before = s.ai_view().pid;
        s.restart();
        let took = until(s, "khởi động lại", 20.0, |s| {
            matches!(s.monitor(), MonitorView::Listening(_)) && s.ai_is_heard()
        })?;
        sent = sent.max(settle(s, OPENING));
        // Đường tiếng mới có bộ đếm mới.
        opened.set(None);
        check(s, "sau khi khởi động lại")?;
        let same = s.ai_view().pid == before;
        println!(
            "khởi động lại đường tiếng: AI trở lại sau {took:.1} giây, sidecar cũ còn dùng: {same}"
        );
        if !same {
            return Err("khởi động lại đường tiếng không được mở sidecar mới".into());
        }

        let pid_now = before.ok_or("không có sidecar")?;
        s.toggle_voice();
        until(s, "tắt AI", 3.0, |s| s.ai_view().pid.is_none())?;
        sent = sent.max(settle(s, 2.5));
        check(s, "AI tắt")?;
        let left = s.stats().map_or(0.0, |s| s.latency().ai);
        if left != 0.0 || is_alive(pid_now) || (pid != pid_now && is_alive(pid)) {
            return Err(format!("tắt AI mà còn {left} ms hoặc còn sidecar"));
        }

        s.toggle_voice();
        until(s, "bật lại", 30.0, Session::ai_is_heard)?;
        let last = s.ai_view().pid.ok_or("không có sidecar")?;
        s.stop();
        until(s, "Stop", 2.0, |s| s.ai_view().pid.is_none())?;
        println!(
            "Stop: trạng thái {:?}, sidecar còn sống: {}",
            s.ai_view().state,
            is_alive(last)
        );
        if is_alive(last) {
            return Err("Stop mà sidecar còn chạy".into());
        }
        println!("mức lớn nhất NineVox gửi tới đầu ra khi Mute: {sent:e}");
        if sent != 0.0 {
            return Err("đang Mute mà vẫn có tiếng gửi đi".into());
        }
        Ok(())
    })
}

/// Cấu hình đúng kiểu 0.5.0 của một người đang dùng giọng AI: chưa có thư viện, và ổ đĩa trong hai đường dẫn đã sai.
fn config_from_0_5_0(engine: &str, model: &str) -> Result<String, String> {
    let drives = ["E", "D"];
    let wrong = |dir: &str| {
        let (own, rest) = dir.split_once(':').ok_or("cần đường dẫn đủ ổ đĩa")?;
        let drive = drives.iter().find(|d| !own.eq_ignore_ascii_case(d));
        Ok::<_, String>(format!("{}:{rest}", drive.expect("luôn còn một ổ")))
    };
    let mut config = Config::fresh();
    config.ai.engine_dir = wrong(engine)?;
    config.ai.model_dir = wrong(model)?;
    let voice = &mut config.dsp.voice;
    voice.choose(VoiceKind::Ai);
    voice.set_on(true);
    (voice.ai.speaker, voice.ai.pitch, voice.ai.formant) = (15, 11.5, -0.5);
    let settings = config.profile_settings();
    let id = config.profiles.create("AI", settings);
    config.active_profile = Some(id.map_err(|e| e.to_string())?);
    let mut value = serde_json::to_value(&config).map_err(|e| e.to_string())?;
    let had = value
        .as_object_mut()
        .and_then(|root| root.remove("library"));
    had.ok_or("cấu hình không có thư viện để bỏ")?;
    Ok(value.to_string())
}

fn run_library(
    mic: &str,
    output: &str,
    ears: &str,
    engine: &str,
    model: &str,
) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let list = list_devices();
    let devices = [
        find(&list.inputs, mic)?,
        find(&list.outputs, output)?,
        find(&list.outputs, ears)?,
    ];
    let config = config_from_0_5_0(engine, model)?;
    // Nằm ngoài thư mục dữ liệu tạm, để việc dọn thư mục đó không bao giờ đi tới gần model thật.
    let link = std::env::temp_dir().join(format!("ninevox-model-link-{}", std::process::id()));
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([&*link, Path::new(model)])
        .output()
        .map_err(|e| e.to_string())?;
    if !made.status.success() {
        return Err("không tạo được liên kết tạm".into());
    }
    let result = with_config(devices.each_ref(), true, Some(&config), |s| {
        check_library(s, engine, model, &link.to_string_lossy())
    });
    // `remove_dir` trên một liên kết chỉ gỡ liên kết.
    std::fs::remove_dir(&link).map_err(|e| format!("không gỡ được liên kết tạm: {e}"))?;
    result
}

fn check_library(s: &mut Session, engine: &str, model: &str, link: &str) -> Result<(), String> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let sliders = |s: &Session| {
        let ai = &s.config.dsp.voice.ai;
        (ai.speaker, ai.pitch, ai.formant)
    };
    let expect = |ok: bool, what: &str| {
        println!("{} {what}", if ok { "đạt " } else { "HỎNG" });
        ok.then_some(()).ok_or_else(|| what.to_owned())
    };
    let ai = &s.config.ai;
    expect(
        same(&ai.engine_dir, engine) && same(&ai.model_dir, model),
        "tự tìm lại engine và model ở đúng ổ đĩa",
    )?;
    expect(
        s.config.library.models.len() == 1,
        "model của 0.5.0 thành mục đầu tiên",
    )?;
    expect(
        sliders(s) == (15, 11.5, -0.5),
        "giữ giọng, cao độ, formant cũ",
    )?;
    expect(!s.can_undo(), "không tạo bước hoàn tác nào")?;

    // `with_config` bật nghe thử, tức là Start, có thể trước khi tìm xong: khi đó AI không được tự bật.
    println!(
        "     AI tự bật theo profile: {}",
        s.config.dsp.voice.is_on()
    );
    if !s.config.dsp.voice.is_on() {
        s.toggle_voice();
    }
    let took = until(s, "nạp engine", 30.0, Session::ai_is_heard)?;
    let name = s.ai_view().info.as_ref().map(label).unwrap_or_default();
    println!("     nghe được sau {took:.1} giây: {name}");

    let mentioned = [].into_iter();
    let second = s.config.library.add(link, mentioned);
    second.map_err(|e| e.to_string())?.voice.speaker = 40;
    settle(s, 0.5);
    let before = counters(s.stats().ok_or("đã dừng")?);
    let ears_before = s.monitor_stats().map_or(0, Stats::interruptions);
    let ai_before = s.controls().ai.counters();
    let mut sent = 0.0f32;
    let (mut away, mut back) = (0.0f32, 0.0f32);
    for round in 0..6 {
        let id = [2, 1][round % 2];
        let old = s.ai_view().pid;
        let started = Instant::now();
        s.select_model(id);
        until(s, "rời model cũ", 1.0, |s| !s.ai_is_heard())?;
        away = away.max(started.elapsed().as_secs_f32());
        until(s, "model mới", 30.0, |s| {
            s.ai_is_heard() && s.ai_view().pid != old
        })?;
        back = back.max(started.elapsed().as_secs_f32());
        let wanted = [(15, 11.5, -0.5), (40, 10.0, 0.0)][usize::from(id == 2)];
        if sliders(s) != wanted {
            return Err(format!("model {id} nhớ sai: {:?}", sliders(s)));
        }
        if old.is_some_and(is_alive) {
            return Err("sidecar của model cũ còn chạy".into());
        }
        sent = sent.max(settle(s, 1.0));
    }
    let ai_after = s.controls().ai.counters();
    println!(
        "     6 lần đổi model: về tiếng dự phòng sau tối đa {:.0} ms, có giọng model mới sau tối đa {back:.1} giây",
        away * 1000.0
    );
    println!(
        "     khung AI (gửi, trễ hẹn, hụt tiếng, chuyển dự phòng) {ai_before:?} -> {ai_after:?}"
    );
    expect(
        ai_after[3] == ai_before[3],
        "đổi model không bị tính là lỗi",
    )?;
    expect(
        ai_after[2] == ai_before[2],
        "không hụt khung nào khi đang phát giọng AI",
    )?;
    let after = counters(s.stats().ok_or("đã dừng")?);
    let ears_after = s.monitor_stats().map_or(0, Stats::interruptions);
    expect(
        (before, ears_before) == (after, ears_after),
        "đường chính và tai nghe không ngắt lần nào",
    )?;

    let active = s.config.active_model().map(|m| m.id);
    s.remove_model(active.ok_or("không có model đang chọn")?);
    until(s, "bỏ model", 1.0, |s| !s.ai_is_heard())?;
    until(s, "bỏ model", 2.0, |s| {
        s.ai_view().state == AiState::NotConfigured(Problem::ModelNotChosen)
    })?;
    expect(
        Path::new(model).join("speaker_embeddings.bin").is_file(),
        "bỏ khỏi thư viện, file còn nguyên",
    )?;
    s.undo();
    let took = until(s, "hoàn tác", 30.0, Session::ai_is_heard)?;
    println!("     hoàn tác: có lại giọng AI sau {took:.1} giây");

    settle(s, 1.0);
    let killed = Instant::now();
    let pid = s.ai_view().pid.ok_or("không có sidecar")?;
    let done = std::process::Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output();
    done.map_err(|e| e.to_string())?;
    until(s, "sidecar chết", 1.0, |s| !s.ai_is_heard())?;
    println!(
        "     kết thúc sidecar: về tiếng dự phòng sau {:.0} ms, gồm cả lệnh kill",
        killed.elapsed().as_secs_f32() * 1000.0
    );
    until(s, "tự mở lại", 30.0, Session::ai_is_heard)?;

    let good = std::mem::replace(&mut s.config.ai.engine_dir, r"D:\khong-co\engine".into());
    let broken = Instant::now();
    until(s, "engine mất", 1.0, |s| !s.ai_is_heard())?;
    println!(
        "     đường dẫn engine hỏng: về tiếng dự phòng sau {:.0} ms",
        broken.elapsed().as_secs_f32() * 1000.0
    );
    until(s, "engine mất", 2.0, |s| {
        s.ai_view().state == AiState::NotConfigured(Problem::EngineFolderMissing)
    })?;
    s.config.ai.engine_dir = good;
    until(s, "engine trở lại", 30.0, Session::ai_is_heard)?;

    s.config.dsp.voice.ai.pitch = 9.5;
    sent = sent.max(settle(s, 0.3));
    let (wanted, library) = (sliders(s), s.config.library.clone());
    let last = s.ai_view().pid;
    s.close();
    expect(!last.is_some_and(is_alive), "đóng app thì sidecar thoát")?;
    let path = ninevox::config::config_path();
    let file = path
        .parent()
        .and_then(Path::parent)
        .map(|dir| dir.join("config.json"));
    let again = Session::open(file.ok_or("không có thư mục dữ liệu")?, || {});
    expect(
        sliders(&again) == wanted && again.config.library == library,
        "mở lại app: nhớ model, giọng và các thanh",
    )?;
    println!("mức lớn nhất NineVox gửi tới đầu ra khi Mute: {sent:e}");
    if sent != 0.0 {
        return Err("đang Mute mà vẫn có tiếng gửi đi".into());
    }
    Ok(())
}

fn run_live(mic: &str, output: &str, ears: &str) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let list = list_devices();
    let [mic, output, ears] = [
        find(&list.inputs, mic)?,
        find(&list.outputs, output)?,
        find(&list.outputs, ears)?,
    ];
    // Mute trước khi có bất cứ thiết bị nào được mở.
    with_session([&mic, &output, &ears], true, |s| {
        let started = Instant::now();
        let before = counters(s.stats().ok_or("chưa chạy")?);
        let ear_before = s.monitor_stats().map_or(0, Stats::interruptions);
        let mut changes = 0;
        let mut sent = 0.0f32;
        for round in 0..4 {
            for (name, settings) in choices() {
                s.config.dsp.voice = settings.voice;
                sent = sent.max(settle(s, 0.8));
                for bypass in [true, false] {
                    s.set_bypass(bypass);
                    sent = sent.max(settle(s, 0.15));
                }
                changes += 3;
                if round == 0 {
                    let (voice, main, ear) = total(s)?;
                    println!(
                        "{name:<15} đổi giọng {voice:4.1} ms, tới đầu ra {main:.1} ms, tới tai nghe {ear:.1} ms"
                    );
                }
            }
            // Bấm bật tắt nhanh hơn thời gian trượt, rồi kéo thanh.
            for i in 0..12 {
                s.toggle_voice();
                sent = sent.max(settle(s, 0.05 + 0.03 * i as f32));
            }
            s.config.dsp.voice.enabled = true;
            for i in 0..=30 {
                s.config.dsp.voice.deep.depth = 5.0 * i as f32;
                s.config.dsp.voice.female.pitch = 0.4 * i as f32;
                sent = sent.max(settle(s, 0.04));
            }
            changes += 43;
        }
        let main = s.stats().ok_or("đường tiếng đã dừng")?;
        let ear = s.monitor_stats().ok_or("nghe thử đã dừng")?;
        let (after, ear_after) = (counters(main), ear.interruptions());
        let (dsp, voice) = (main.dsp_time.get(), main.voice_time.get());
        println!(
            "{changes} lần đổi trong {:.0} giây; đường chính ngắt {before:?} -> {after:?}; nghe thử ngắt {ear_before} -> {ear_after}\nmức lớn nhất NineVox gửi tới đầu ra khi Mute: {sent:e}\nDSP mỗi khung TB {:.0} / p99 {:.0} / max {:.0} µs; riêng đổi giọng {:.0} / {:.0} / {:.0} µs",
            started.elapsed().as_secs_f32(),
            dsp.mean,
            dsp.p99,
            dsp.max,
            voice.mean,
            voice.p99,
            voice.max
        );
        if after != before || ear_after != ear_before {
            return Err("có tiếng bị ngắt".into());
        }
        if sent != 0.0 {
            return Err("đang Mute mà vẫn có tiếng gửi đi".into());
        }
        if !matches!(s.status(), Status::Running { .. }) {
            return Err("đường tiếng đã dừng".into());
        }
        Ok(())
    })
}
