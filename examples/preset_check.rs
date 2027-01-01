//! Đo các preset và thanh EQ đơn giản, bằng bản ghi giọng nói và trên thiết bị thật.
//!
//! ```text
//! preset_check file "<bản ghi -goc.wav>" ["<config.json>"]
//! preset_check live "<micro>" "<đầu ra>" "<tai nghe>" ["<config.json>"]
//! ```
//!
//! `file` đưa một bản ghi 48 kHz mono qua đúng chuỗi xử lý của app. Trước hết nó so phổ vào và ra để biết từng
//! preset, từng thanh đổi giọng thật bao nhiêu dB. Sau đó nó in mức tiếng, compressor và limiter của từng preset, ở
//! mức nói trong file và khi nói lớn hơn. Bản ghi `-goc.wav` đã qua Input gain nên Input gain được đặt về 0.
//!
//! `live` mở đường tiếng thật với Mute luôn bật và nghe thử ở -30 dB, rồi đổi hết các preset, thanh, Bật EQ và A/B
//! trong lúc chạy: xem độ trễ và số lần ngắt, và chắc chắn không có gì được gửi đi. Nó không đo EQ, vì loopback của
//! tai nghe còn lẫn tiếng của Discord và các ứng dụng khác.
//!
//! Thông số DSP còn lại lấy từ `config.json`, chỉ đọc. Dùng thư mục dữ liệu tạm, không chạm tới cấu hình đang dùng;
//! âm thanh chỉ nằm trong RAM.

use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use ninevox::audio::devices::{ComGuard, DeviceInfo, list_devices};
use ninevox::audio::stats::{Controls, SAMPLE_RATE, Stats, db_to_linear, linear_to_db};
use ninevox::config::Config;
use ninevox::dsp::chain::{OutputStage, VoiceChain};
use ninevox::dsp::filter::{BandFilter, total_response_db};
use ninevox::dsp::settings::{Band, BandKind, DspSettings, EqPreset, Tone};
use ninevox::dsp::{FRAME, denoise::RNNOISE_DELAY};
use ninevox::session::{MonitorView, Session, to_ref};

const SIMPLE: [EqPreset; 6] = [
    EqPreset::Natural,
    EqPreset::Clear,
    EqPreset::Warm,
    EqPreset::Bright,
    EqPreset::Podcast,
    EqPreset::Gaming,
];
/// Tâm các dải 1/3 quãng tám được đo, Hz.
const CENTRES: [f64; 7] = [100.0, 200.0, 350.0, 2500.0, 4500.0, 7200.0, 12_000.0];
const WINDOW: usize = 8192;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["file", wav] => run_file(wav, DspSettings::default()),
        ["file", wav, config] => run_file(wav, read_dsp(config)?),
        ["live", mic, output, ears] => run_live(mic, output, ears, DspSettings::default()),
        ["live", mic, output, ears, config] => run_live(mic, output, ears, read_dsp(config)?),
        _ => Err("xem cách dùng ở đầu examples/preset_check.rs".into()),
    }
}

fn read_dsp(config: &str) -> Result<DspSettings, String> {
    let json = std::fs::read_to_string(config).map_err(|e| e.to_string())?;
    let (config, _) = Config::parse(&json).map_err(|e| e.to_string())?;
    Ok(config.dsp)
}

/// Mọi mức cần thử của sáu thanh, mỗi lần chỉ một thanh khác 0.
fn slider_steps() -> Vec<(String, Tone)> {
    type Set = fn(&mut Tone, f32);
    let sliders: [(&str, Set, bool); 6] = [
        ("Warmth", |t, v| t.warmth = v, true),
        ("Clarity", |t, v| t.clarity = v, true),
        ("Presence", |t, v| t.presence = v, true),
        ("Air", |t, v| t.air = v, true),
        ("Rumble", |t, v| t.rumble = v, false),
        ("Hiss", |t, v| t.hiss = v, false),
    ];
    let mut steps = Vec::new();
    for (name, set, both_ways) in sliders {
        for value in [25.0, 50.0, 100.0, -25.0, -50.0, -100.0] {
            if value > 0.0 || both_ways {
                let mut tone = Tone::default();
                set(&mut tone, value);
                steps.push((format!("{name} {value:+}"), tone));
            }
        }
    }
    steps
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
    let (sum, n) = frames.fold((0.0f64, 0), |(sum, n), (f, _)| {
        let power: f64 = f.iter().map(|v| f64::from(*v).powi(2)).sum();
        (sum + power, n + FRAME)
    });
    10.0 * (sum / f64::from(n.max(1) as u32)).max(1e-12).log10() as f32
}

