//! Chạy `ninevox-beatrice.exe` thật cạnh chuỗi DSP thật, theo nhịp thời gian thật nhưng không mở thiết bị nào.
//!
//! Engine là bộ nối thẳng hoặc plugin VST3 giả ở `examples/fake_vst3.rs`; không test nào dùng Beatrice.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ninevox::ai::host::{AiHost, AiState, AiView, label};
use ninevox::ai::{AiSetup, EngineChoice, Problem};
use ninevox::audio::stats::{Controls, Stats};
use ninevox::dsp::FRAME;
use ninevox::dsp::chain::VoiceChain;
use ninevox::dsp::settings::{DspSettings, VoiceKind, VoiceMode};

const TICK: Duration = Duration::from_millis(10);

/// Thư mục tạm của một test, tự xóa.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/test-tmp")
            .join(format!("sidecar-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Plugin giả trong bundle đúng cấu trúc, và model giả có cách cư xử này.
    fn setup(&self, behaviour: &str) -> AiSetup {
        let exe = Path::new(env!("CARGO_BIN_EXE_ninevox-beatrice"));
        let plugin = exe.with_file_name("examples").join("fake_vst3.dll");
        assert!(plugin.is_file(), "chạy `cargo test` để dựng cả examples");
        let bundle = self.0.join(r"engine\Fake.vst3\Contents\x86_64-win");
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::copy(&plugin, bundle.join("Fake.vst3")).unwrap();
        let model = self.0.join("model");
        std::fs::create_dir_all(&model).unwrap();
        let toml = format!(
            "[model]\nversion = \"2.0.0-rc.0\"\nname = \"{behaviour}\"\n[voice.0]\nname = \"a\"\n"
        );
        std::fs::write(model.join("thu.toml"), toml).unwrap();
        for name in [
            "phone_extractor",
            "pitch_estimator",
            "speaker_embeddings",
            "waveform_generator",
            "embedding_setter",
        ] {
            std::fs::write(model.join(format!("{name}.bin")), [1; 16]).unwrap();
        }
        let text = |path: PathBuf| path.to_str().unwrap().to_owned();
        AiSetup {
            engine: EngineChoice::Beatrice,
            engine_dir: text(self.0.join("engine")),
            model_dir: text(model),
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        // Windows có thể giữ DLL thêm một nhịp sau khi sidecar thoát.
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                return;
            }
            std::thread::sleep(TICK);
        }
    }
}

fn passthrough() -> AiSetup {
    AiSetup {
        engine: EngineChoice::Passthrough,
        ..Default::default()
    }
}

/// Một khung mà người nghe nhận, cùng tiếng gốc đi kèm.
struct Heard {
    wet: Vec<f32>,
    dry: Vec<f32>,
    ai: bool,
    /// Độ trễ của khâu AI và của Voice changer DSP, ms.
    delays: (f32, f32),
}

/// NineVox thu nhỏ: chuỗi DSP chạy mỗi 10 ms trên một luồng, và luồng quản lý sidecar.
struct Rig {
    controls: Arc<Controls>,
    host: AiHost,
    settings: DspSettings,
    setup: AiSetup,
    stop: Arc<AtomicBool>,
    audio: Option<JoinHandle<Vec<Heard>>>,
}

impl Rig {
    fn new(setup: AiSetup, test_plugin: bool) -> Self {
        // Chỉ còn khâu đổi giọng, để so được từng mẫu.
        let mut settings = DspSettings::default();
        settings.high_pass.enabled = false;
        settings.denoise.enabled = false;
        settings.gate.enabled = false;
        settings.compressor.enabled = false;
        let controls = Arc::new(Controls::new(&settings, false, false));
        let exe = PathBuf::from(env!("CARGO_BIN_EXE_ninevox-beatrice"));
        let host = AiHost::start_with(controls.clone(), exe, test_plugin);
        let stop = Arc::new(AtomicBool::new(false));
        let (c, s) = (controls.clone(), stop.clone());
        let audio = std::thread::spawn(move || {
            let (mut chain, stats) = (VoiceChain::new(&c), Stats::default());
            let (mut out, started) = (Vec::new(), Instant::now());
            let mut phase = 0.0f32;
            for i in 0.. {
                if s.load(Relaxed) {
                    break;
                }
                // Ngủ tới mốc của khung, như micro giao gói đều nhịp.
                let due = started + TICK * i;
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                let mut frame: Vec<f32> = (0..FRAME)
                    .map(|_| {
                        phase = (phase + 200.0 / 48_000.0).fract();
                        0.2 * (std::f32::consts::TAU * phase).sin()
                    })
                    .collect();
                let mut dry = Vec::new();
                chain.process(&mut frame, &c, &stats, |a, _| dry.extend_from_slice(a));
                let latency = stats.latency();
                out.push(Heard {
                    wet: frame,
                    dry,
                    ai: c.ai.heard.load(Relaxed),
                    delays: (latency.ai, latency.voice),
                });
            }
            out
        });
        let mut rig = Self {
            controls,
            host,
            settings,
            setup,
            stop,
            audio: Some(audio),
        };
        rig.settings.voice.choose(VoiceKind::Ai);
        rig.switch(true);
        rig
    }