struct Run {
    out: Vec<f32>,
    /// Mức giảm lớn nhất trong mỗi khung 10 ms, dB.
    compressor: Vec<f32>,
    limiter: Vec<f32>,
    vad: Vec<f32>,
    clipped: u64,
}

fn process(input: &[f32], settings: &DspSettings) -> Run {
    let controls = Controls::new(settings, false, false);
    let stats = Stats::default();
    let mut chain = VoiceChain::new(&controls);
    let mut stage = OutputStage::new(&controls);
    let mut run = Run {
        out: input.to_vec(),
        compressor: Vec::new(),
        limiter: Vec::new(),
        vad: Vec::new(),
        clipped: 0,
    };
    for frame in run.out.as_chunks_mut::<FRAME>().0 {
        chain.process(frame, &controls, &stats, |_, _| {});
        let report = stage.process(frame, &controls);
        run.compressor.push(stats.compressor_reduction.take());
        run.limiter.push(report.limiter_db);
        run.vad.push(stats.vad.load());
        run.clipped += report.clipped;
    }
    run
}

/// Phổ công suất trung bình, cửa sổ Hann chồng một nửa.
fn spectrum(x: &[f32]) -> Vec<f64> {
    use std::f64::consts::TAU;
    let bits = WINDOW.trailing_zeros();
    let mut sum = vec![0.0; WINDOW / 2];
    for part in x.windows(WINDOW).step_by(WINDOW / 2) {
        let (mut re, mut im) = (vec![0.0f64; WINDOW], vec![0.0f64; WINDOW]);
        for (i, s) in part.iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * i as f64 / WINDOW as f64).cos();
            re[i.reverse_bits() >> (usize::BITS - bits)] = f64::from(*s) * window;
        }
        let mut half = 1;
        while half < WINDOW {
            for k in 0..half {
                let (sin, cos) = (-TAU * k as f64 / (2 * half) as f64).sin_cos();
                for a in (k..WINDOW).step_by(2 * half) {
                    let b = a + half;
                    let (tr, ti) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                    (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                    (re[a], im[a]) = (re[a] + tr, im[a] + ti);
                }
            }
            half *= 2;
        }
        for (s, (r, i)) in sum.iter_mut().zip(re.iter().zip(&im)) {
            *s += r * r + i * i;
        }
    }
    sum
}

/// Với mỗi dải: mức ra so với mức vào, dB; và mức mà `bands` phải cho ở đúng phổ đó.
fn compare(input: &[f32], output: &[f32], bands: &[Band]) -> [(f64, f64); CENTRES.len()] {
    let (input, output) = (spectrum(input), spectrum(output));
    let hz = f64::from(SAMPLE_RATE) / WINDOW as f64;
    CENTRES.map(|centre| {
        let from = (centre / 2f64.powf(1.0 / 6.0) / hz).ceil() as usize;
        let to = (centre * 2f64.powf(1.0 / 6.0) / hz) as usize;
        let power = |x: &[f64]| x[from..=to].iter().sum::<f64>().max(1e-30);
        let shaped: f64 = (from..=to)
            .map(|i| input[i] * 10f64.powf(total_response_db(bands, i as f64 * hz) / 10.0))
            .sum();
        let db = |ratio: f64| 10.0 * ratio.max(1e-30).log10();
        (
            db(power(&output) / power(&input)),
            db(shaped / power(&input)),
        )
    })
}