    fn switch(&mut self, on: bool) {
        self.settings.voice.set_on(on);
        self.apply();
    }

    fn apply(&mut self) {
        self.controls.params.store(&self.settings);
        self.host.set(&self.setup, &self.settings.voice.ai, true);
    }

    fn wait(&self, what: &str, limit_ms: u64, done: impl Fn(&AiView) -> bool) -> AiView {
        let started = Instant::now();
        loop {
            let view = self.host.view();
            if done(&view) {
                return view;
            }
            assert!(
                started.elapsed() < Duration::from_millis(limit_ms),
                "{what}: còn ở {:?}",
                view.state
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait_heard(&self, on: bool, limit_ms: u64) -> Duration {
        let started = Instant::now();
        let what = if on {
            "nghe thấy AI"
        } else {
            "hết tiếng AI"
        };
        self.wait(what, limit_ms, |_| {
            self.controls.ai.heard.load(Relaxed) == on
        });
        started.elapsed()
    }

    fn finish(&mut self) -> Vec<Heard> {
        self.stop.store(true, Relaxed);
        self.audio.take().unwrap().join().unwrap()
    }
}

/// Ghi lại mã tiến trình để kiểm tra nó đã thoát.
fn is_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/NH", "/FI", &format!("PID eq {pid}")])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains("ninevox-beatrice")
}

fn kill(pid: u32) {
    let done = std::process::Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

fn biggest_step(frames: &[Heard]) -> f32 {
    let all: Vec<f32> = frames.iter().flat_map(|f| f.wet.clone()).collect();
    all.windows(2).fold(0.0, |m, w| m.max((w[1] - w[0]).abs()))
}

/// Bước lớn nhất của chính tiếng thử: sine 200 Hz, mức 0,2.
const STEP: f32 = 0.2 * std::f32::consts::TAU * 200.0 / 48_000.0;

/// Bộ nối thẳng đi hết đường: sẵn sàng, phát, A/B khớp, tắt thì hết trễ, Stop thì tiến trình thoát.
#[test]
fn passthrough_runs_end_to_end_and_never_claims_to_be_beatrice() {
    let mut rig = Rig::new(passthrough(), false);
    let view = rig.wait("sẵn sàng", 5000, |v| v.state == AiState::Ready);
    let info = view.info.unwrap();
    assert!(!info.real);
    assert!(label(&info).contains("AI engine chưa kết nối"));
    let pid = view.pid.unwrap();
    assert!(is_alive(pid));
    rig.wait_heard(true, 5000);
    std::thread::sleep(Duration::from_millis(500));
    let view = rig.host.view();
    assert!(view.usage.private_mb > 0.5, "{:?}", view.usage);

    rig.switch(false);
    rig.wait("tắt", 1000, |v| {
        v.state == AiState::Off && v.pid.is_none()
    });
    assert!(!is_alive(pid), "tắt AI thì sidecar đóng");
    std::thread::sleep(Duration::from_millis(700));
    rig.switch(true);
    let pid = rig.wait("mở lại", 5000, |v| v.pid.is_some()).pid.unwrap();
    // Stop: đường tiếng dừng thì sidecar đóng theo dù công tắc AI vẫn bật.
    rig.host.set(&rig.setup, &rig.settings.voice.ai, false);
    rig.wait("Stop", 1000, |v| v.state == AiState::Off && v.pid.is_none());
    assert!(!is_alive(pid));

    let frames = rig.finish();
    assert!(frames.iter().any(|f| f.ai && f.delays.0 == 20.0));
    assert_eq!(frames.last().unwrap().delays, (0.0, 0.0), "tắt thì hết trễ");
    for (i, f) in frames.iter().enumerate() {
        for (a, b) in f.wet.iter().zip(&f.dry) {
            assert!((a - b).abs() < 1e-3, "khung {i}: {a} và {b}");
        }
    }
    assert!(
        biggest_step(&frames) < 1.2 * STEP,
        "{}",
        biggest_step(&frames)
    );
}

/// Plugin VST3 giả: nạp model, báo độ trễ, đổi cao độ khi đang chạy, A/B vẫn khớp.
#[test]
fn a_vst3_engine_gets_the_model_and_live_settings() {
    let dir = Dir::new("vst3");
    let mut rig = Rig::new(dir.setup("work 3000"), true);
    let info = rig.wait("sẵn sàng", 8000, |v| v.state == AiState::Ready);
    let info = info.info.unwrap();
    assert_eq!((info.latency, info.latency_reported), (1800, true));
    assert!(!info.real, "plugin thử không bao giờ được coi là Beatrice");
    rig.wait_heard(true, 6000);
    std::thread::sleep(Duration::from_millis(400));
    rig.settings.voice.ai.pitch = -12.0;
    rig.apply();
    std::thread::sleep(Duration::from_millis(400));
    let timing = rig.controls.ai.channel().unwrap().timing();
    assert!(timing.work.get().p50 >= 2900.0, "{:?}", timing.work.get());
    let frames = rig.finish();
    let loudness = |frame: &Heard| {
        let top = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        top(&frame.wet) / top(&frame.dry)
    };
    let heard: Vec<&Heard> = frames.iter().filter(|f| f.ai).collect();
    // Mức của plugin giả là 2 lần giá trị 0..1 của cao độ.
    let (before, after) = (heard[20], heard[heard.len() - 1]);
    assert!(
        (loudness(before) - 2.0 * 34.0 / 48.0).abs() < 0.02,
        "{}",
        loudness(before)
    );
    assert!(
        (loudness(after) - 2.0 * 12.0 / 48.0).abs() < 0.02,
        "{}",
        loudness(after)
    );
    assert_eq!(after.delays.0, 57.5);
    for (a, b) in after.wet.iter().zip(&after.dry) {
        assert!(
            (a + 0.5 * b).abs() < 2e-3,
            "hai đường phải khớp: {a} và {b}"
        );
    }
}

/// Đổi model khi đang nói: tiến trình cũ đóng rồi model mới mới nạp, các thanh mới không chạm tới model cũ, độ trễ giữ
/// nguyên, không click, không tính là lỗi. Đổi sang model hỏng thì về tiếng dự phòng, và tiến trình cũ cũng không còn.
#[test]
fn switching_models_while_speaking_is_smooth() {
    let (one, two) = (Dir::new("doi-1"), Dir::new("doi-2"));
    let mut rig = Rig::new(one.setup("work 3000"), true);
    rig.settings.voice.ai.pitch = 0.0;
    rig.apply();
    rig.wait_heard(true, 9000);
    std::thread::sleep(Duration::from_millis(300));
    let old = rig.host.view().pid.unwrap();

    rig.setup = two.setup("work 1000");
    rig.settings.voice.ai.pitch = -12.0;
    rig.apply();
    let silence = rig.wait_heard(false, 1000);
    assert!(silence < Duration::from_millis(400), "{silence:?}");
    let new = rig.wait("model mới", 8000, |v| {
        v.state == AiState::Ready && v.pid.is_some_and(|pid| pid != old)
    });
    assert!(!is_alive(old), "chỉ một sidecar tại một lúc");
    rig.wait_heard(true, 6000);
    std::thread::sleep(Duration::from_millis(200));

    let broken = Path::new(&rig.setup.model_dir).join("phone_extractor.bin");
    let mut bad = one.setup("work 1");
    bad.model_dir = rig.setup.model_dir.replace("doi-2", "doi-khong-co");
    assert!(broken.is_file() && !Path::new(&bad.model_dir).exists());
    rig.setup = bad;
    rig.apply();
    rig.wait("model mất", 1000, |v| {
        v.state == AiState::NotConfigured(Problem::ModelFolderMissing)
    });
    rig.wait_heard(false, 1000);
    assert!(!is_alive(new.pid.unwrap()));
    std::thread::sleep(Duration::from_millis(1600));

    let [_, _, gaps, fallbacks] = rig.controls.ai.counters();
    assert_eq!((gaps, fallbacks, rig.host.view().failures), (0, 0, 0));
    let frames = rig.finish();
    assert_eq!(
        frames.last().unwrap().delays,
        (0.0, 0.0),
        "thôi hẳn thì hết trễ"
    );
    // Hai quãng nghe AI; từ quãng đầu tới hết quãng sau, độ trễ đứng yên nên không chữ nào bị lặp hay nuốt.
    let first = frames.iter().position(|f| f.ai).unwrap();
    let last = frames.iter().rposition(|f| f.ai).unwrap();
    assert!(frames[first..=last].iter().all(|f| f.delays.0 == 57.5));
    let runs = frames.chunk_by(|a, b| a.ai == b.ai).filter(|r| r[0].ai);
    let level = |f: &Heard| f.wet.iter().fold(0.0f32, |m, v| m.max(v.abs())) / 0.2;
    let levels: Vec<(f32, f32)> = runs
        .map(|r| (level(&r[r.len() / 2]), level(&r[r.len() - 1])))
        .collect();
    // Mức của plugin giả là 2 lần giá trị 0..1 của cao độ: 0 là 1,0 còn -12 là 0,5.
    for ((middle, end), wanted) in levels.iter().zip([1.0, 0.5]) {
        assert!((middle - wanted).abs() < 0.03, "{levels:?}");
        assert!(
            (end - wanted).abs() < 0.03,
            "tới khung cuối vẫn là giọng cũ: {levels:?}"
        );
    }
    assert_eq!(levels.len(), 2);
    let step = biggest_step(&frames);
    assert!(step < 1.6 * STEP, "{step} so với {STEP}");
}

/// Kết thúc sidecar giữa lúc đang nói: về tiếng dự phòng trong dưới 1 giây, đường tiếng không ngắt, rồi tự mở lại.
/// Kết thúc nhiều lần thì thôi, và bấm thử lại thì chạy lại.
#[test]
fn killing_the_sidecar_falls_back_then_gives_up_until_asked() {
    let mut rig = Rig::new(passthrough(), false);
    rig.settings.voice.ai.dsp_fallback = false;
    rig.apply();
    let mut slowest = Duration::ZERO;
    for round in 0..4 {
        rig.wait_heard(true, 9000);
        let pid = rig.host.view().pid.unwrap();
        kill(pid);
        slowest = slowest.max(rig.wait_heard(false, 1000));
        if round < 3 {
            rig.wait("dự phòng", 1000, |v| {
                v.state == AiState::Fallback(Problem::Crashed)
            });
        }
    }
    let view = rig.wait("thôi thử", 1000, |v| {
        v.state == AiState::Failed(Problem::Crashed)
    });
    assert_eq!((view.failures, view.pid), (4, None));
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(rig.host.view().pid, None, "không tự mở lại nữa");
    rig.host.retry();
    rig.wait("thử lại", 5000, |v| v.state == AiState::Ready);
    rig.wait_heard(true, 5000);
    let frames = rig.finish();
    println!("về tiếng dự phòng chậm nhất: {slowest:?}");
    assert!(slowest < Duration::from_millis(400), "{slowest:?}");
    // Tiếng không bao giờ mất quá vài khung, và ngoài các khung hụt thì A khớp B.
    let silent: Vec<bool> = frames[10..]
        .iter()
        .map(|f| f.wet.iter().all(|v| v.abs() < 0.01))
        .collect();
    let longest = silent.split(|s| !s).map(<[bool]>::len).max().unwrap();
    assert!(longest <= 5, "im {longest} khung liền");
    assert!(
        biggest_step(&frames) < 1.6 * STEP,
        "{}",
        biggest_step(&frames)
    );
}

/// Dự phòng bằng giọng DSP: có tiếng DSP trong dưới 1 giây sau khi AI chết, và hai bộ không bao giờ cùng chạy.
#[test]
fn the_dsp_voice_takes_over_when_chosen() {
    let mut rig = Rig::new(passthrough(), false);
    rig.settings.voice.mode = VoiceMode::Female;
    rig.settings.voice.ai.dsp_fallback = true;
    rig.apply();
    rig.wait_heard(true, 9000);
    std::thread::sleep(Duration::from_millis(200));
    kill(rig.host.view().pid.unwrap());
    std::thread::sleep(Duration::from_millis(900));
    let frames = rig.finish();
    assert!(!frames.iter().any(|f| f.ai && f.delays.1 > 0.0));
    let died = frames.iter().rposition(|f| f.ai).unwrap();
    let dsp = frames[died..].iter().position(|f| f.delays.1 == 15.0);
    assert!(dsp.unwrap() < 60, "{dsp:?}");
}

/// Mỗi kiểu hỏng của engine: NineVox nói đúng lý do và tiếng thường vẫn chạy đều.
#[test]
fn every_kind_of_broken_engine_is_named() {
    let cases = [
        ("crash 400", Problem::Crashed, true),
        ("hang 400", Problem::Hung, true),
        ("slow 400", Problem::TooSlow, true),
        ("nan 400", Problem::Hung, true),
        ("silent", Problem::NoSound, false),
        ("crash-load", Problem::Crashed, true),
    ];
    std::thread::scope(|scope| {
        for (behaviour, problem, retries) in cases {
            scope.spawn(move || {
                let dir = Dir::new(behaviour);
                let mut rig = Rig::new(dir.setup(behaviour), true);
                let wanted = if retries {
                    AiState::Fallback(problem)
                } else {
                    AiState::Failed(problem)
                };
                rig.wait(behaviour, 12_000, |v| v.state == wanted);
                rig.wait_heard(false, 1000);
                std::thread::sleep(Duration::from_millis(100));
                let last = rig.finish().pop().unwrap();
                for (a, b) in last.wet.iter().zip(&last.dry) {
                    assert!((a - b).abs() < 1e-3, "{behaviour}: {a} và {b}");
                }
            });
        }
    });
}

/// Chữ mà plugin tự in ra không lẫn vào đường điều khiển.
#[test]
fn plugin_output_cannot_fake_a_message() {
    let dir = Dir::new("chatty");
    let rig = Rig::new(dir.setup("chatty"), true);
    rig.wait("sẵn sàng", 8000, |v| v.state == AiState::Ready);
    rig.wait_heard(true, 6000);
    assert_eq!(rig.host.view().failures, 0);
}

/// Bản thường chỉ nhận Beatrice; thiếu engine hay model thì không mở tiến trình nào.
#[test]
fn other_plugins_and_missing_files_are_refused() {
    let dir = Dir::new("tu-choi");
    let setup = dir.setup("work 1");
    let mut rig = Rig::new(setup.clone(), false);
    rig.wait("không phải Beatrice", 8000, |v| {
        v.state == AiState::Failed(Problem::NotBeatrice)
    });
    let model = Path::new(&setup.model_dir).join("phone_extractor.bin");
    std::fs::remove_file(&model).unwrap();
    rig.host.retry();
    let view = rig.wait("thiếu model", 3000, |v| {
        v.state == AiState::NotConfigured(Problem::ModelIncomplete)
    });
    assert_eq!(view.pid, None);
    rig.setup = AiSetup::default();
    rig.apply();
    rig.wait("chưa chọn", 3000, |v| {
        v.state == AiState::NotConfigured(Problem::EngineNotChosen)
    });
    let frames = rig.finish();
    assert!(frames.iter().all(|f| !f.ai && f.delays == (0.0, 0.0)));
    assert!(
        frames[2..].iter().all(|f| f.wet == f.dry),
        "tiếng không đổi"
    );
}

/// NineVox biến mất: đầu kia của stdin đóng thì sidecar tự thoát. Mở bằng tay thì thoát ngay.
#[test]
fn a_sidecar_never_outlives_ninevox() {
    use std::process::{Command, Stdio};
    let exe = env!("CARGO_BIN_EXE_ninevox-beatrice");
    let wait = |child: &mut std::process::Child| {
        let started = Instant::now();
        while child.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(2), "không thoát");
            std::thread::sleep(TICK);
        }
    };
    let mut alone = Command::new(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    wait(&mut alone);

    let app = ninevox::ai::ipc::AppEnd::create().unwrap();
    let mut child = Command::new(exe)
        .arg(app.name())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none(), "đang chờ lệnh");
    drop(child.stdin.take());
    wait(&mut child);
}