/// Mỗi preset và mỗi thanh đổi giọng trong bản ghi bao nhiêu dB. Chỉ bật EQ, để không lẫn phần của module khác.
fn measure_eq(voice: &[f32]) {
    // Nhỏ đi 12 dB: thanh kéo hết cỡ cũng không chạm trần.
    let input: Vec<f32> = voice.iter().map(|v| v * 0.25).collect();
    let mut settings = DspSettings::default();
    settings.high_pass.enabled = false;
    settings.denoise.enabled = false;
    settings.gate.enabled = false;
    settings.compressor.enabled = false;
    println!("\nEQ trên giọng thật: đo được / tính từ band, dB");
    print!("{:<14}", "");
    for centre in CENTRES {
        print!("{:>14}", format!("{centre:.0} Hz"));
    }
    println!();
    let presets = SIMPLE.map(|p| (format!("{p:?}"), p.tone()));
    let mut worst = 0.0f64;
    for (name, tone) in presets.into_iter().chain(slider_steps()) {
        settings.eq.tone = tone;
        let controls = Controls::new(&settings, false, false);
        let mut out = input.clone();
        VoiceChain::new(&controls).process(&mut out, &controls, &Stats::default(), |_, _| {});
        let aligned = &input[..input.len() - RNNOISE_DELAY];
        print!("{name:<14}");
        for (real, expected) in compare(aligned, &out[RNNOISE_DELAY..], &settings.eq.bands()) {
            print!("{:>14}", format!("{real:+.1} / {expected:+.1}"));
            worst = worst.max((real - expected).abs());
        }
        println!();
    }
    println!("lệch lớn nhất giữa đo và tính: {worst:.2} dB");
}

fn run_file(path: &str, mut settings: DspSettings) -> Result<(), String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if (spec.sample_rate, spec.channels) != (SAMPLE_RATE, 1) {
        return Err("cần file 48 kHz mono".into());
    }
    let samples = reader.samples::<i16>();
    let voice: Vec<f32> = samples
        .map(|s| s.map(|v| f32::from(v) / 32768.0).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let peak = voice.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    settings.input_gain_db = 0.0;
    measure_eq(&voice);
    println!(
        "\nbản ghi {:.1} giây, đỉnh {:.1} dB; Output gain {:+.1} dB, khử noise {:.0}%, compressor {:.0} dB {:.1}:1",
        voice.len() as f32 / SAMPLE_RATE as f32,
        linear_to_db(peak),
        settings.output_gain_db,
        settings.denoise.amount,
        settings.compressor.threshold_db,
        settings.compressor.ratio
    );
    for (name, target) in [
        ("nói như trong file", None),
        ("nói lớn, đỉnh vào -3 dB", Some(-3.0)),
    ] {
        let gain = target.map_or(1.0, |t| db_to_linear(t) / peak);
        let input: Vec<f32> = voice.iter().map(|v| v * gain).collect();
        let mut natural = None;
        println!("\n{name}:");
        println!(
            "preset     mức theo tai  compressor TB / p95 / max   limiter TB / max, % khung >1 dB   đỉnh ra  chặn cứng"
        );
        for preset in SIMPLE {
            settings.eq.enabled = true;
            settings.eq.select(preset);
            let run = process(&input, &settings);
            // VAD đi trước tiếng một khung vì RNNoise trễ đúng một khung.
            const _: () = assert!(RNNOISE_DELAY == FRAME);
            let mut speech: Vec<bool> = run.vad.iter().map(|v| *v > 0.6).collect();
            speech.insert(0, false);
            let level = loudness(&run.out, &speech);
            let base = *natural.get_or_insert(level);
            let pick = |x: &[f32]| -> Vec<f32> {
                let mut v: Vec<f32> = x
                    .iter()
                    .zip(&speech)
                    .filter_map(|(v, s)| s.then_some(*v))
                    .collect();
                v.sort_by(f32::total_cmp);
                v
            };
            let (comp, lim) = (pick(&run.compressor), pick(&run.limiter));
            if comp.is_empty() {
                return Err("không thấy giọng nói trong bản ghi".into());
            }
            let mean = |x: &[f32]| x.iter().sum::<f32>() / x.len() as f32;
            let busy = lim.iter().filter(|v| **v > 1.0).count() as f32 / lim.len() as f32;
            let out_peak = run.out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            println!(
                "{:<9} {level:6.1} ({:+.1})      {:4.1} / {:4.1} / {:4.1}             {:4.2} / {:4.1}, {:4.1}%               {:5.1}   {}",
                format!("{preset:?}"),
                level - base,
                mean(&comp),
                comp[comp.len() * 95 / 100],
                comp[comp.len() - 1],
                mean(&lim),
                lim[lim.len() - 1],
                busy * 100.0,
                linear_to_db(out_peak),
                run.clipped
            );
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

/// Chờ, và trả về mức lớn nhất đã gửi tới đầu ra chính trong lúc đó. Dùng RMS chạy 300 ms vì `poll` đã lấy mất
/// số đỉnh; đọc mỗi 10 ms nên không tiếng nào lọt qua mà không thấy. Im lặng tuyệt đối thì đúng bằng 0.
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

/// Đường chính: underrun, đầu ra cạn, overrun, mẫu bỏ, mic mất gói.
fn counters(s: &Stats) -> [u64; 5] {
    [
        &s.underruns,
        &s.device_dry,
        &s.overruns,
        &s.dropped_samples,
        &s.capture_glitches,
    ]
    .map(|c| c.load(Relaxed))
}

fn run_live(mic: &str, output: &str, ears: &str, dsp: DspSettings) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let list = list_devices();
    let mic = find(&list.inputs, mic)?;
    let output = find(&list.outputs, output)?;
    let ears = find(&list.outputs, ears)?;
    let data = std::env::temp_dir().join(format!("ninevox-presets-{}", std::process::id()));
    let mut s = Session::open(data.join("config.json"), || {});
    // Mute trước khi có bất cứ thiết bị nào được mở.
    s.set_muted(true);
    s.config.input = Some(to_ref(&mic));
    s.config.output = Some(to_ref(&output));
    s.config.monitor.device = Some(to_ref(&ears));
    s.config.monitor.volume_db = -30.0;
    s.config.dsp = dsp;
    let result = switch_everything(&mut s);
    s.stop();
    let _ = std::fs::remove_dir_all(&data);
    result
}

fn switch_everything(s: &mut Session) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    while s.devices().generation == 0 && Instant::now() < deadline {
        settle(s, 0.05);
    }
    s.set_monitor(true);
    while !matches!(s.monitor(), MonitorView::Listening(_)) {
        if Instant::now() > deadline {
            return Err(format!("không bật được nghe thử: {:?}", s.monitor()));
        }
        settle(s, 0.05);
    }
    // Số đếm lúc hai thiết bị vừa mở không tính.
    let mut sent = settle(s, 1.5);
    let started = Instant::now();
    let before = counters(s.stats().ok_or("chưa chạy")?);
    let ear_before = s.monitor_stats().map_or(0, Stats::interruptions);

    let mut changes = 0;
    for preset in SIMPLE {
        s.config.dsp.eq.select(preset);
        let (mut vad, mut compressor, mut limiter) = (0.0f32, 0.0f32, 0.0f32);
        for _ in 0..20 {
            sent = sent.max(settle(s, 0.1));
            vad = vad.max(s.meters.vad);
            compressor = compressor.max(s.meters.compressor);
            limiter = limiter.max(s.meters.limiter);
        }
        let voice = if vad > 0.6 {
            "có giọng"
        } else {
            "không có giọng"
        };
        println!(
            "{preset:<8?} {voice}, compressor tối đa {compressor:.1} dB, limiter {limiter:.1} dB"
        );
        for eq_on in [false, true] {
            s.config.dsp.eq.enabled = eq_on;
            sent = sent.max(settle(s, 0.25));
        }
        for bypass in [true, false] {
            s.set_bypass(bypass);
            sent = sent.max(settle(s, 0.25));
        }
        changes += 5;
    }
    s.config.dsp.eq.select(EqPreset::Natural);
    for (_, tone) in slider_steps() {
        s.config.dsp.eq.tone = tone;
        sent = sent.max(settle(s, 0.2));
        changes += 1;
    }

    let main = s.stats().ok_or("đường tiếng đã dừng")?;
    let ear = s.monitor_stats().ok_or("nghe thử đã dừng")?;
    let after = counters(main);
    let ear_after = ear.interruptions();
    println!(
        "{changes} lần đổi trong {:.0} giây; trễ tới CABLE {:.1} ms, tới tai nghe {:.1} ms\nđường chính ngắt {before:?} -> {after:?}; nghe thử ngắt {ear_before} -> {ear_after}; mức lớn nhất gửi tới CABLE {sent:e}",
        started.elapsed().as_secs_f32(),
        main.latency().total(),
        main.monitor_latency(ear).total()
    );
    if sent != 0.0 || after != before || ear_after != ear_before {
        return Err("đường gửi đi không im lặng, hoặc có tiếng bị ngắt".into());
    }
    Ok(())
}
