//! Đo đường tiếng trên thiết bị thật, không cần giao diện.
//!
//! ```text
//! soak list
//! soak "<micro>" "<đầu ra>" <giây> [tùy chọn]
//! soak matrix "<micro>" "<đầu ra>" <giây mỗi dòng> [tùy chọn]
//! soak clock "<thiết bị phát>" [chu kỳ, mẫu]
//! soak clock-in "<micro>" ["<nơi phát nhiễu thử>"]
//! ```
//!
//! Tùy chọn:
//! * `mode=safe|balanced|low`, `buffer=<ms>`, `period=<mẫu>`: cấu hình đo (không dùng cho matrix).
//! * `e2e="CABLE Output"`: đo trễ thật từ micro tới đầu thu này. Mặc định đo tới loopback của đầu ra.
//! * `mute`: xuất im lặng, không đo được trễ thật. `record`: ghi thử 10 giây ra WAV.
//! * `monitor="<tai nghe>"`: bật nghe thử ở thiết bị này suốt phiên; `monitor_db=<dB>` là âm lượng (mặc định
//!   -40). Dòng số liệu của nhánh nghe thử in riêng, và trễ thật tới loopback của tai nghe được đo ở đầu và
//!   cuối phiên, kể cả khi `mute`.
//! * `signal="CABLE Input"`: phát nhiễu rất nhỏ (-51 dBFS) vào thiết bị này suốt phiên, để đo khi phòng im. Dùng
//!   với micro là "CABLE Output" và một đầu ra khác không ai dùng.
//! * `voice=deep|female|cycle|compare`: bật đổi giọng; `cycle` cứ 20 giây lại đổi qua các preset và tắt; `compare`
//!   đo trễ thật khi tắt và khi bật, xen kẽ trong cùng một phiên.
//! * `ai=passthrough|test|beatrice`: bật giọng AI qua sidecar thật. `test` nhận plugin thử ở `examples/fake_vst3.rs`;
//!   cùng với `beatrice` nó cần `engine=<thư mục>` và `model=<thư mục>`. `ai_compare`: đo trễ thật khi tắt và khi bật,
//!   xen kẽ trong cùng một phiên. `kill=<giây>`: cứ chừng ấy giây lại kết thúc sidecar do công cụ này mở, rồi đo xem bao
//!   lâu thì về tiếng dự phòng và bao lâu thì có lại tiếng AI.
//! * `flat`: tắt mọi khâu khác của DSP, và đo trễ thật ngay trên tiếng ở B thay vì ở A.
//! * `bypass`: nghe tiếng gốc suốt phiên thay vì tiếng đã xử lý.
//! * `force`: vẫn chạy khi có ứng dụng khác đang thu tiếng từ đầu `e2e`.
//!
//! Trễ thật tính bằng tương quan chéo giữa micro và đầu thu theo mốc QPC của WASAPI. Lúc đo thì tạm
//! chuyển sang Bypass: đường gốc trễ đúng bằng đường đã xử lý, mà lại giống micro hơn. Mẫu chỉ nằm
//! trong RAM; âm thanh chỉ được lưu ra file khi có `record`.
//!
//! `clock` phát nhiễu rất nhỏ (-57 dBFS) ra một thiết bị rồi so hai mốc thời gian độc lập của cùng một mẫu:
//! lúc nó được phát theo `IAudioClock` (thứ NineVox dùng để tính hàng đợi) và mốc của loopback (thứ dùng
//! để đo trễ thật). Nó cũng cho biết thiết bị lấy bao nhiêu mẫu mỗi lần và đều tới đâu. `clock-in` thu cùng
//! một micro bằng cách mở của NineVox và cách mở của công cụ này rồi so mốc thời gian của cùng một tiếng.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

use ninevox::ai::host::{AiHost, AiState, label, sidecar_path};
use ninevox::ai::{AiSetup, EngineChoice};
use ninevox::audio::devices::{ComGuard, DeviceInfo, list_devices};
use ninevox::audio::engine::{Engine, EngineConfig, Status, StreamPath};
use ninevox::audio::latency::LatencyMode;
use ninevox::audio::monitor::MonitorStatus;
use ninevox::audio::stats::{Controls, FrameTime, Stats, linear_to_db};
use ninevox::dsp::settings::{DeepVoice, DspSettings, FemaleVoice, VoiceKind, VoiceMode};
use ninevox::recording::{RecordKind, RecordStatus};
use ninevox::{config, logging};
use wasapi::{
    DeviceEnumerator, Direction, SampleType, SessionState, StreamMode, TimingMode, WasapiError,
    WaveFormat,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::System::WindowsProgramming::QueryProcessCycleTime;

struct Options {
    mode: LatencyMode,
    buffer_ms: Option<u32>,
    period: Option<u32>,
    mute: bool,
    record: bool,
    bypass: bool,
    force: bool,
    e2e: Option<String>,
    monitor: Option<String>,
    monitor_db: f32,
    signal: Option<String>,
    voice: Voice,
    ai: Option<AiSetup>,
    ai_test: bool,
    ai_compare: bool,
    kill: Option<u64>,
    flat: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Voice {
    Off,
    On(VoiceMode),
    Cycle,
    Compare,
}

/// Bước thứ `i` của `voice=cycle`: ba preset trầm, ba preset nữ, rồi tắt.
fn voice_step(i: u64) -> DspSettings {
    let mut s = DspSettings::default();
    let i = i as usize % 7;
    s.voice.enabled = i < 6;
    s.voice.mode = VoiceMode::ALL[i / 3 % 2];
    s.voice.deep = DeepVoice::presets()[i % 3].1;
    s.voice.female = FemaleVoice::presets()[i % 3].1;
    s
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            mode: LatencyMode::default(),
            buffer_ms: None,
            period: None,
            mute: false,
            record: false,
            bypass: false,
            force: false,
            e2e: None,
            monitor: None,
            monitor_db: -40.0,
            signal: None,
            voice: Voice::Off,
            ai: None,
            ai_test: false,
            ai_compare: false,
            kill: None,
            flat: false,
        };
        let mut setup = AiSetup::default();
        let number = |v: &str| v.parse().map_err(|_| format!("số không hợp lệ: {v}"));
        for arg in args {
            match arg.split_once('=').unwrap_or((arg, "")) {
                ("mode", "safe") => o.mode = LatencyMode::Safe,
                ("mode", "balanced") => o.mode = LatencyMode::Balanced,
                ("mode", "low") => o.mode = LatencyMode::Low,
                ("buffer", v) => o.buffer_ms = Some(number(v)?),
                ("period", v) => o.period = Some(number(v)?),
                ("e2e", v) => o.e2e = Some(v.to_owned()),
                ("signal", v) => o.signal = Some(v.to_owned()),
                ("monitor", v) => o.monitor = Some(v.to_owned()),
                ("monitor_db", v) => {
                    o.monitor_db = v.parse().map_err(|_| format!("số không hợp lệ: {v}"))?;
                }
                ("voice", "deep") => o.voice = Voice::On(VoiceMode::Deep),
                ("voice", "female") => o.voice = Voice::On(VoiceMode::Female),
                ("voice", "cycle") => o.voice = Voice::Cycle,
                ("voice", "compare") => o.voice = Voice::Compare,
                ("ai", "passthrough") => {
                    setup.engine = EngineChoice::Passthrough;
                    o.ai = Some(AiSetup::default());
                }
                ("ai", "beatrice") => o.ai = Some(AiSetup::default()),
                ("ai", "test") => {
                    o.ai = Some(AiSetup::default());
                    o.ai_test = true;
                }
                ("engine", v) => setup.engine_dir = v.to_owned(),
                ("model", v) => setup.model_dir = v.to_owned(),
                ("ai_compare", "") => o.ai_compare = true,
                ("kill", v) => o.kill = Some(number(v)?.into()),
                ("flat", "") => o.flat = true,
                ("mute", "") => o.mute = true,
                ("record", "") => o.record = true,
                ("bypass", "") => o.bypass = true,
                ("force", "") => o.force = true,
                _ => return Err(format!("tùy chọn không hiểu: {arg}")),
            }
        }
        o.ai = o.ai.map(|_| setup);
        Ok(o)
    }

    /// Thông số tiếng của cả phiên; `ai` là giọng AI đang bật.
    fn dsp(&self, ai: bool) -> DspSettings {
        let mut dsp = DspSettings::default();
        if self.flat {
            dsp.high_pass.enabled = false;
            dsp.denoise.enabled = false;
            dsp.gate.enabled = false;
            dsp.eq.enabled = false;
            dsp.compressor.enabled = false;
        }
        if let Voice::On(mode) = self.voice {
            dsp.voice.choose(VoiceKind::Dsp(mode));
            dsp.voice.set_on(true);
        }
        if ai {
            dsp.voice.choose(VoiceKind::Ai);
            dsp.voice.set_on(true);
            // Plugin thử trả về đúng tiếng gốc đảo dấu ở mức này, để so được mức.
            dsp.voice.ai.pitch = if self.ai_test { 0.0 } else { 10.0 };
        }
        dsp
    }
}

/// Đường đo: micro, đầu ra của NineVox, và nơi nghe lại để đo trễ.
struct Route {
    input: DeviceInfo,
    output: DeviceInfo,
    listen_id: String,
    /// Tai nghe nghe thử.
    monitor_id: Option<String>,
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let _com = ComGuard::new()?;
    let list = list_devices();
    if args.first().is_some_and(|a| a == "clock") {
        let device = find(&list.outputs, args.get(1).ok_or("thiếu thiết bị phát")?)?;
        refuse_if_heard(device, &list.inputs)?;
        let period = args.get(2).and_then(|v| v.parse().ok());
        return clock_check(device, period).map_err(|e| e.to_string());
    }
    if args.first().is_some_and(|a| a == "clock-in") {
        let mic = find(&list.inputs, args.get(1).ok_or("thiếu micro")?)?;
        let noise = args.get(2).map(|a| find(&list.outputs, a)).transpose()?;
        if let Some(noise) = noise {
            refuse_if_heard(noise, &list.inputs)?;
        }
        return clock_in_check(mic, noise);
    }
    let (matrix, args) = match args.first().map(String::as_str) {
        Some("matrix") => (true, &args[1..]),
        _ => (false, &args[..]),
    };
    if args.len() < 3 {
        return print_devices(&list.inputs, &list.outputs);
    }
    let options = Options::parse(&args[3..])?;
    let input = find(&list.inputs, &args[0])?.clone();
    let output = find(&list.outputs, &args[1])?.clone();
    let seconds: u64 = args[2].parse().map_err(|_| "số giây không hợp lệ")?;
    let listen_id = match &options.e2e {
        Some(name) => find(&list.inputs, name)?.id.clone(),
        None => output.id.clone(),
    };
    let monitor_id = match &options.monitor {
        Some(name) => Some(find(&list.outputs, name)?.id.clone()),
        None => None,
    };
    if options.e2e.is_some() && !options.mute && !options.force {
        let listeners = active_listeners(&listen_id).map_err(|e| e.to_string())?;
        if !listeners.is_empty() {
            return Err(format!(
                "Tiến trình {listeners:?} đang thu tiếng từ đầu này và sẽ nghe thấy micro. \
                 Dừng nó, thêm `mute`, hoặc thêm `force` nếu bạn muốn vậy."
            ));
        }
    }
    let _ = logging::init(&config::app_dir().join("logs"));
    println!("{} -> {}", input.name, output.name);
    let route = Route {
        input,
        output,
        listen_id,
        monitor_id,
    };
    let playing = match &options.signal {
        Some(name) => {
            let target = find(&list.outputs, name)?;
            refuse_if_heard(target, &list.inputs)?;
            let id = target.id.clone();
            let done = Arc::new(AtomicBool::new(false));
            let flag = done.clone();
            let player = std::thread::spawn(move || play_noise(&id, &flag));
            Some((done, player))
        }
        None => None,
    };
    let result = if matrix {
        run_matrix(&route, seconds, &options)
    } else {
        run_single(&route, seconds, &options)
    };
    if let Some((done, player)) = playing {
        done.store(true, Relaxed);
        let played = player.join().expect("luồng phát nhiễu");
        played.map_err(|e| format!("không phát được nhiễu thử: {e}"))?;
    }
    result
}

/// Không phát nhiễu thử vào cáp ảo khi có ứng dụng đang thu ở đầu kia: người trong cuộc gọi sẽ nghe thấy.
fn refuse_if_heard(target: &DeviceInfo, inputs: &[DeviceInfo]) -> Result<(), String> {
    if !target.name.contains("CABLE") {
        return Ok(());
    }
    for cable in inputs.iter().filter(|d| d.name.contains("CABLE")) {
        let listeners = active_listeners(&cable.id).map_err(|e| e.to_string())?;
        if !listeners.is_empty() {
            return Err(format!(
                "Tiến trình {listeners:?} đang thu từ {} và sẽ nghe thấy nhiễu thử.",
                cable.name
            ));
        }
    }
    Ok(())
}

/// Nhiễu trắng đều, lặp lại được, giống nhau ở hai tai.
struct Noise {
    seed: u32,
    amplitude: f64,
}

impl Noise {
    fn new(amplitude: f64) -> Self {
        Self {
            seed: 0x1234_5678,
            amplitude,
        }
    }

    fn next(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        ((f64::from(self.seed) / f64::from(u32::MAX) - 0.5) * 2.0 * self.amplitude) as f32
    }

    /// `n` frame hai kênh; giữ lại bản mono trong `sent`.
    fn stereo(&mut self, n: usize, mut sent: impl FnMut(f32)) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(n * 8);
        for _ in 0..n {
            let v = self.next();
            sent(v);
            bytes.extend_from_slice(&v.to_le_bytes());
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes
    }
}

fn play_noise(id: &str, done: &AtomicBool) -> Result<(), WasapiError> {
    let _com = ComGuard::new().expect("COM");
    let mut client = DeviceEnumerator::new()?
        .get_device(id)?
        .get_iaudioclient()?;
    let format = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None);
    let mode = StreamMode::PollingShared {
        autoconvert: true,
        buffer_duration_hns: 1_000_000,
    };
    client.initialize_client(&format, Direction::Render, mode, None)?;
    let render = client.get_audiorenderclient()?;
    let mut noise = Noise::new(0.005);
    let mut started = false;
    while !done.load(Relaxed) {
        let n = client.get_available_space_in_frames()? as usize;
        if n > 0 {
            render.write_to_device(&noise.stereo(n, |_| ()), None)?;
        }
        if !started {
            client.start_stream()?;
            started = true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    client.stop_stream()
}

fn print_devices(inputs: &[DeviceInfo], outputs: &[DeviceInfo]) -> Result<(), String> {
    let enumerator = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    for (title, devices) in [("VÀO", inputs), ("RA", outputs)] {
        for d in devices {
            let mark = if d.is_default { "*" } else { " " };
            println!("{title:4}{mark} {} [{}]", d.name, d.format);
            let timing = || -> Result<String, WasapiError> {
                let client = enumerator.get_device(&d.id)?.get_iaudioclient()?;
                let (default, min) = client.get_device_period()?;
                let mix = client.get_mixformat()?;
                let range = client.get_shared_mode_engine_period(&mix).map_or_else(
                    |_| "IAudioClient3: không".to_owned(),
                    |r| {
                        format!(
                            "IAudioClient3: {}..{} mẫu, bội số {}",
                            r.min, r.max, r.fundamental
                        )
                    },
                );
                Ok(format!(
                    "mặc định {:.1} ms, tối thiểu {:.1} ms (chỉ exclusive); {range}",
                    default as f32 / 1e4,
                    min as f32 / 1e4
                ))
            };
            println!("        {}", timing().unwrap_or_else(|e| e.to_string()));
        }
    }
    Ok(())
}

/// PID của các tiến trình khác đang thu tiếng từ một đầu thu.
fn active_listeners(id: &str) -> Result<Vec<u32>, WasapiError> {
    let device = DeviceEnumerator::new()?.get_device(id)?;
    let sessions = device
        .get_iaudiosessionmanager()?
        .get_audiosessionenumerator()?;
    let mut pids = Vec::new();
    for i in 0..sessions.get_count()? {
        let session = sessions.get_session(i)?;
        if matches!(session.get_state()?, SessionState::Active) {
            pids.push(session.get_process_id()?);
        }
    }
    Ok(pids)
}

fn start(route: &Route, o: &Options) -> Result<(Engine, Arc<Controls>), String> {
    let controls = Arc::new(Controls::new(&o.dsp(false), o.mute, o.bypass));
    let engine = Engine::start(
        EngineConfig {
            input_id: route.input.id.clone(),
            output_id: route.output.id.clone(),
            mode: o.mode,
            buffer_ms: o.buffer_ms,
            period_override: o.period,
            // Công cụ đo phải thấy đúng cấu hình được yêu cầu, kể cả khi nó hỏng.
            auto_step_back: false,
        },
        controls.clone(),
    );
    while matches!(engine.status(), Status::Starting) {
        std::thread::sleep(Duration::from_millis(10));
    }
    match engine.status() {
        Status::Running { .. } => Ok((engine, controls)),
        other => Err(format!("{other:?}")),
    }
}

/// Số chu kỳ CPU tiến trình này đã dùng. `GetProcessTimes` chỉ tăng theo nấc ~16 ms, quá thô cho
/// một đường tiếng tốn dưới 1% của một nhân.
fn cpu_cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: con trỏ tới biến cục bộ hợp lệ, handle giả của chính tiến trình.
    let _ = unsafe { QueryProcessCycleTime(GetCurrentProcess(), &mut cycles) };
    cycles
}

/// Phần trăm một nhân từ `since`, quy đổi theo xung cơ bản đo được từ TSC.
fn cpu_percent(since: (u64, Instant, u64)) -> f64 {
    let (cycles, _, tsc) = since;
    (cpu_cycles() - cycles) as f64 / (read_tsc() - tsc) as f64 * 100.0
}

fn cpu_mark() -> (u64, Instant, u64) {
    (cpu_cycles(), Instant::now(), read_tsc())
}

fn read_tsc() -> u64 {
    // SAFETY: mọi CPU x86_64 đều có lệnh RDTSC.
    unsafe { std::arch::x86_64::_rdtsc() }
}

fn run_matrix(route: &Route, seconds: u64, base: &Options) -> Result<(), String> {
    // (nhãn, chu kỳ đầu ra, buffer). Dòng đầu là đúng cấu hình của NineVox 0.0.
    let rows: [(&str, Option<u32>, Option<u32>); 10] = [
        ("0.0 cũ", None, Some(30)),
        ("mặc định", None, Some(25)),
        ("mặc định", None, Some(20)),
        ("5 ms", Some(240), Some(30)),
        ("5 ms", Some(240), Some(20)),
        ("5 ms", Some(240), None),
        ("5 ms", Some(240), Some(15)),
        ("4 ms", Some(192), None),
        ("3 ms", Some(144), None),
        ("tối thiểu", Some(128), None),
    ];
    println!(
        "| Cấu hình | Chu kỳ ra | Buffer ra | Mục tiêu | Micro | Fill | Hàng đợi | Ước tính | Đo thật (r) | Under/cạn/over | Bỏ/glitch | Biên | Ghi 1 phần | CPU |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for (label, period, buffer_ms) in rows {
        let options = Options {
            mode: LatencyMode::Safe,
            buffer_ms,
            period,
            e2e: None,
            monitor: None,
            signal: None,
            ai: None,
            ..*base
        };
        let (engine, controls) = start(route, &options)?;
        std::thread::sleep(Duration::from_secs(1));
        let cpu = cpu_mark();
        std::thread::sleep(Duration::from_secs(1));
        // Đo CPU trước khi bật các luồng nghe lại, để chỉ tính đường tiếng.
        let began = cpu.1;
        let cpu = cpu_percent(cpu);
        let measured = if base.mute {
            None
        } else {
            measure_end_to_end(&route.input.id, &route.listen_id, &controls, true)?
        };
        let left = Duration::from_secs(seconds).saturating_sub(began.elapsed());
        std::thread::sleep(left);
        let (s, l) = (engine.stats(), engine.stats().latency());
        let Status::Running { output, .. } = engine.status() else {
            return Err(format!("{:?}", engine.status()));
        };
        println!(
            "| {label} | {:.2} ms{} | {} | {:.1} ms | {:.1} | {:.1} | {:.1} | **{:.1}** | {} | {}/{}/{} | {}/{} | {} | {} | {cpu:.2}% |",
            output.period_ms,
            if output.path == StreamPath::LowLatency {
                " (AC3)"
            } else {
                ""
            },
            output.buffer_frames,
            s.target.load(Relaxed) as f32 / 48.0,
            l.capture_age,
            l.fill,
            l.render_queue,
            l.total(),
            measured.map_or("-".into(), |m| format!(
                "{:.1} ({:.2}), mất {}/{}",
                m.ms, m.correlation, m.dropouts, m.audible
            )),
            s.underruns.load(Relaxed),
            s.device_dry.load(Relaxed),
            s.overruns.load(Relaxed),
            s.dropped_samples.load(Relaxed),
            s.capture_glitches.load(Relaxed),
            s.min_headroom.get().unwrap_or_default(),
            s.partial_writes.load(Relaxed),
        );
    }
    Ok(())
}

fn print_measured(
    when: &str,
    route: &Route,
    controls: &Controls,
    o: &Options,
) -> Result<(), String> {
    let output = (!o.mute).then_some(("đầu ra", &route.listen_id));
    let ears = route.monitor_id.as_ref().map(|id| ("tai nghe", id));
    for (name, id) in output.into_iter().chain(ears) {
        // Phòng im thì micro xuất toàn số 0; chờ tới lúc có tiếng để so.
        let mut found = None;
        for _ in 0..4 {
            found = measure_end_to_end(&route.input.id, id, controls, !o.flat)?;
            if found.as_ref().is_some_and(|m| m.prominence >= SURE) {
                break;
            }
        }
        match found {
            Some(m) if m.prominence >= SURE => println!(
                "trễ đo thật tới {name} ({when}): {:.1} ms (tương quan pha {:.3}, đỉnh nổi {:.1} lần), mất tiếng {}/{} ms có tiếng",
                m.ms, m.correlation, m.prominence, m.dropouts, m.audible
            ),
            Some(m) => println!(
                "trễ đo thật tới {name} ({when}): KHÔNG ĐỦ TIN (đỉnh nổi {:.1} lần, {} ms có tiếng)",
                m.prominence, m.audible
            ),
            None => println!("trễ đo thật tới {name} ({when}): không đủ mẫu"),
        }
    }
    Ok(())
}

fn run_single(route: &Route, seconds: u64, o: &Options) -> Result<(), String> {
    let (engine, controls) = start(route, o)?;
    if let Status::Running { input, output, .. } = engine.status() {
        println!(
            "vào: {}\n     {}",
            input.describe(),
            input.describe_timing()
        );
        println!(
            "ra:  {}\n     {}",
            output.describe(),
            output.describe_timing()
        );
    }
    if let Some(id) = &route.monitor_id {
        controls.set_monitor_db(o.monitor_db);
        engine.set_monitor(Some(id.clone()));
    }
    // Cho buffer nạp đầy và ổn định trước khi bắt đầu đếm khoảng lặng.
    std::thread::sleep(Duration::from_secs(1));
    let done = Arc::new(AtomicBool::new(false));
    let mut targets = vec![("loopback đầu ra", route.output.id.clone())];
    if route.listen_id != route.output.id {
        targets.push(("đầu thu e2e", route.listen_id.clone()));
    }
    let listening = Instant::now();
    let listeners: Vec<_> = targets
        .into_iter()
        .map(|(name, id)| {
            let flag = done.clone();
            (
                name,
                std::thread::spawn(move || listen(&id, &flag, 0, Open::Polling)),
            )
        })
        .collect();
    if o.record {
        engine.record(config::recordings_dir(), RecordKind::Compare);
    }
    let ai = o.ai.as_ref().map(|setup| {
        let host = AiHost::start_with(controls.clone(), sidecar_path(), o.ai_test);
        host.set(setup, &o.dsp(true).voice.ai, true);
        host
    });
    if let Some(host) = &ai {
        controls.params.store(&o.dsp(true));
        wait_for_ai(host, &controls)?;
        let info = host.view().info.ok_or("không có thông tin engine")?;
        println!(
            "engine AI: {}, trễ riêng {:.1} ms ({})",
            label(&info),
            info.latency as f32 / 48.0,
            if info.latency_reported {
                "engine tự báo"
            } else {
                "theo tài liệu"
            }
        );
    }
    if let Some(host) = ai.as_ref().filter(|_| o.ai_compare) {
        for on in [false, true, false, true] {
            controls.params.store(&o.dsp(on));
            // Sidecar giữ nguyên trong lúc tắt, nên chỉ đo phần trượt độ trễ chứ không đo lúc nạp.
            std::thread::sleep(Duration::from_secs(1));
            if on {
                wait_for_ai(host, &controls)?;
            }
            let l = engine.stats().latency();
            println!(
                "ước tính: tổng {:.1} ms, trong đó giọng AI {:.1} ms",
                l.total(),
                l.ai
            );
            print_measured(if on { "AI bật" } else { "AI tắt" }, route, &controls, o)?;
        }
    } else if o.voice == Voice::Compare {
        for step in [6, 0, 6, 3, 6] {
            let dsp = voice_step(step);
            controls.params.store(&dsp);
            std::thread::sleep(Duration::from_secs(1));
            let on = if dsp.voice.enabled {
                dsp.voice.mode.label()
            } else {
                "tắt đổi giọng"
            };
            print_measured(on, route, &controls, o)?;
        }
    } else {
        print_measured("đầu phiên", route, &controls, o)?;
    }

    let (start, cpu) = (Instant::now(), cpu_mark());
    let step = (seconds / 12).clamp(1, 60);
    // `voice=cycle`: luồng riêng đổi giọng, để nhịp đổi không theo nhịp in.
    let cycling = (o.voice == Voice::Cycle).then(|| {
        let (controls, done) = (controls.clone(), done.clone());
        std::thread::spawn(move || {
            let mut i = 0;
            while !done.load(Relaxed) && start.elapsed().as_secs() < seconds {
                controls.params.store(&voice_step(i / 200));
                std::thread::sleep(Duration::from_millis(100));
                i += 1;
            }
            controls.params.store(&DspSettings::default());
            i / 200
        })
    });
    // `kill=<giây>`: kết thúc đúng tiến trình sidecar mà `AiHost` ở trên đã mở.
    if let Some((host, every)) = ai.as_ref().zip(o.kill) {
        kill_repeatedly(host, &controls, every, seconds)?;
    }
    println!(
        "  giây  tổng = micro +  fill + h.đợi +  DSP |  drift  under  cạn  over   bỏ  glitch  biên  1 phần  gói max   vào dB"
    );
    engine.stats().output_peak.take();
    let mut sent = 0.0f32;
    while start.elapsed().as_secs() < seconds {
        std::thread::sleep(Duration::from_secs(step));
        sent = sent.max(engine.stats().output_peak.take());
        if let Status::Error(e) = engine.status() {
            return Err(e.into());
        }
        print_line(start.elapsed().as_secs(), engine.stats());
        if route.monitor_id.is_some() {
            print_monitor(&engine);
        }
    }
    let cpu = cpu_percent(cpu);
    println!("CPU {cpu:.2}% của một nhân (gồm cả luồng loopback của công cụ đo)");
    let t = engine.stats().dsp_time.get();
    println!(
        "DSP mỗi khung 10 ms: trung bình {:.0} µs, p50 {:.0}, p95 {:.0}, p99 {:.0}, lớn nhất {:.0} µs; chặn cứng {} mẫu",
        t.mean,
        t.p50,
        t.p95,
        t.p99,
        t.max,
        engine.stats().clipped_samples.load(Relaxed)
    );
    println!("đỉnh do chính NineVox gửi tới đầu ra: {sent:e}");
    let v = engine.stats().voice_time.get();
    println!(
        "riêng đổi giọng: trung bình {:.0} µs, p99 {:.0} µs, lớn nhất {:.0} µs",
        v.mean, v.p99, v.max
    );
    if let Some(host) = &ai {
        print_ai(host, &controls, engine.stats());
    }
    if let Some(cycling) = cycling {
        println!(
            "đã đổi giọng {} lần",
            cycling.join().expect("luồng đổi giọng")
        );
        // Chờ khâu đổi giọng tắt hẳn rồi mới đo trễ.
        std::thread::sleep(Duration::from_secs(2));
    }
    print_measured("cuối phiên", route, &controls, o)?;
    if o.record {
        while matches!(engine.record_status(), RecordStatus::Recording { .. }) {
            std::thread::sleep(Duration::from_millis(100));
        }
        println!("ghi thử: {:?}", engine.record_status());
    }
    done.store(true, Relaxed);
    let expected = listening.elapsed().as_secs_f64() * 48_000.0;
    for (name, thread) in listeners {
        let heard = thread
            .join()
            .expect("luồng nghe")
            .map_err(|e| format!("{name} không đọc được: {e}"))?;
        println!(
            "{name}: {} frame ({:.3} lần thời gian thật), đỉnh {:.1} dB, tiếng khác 0: {}, {} đoạn im lặng tuyệt đối >= 1 ms, {} lần Windows báo ngắt",
            heard.frames,
            heard.frames as f64 / expected,
            linear_to_db(heard.peak),
            heard.sound.map_or("không có".to_owned(), |(a, b)| format!(
                "giây {:.2} tới {:.2}",
                a as f64 / 48_000.0,
                b as f64 / 48_000.0
            )),
            heard.gaps,
            heard.glitches
        );
    }
    Ok(())
}

/// Chờ tới khi người nghe ở B nhận giọng AI.
fn wait_for_ai(host: &AiHost, controls: &Controls) -> Result<Duration, String> {
    let started = Instant::now();
    while !controls.ai.heard.load(Relaxed) {
        let state = host.view().state;
        if matches!(state, AiState::NotConfigured(_) | AiState::Failed(_)) {
            return Err(format!("giọng AI không chạy: {state:?}"));
        }
        if started.elapsed() > Duration::from_secs(30) {
            return Err(format!("chờ giọng AI quá lâu: {state:?}"));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(started.elapsed())
}

/// Kết thúc sidecar mỗi `every` giây. Quá ba lần trong một phút là `AiHost` thôi thử, nên `every` cần trên 20.
fn kill_repeatedly(
    host: &AiHost,
    controls: &Controls,
    every: u64,
    seconds: u64,
) -> Result<(), String> {
    for i in 1..=seconds / every {
        std::thread::sleep(Duration::from_secs(every));
        let pid = host.view().pid.ok_or("không có sidecar")?;
        let gaps = controls.ai.counters()[2];
        let killed = Instant::now();
        let status = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .status();
        if !status.is_ok_and(|s| s.success()) {
            return Err("không kết thúc được sidecar".into());
        }
        while controls.ai.heard.load(Relaxed) {
            if killed.elapsed() > Duration::from_secs(5) {
                return Err("sidecar chết mà vẫn báo có tiếng AI".into());
            }
            std::thread::sleep(Duration::from_micros(200));
        }
        let fallback = killed.elapsed();
        wait_for_ai(host, controls)?;
        println!(
            "kill lần {i}: về tiếng dự phòng sau tối đa {:.0} ms (gồm cả thời gian chạy lệnh kill), hụt {} khung; có lại AI sau {:.1} giây",
            fallback.as_secs_f32() * 1000.0,
            controls.ai.counters()[2] - gaps,
            killed.elapsed().as_secs_f32()
        );
    }
    Ok(())
}

fn print_ai(host: &AiHost, controls: &Controls, stats: &Stats) {
    let view = host.view();
    let spread = |t: FrameTime| {
        let [a, b, c, d] = [t.p50, t.p95, t.p99, t.max].map(|us| us / 1000.0);
        format!("p50 {a:.2}, p95 {b:.2}, p99 {c:.2}, lớn nhất {d:.2} ms")
    };
    if let Some(timing) = controls.ai.channel().map(|c| c.timing()) {
        println!("AI, đánh thức sidecar: {}", spread(timing.wake.get()));
        println!("AI, engine mỗi khung: {}", spread(timing.work.get()));
        println!("AI, cả vòng đi về:    {}", spread(timing.round_trip.get()));
        println!(
            "AI, khung sidecar bỏ vì tới muộn: {}",
            timing.skipped.load(Relaxed)
        );
    }
    let [sent, late, gaps, fallbacks] = controls.ai.counters();
    let a = stats.ai_time.get();
    println!(
        "AI: {:?}, gửi {sent} khung, trễ hẹn {late}, hụt tiếng {gaps}, chuyển dự phòng {fallbacks}, sidecar hỏng {} lần\n\
         AI, phần trong luồng tiếng của NineVox: p50 {:.0}, p95 {:.0}, p99 {:.0}, lớn nhất {:.0} µs\n\
         AI, sidecar: CPU {:.1} % một nhân, RAM riêng {:.1} MB, đang dùng {:.1} MB",
        view.state,
        view.failures,
        a.p50,
        a.p95,
        a.p99,
        a.max,
        view.usage.cpu_percent,
        view.usage.private_mb,
        view.usage.working_set_mb
    );
}

fn print_monitor(engine: &Engine) {
    let (main, s) = (engine.stats(), engine.monitor_stats());
    let state = match engine.monitor_status() {
        MonitorStatus::Listening(_) => "đang nghe".to_owned(),
        other => format!("{other:?}"),
    };
    println!(
        "       nghe thử ({state}): tới tai nghe {:.1} ms, riêng nhánh {:.1} (buffer {:.1} + hàng đợi {:.1}, còn {:.0} mẫu khi thức dậy); drift {:+.0} ppm, underrun {}, cạn {}, overrun {}, bỏ {}, biên {}",
        main.monitor_latency(s).total(),
        s.monitor_branch_ms(),
        s.latency().fill,
        s.latency().render_queue,
        s.render_padding.load(),
        s.drift_ppm.load(),
        s.underruns.load(Relaxed),
        s.device_dry.load(Relaxed),
        s.overruns.load(Relaxed),
        s.dropped_samples.load(Relaxed),
        s.min_headroom.get().unwrap_or_default(),
    );
}

fn print_line(seconds: u64, s: &Stats) {
    let l = s.latency();
    println!(
        "{seconds:6} {:5.1} = {:5.1} + {:5.1} + {:5.1} + {:4.1} | {:+6.0} {:6} {:4} {:5} {:4} {:7} {:5} {:7} {:8.1} {:8.1} {:4.2} {:5.1} {:5.1}",
        l.total(),
        l.capture_age,
        l.fill,
        l.render_queue,
        l.dsp(),
        s.drift_ppm.load(),
        s.underruns.load(Relaxed),
        s.device_dry.load(Relaxed),
        s.overruns.load(Relaxed),
        s.dropped_samples.load(Relaxed),
        s.capture_glitches.load(Relaxed),
        s.min_headroom.get().unwrap_or_default(),
        s.partial_writes.load(Relaxed),
        s.max_packet_gap_ms.load(),
        linear_to_db(s.input_peak.take()),
        s.vad.load(),
        s.gate_reduction.take(),
        s.compressor_reduction.take(),
    );
}

/// Nghe micro và đầu ra cùng lúc khoảng 8 giây rồi tính trễ.
fn measure_end_to_end(
    mic: &str,
    ear: &str,
    controls: &Controls,
    original: bool,
) -> Result<Option<Measured>, String> {
    let bypass = controls.bypass.swap(original, Relaxed);
    let done = Arc::new(AtomicBool::new(false));
    let threads = [mic, ear].map(|id| {
        let (id, done) = (id.to_owned(), done.clone());
        std::thread::spawn(move || listen(&id, &done, KEEP, Open::Polling))
    });
    std::thread::sleep(Duration::from_millis(8200));
    done.store(true, Relaxed);
    controls.bypass.store(bypass, Relaxed);
    let [mic, out] = threads.map(|t| t.join().expect("luồng nghe").map_err(|e| e.to_string()));
    Ok(measure_latency(&mic?, &out?))
}

const KEEP: usize = 48_000 * 8;
/// -80 dBFS.
const AUDIBLE: f32 = 1e-4;
const MAX_LAG: usize = 48_000 / 5;
/// Đỉnh tương quan phải cao hơn mọi chỗ khác bấy nhiêu lần mới được tính là một phép đo.
const SURE: f64 = 2.0;

/// Sai phân bậc hai: làm trắng phổ, để đỉnh tương quan nhọn và tiếng của ứng dụng khác đang phát trên cùng
/// thiết bị (chủ yếu tần số thấp) không che mất tín hiệu cần tìm.
fn whiten(s: &[f32]) -> Vec<f32> {
    s.windows(3).map(|w| w[2] - 2.0 * w[1] + w[0]).collect()
}

const FFT: usize = 32_768;

/// FFT cơ số 2 tại chỗ của các cặp (thực, ảo).
fn fft(x: &mut [(f64, f64)]) {
    let n = x.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            x.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let half = size / 2;
        for k in 0..half {
            let angle = -std::f64::consts::TAU * k as f64 / size as f64;
            let (sin, cos) = angle.sin_cos();
            for start in (0..n).step_by(size) {
                let (a, b) = (x[start + k], x[start + k + half]);
                let b = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
                x[start + k] = (a.0 + b.0, a.1 + b.1);
                x[start + k + half] = (a.0 - b.0, a.1 - b.1);
            }
        }
        size *= 2;
    }
}

/// Tương quan chỉ theo pha: mọi tần số nặng như nhau, nên tiếng của ứng dụng khác trên cùng thiết bị, dù to hơn
/// nhiều, chỉ che được phần phổ nó chiếm. Chỉ số là số mẫu `y` trễ hơn `x`, quay vòng; 1.0 là trễ thuần túy.
fn phase_correlation(x: &[f32], y: &[f32]) -> Vec<f64> {
    let n = x.len();
    let spectrum = |s: &[f32]| {
        let mut out: Vec<(f64, f64)> = s
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let window = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos();
                (f64::from(*v) * window, 0.0)
            })
            .collect();
        fft(&mut out);
        out
    };
    let mut cross: Vec<(f64, f64)> = spectrum(x)
        .into_iter()
        .zip(spectrum(y))
        .map(|((a, b), (c, d))| {
            let (re, im) = (c * a + d * b, d * a - c * b);
            let size = re.hypot(im).max(1e-30);
            // Liên hợp để FFT thuận bên dưới thành FFT ngược.
            (re / size, -im / size)
        })
        .collect();
    fft(&mut cross);
    cross.into_iter().map(|(re, _)| re / n as f64).collect()
}

/// Dò độ trễ 0..200 ms cho tương quan pha lớn nhất.
fn measure_latency(mic: &Heard, out: &Heard) -> Option<Measured> {
    // Lệch mốc bắt đầu giữa hai lần thu, tính bằng mẫu.
    if mic.marks.is_empty() || out.marks.is_empty() {
        return None;
    }
    let middle = 48_000 * 2;
    let offset = (out.time_of(middle) - mic.time_of(middle)) * 48_000.0 / 1e7;
    let shift = offset.round() as i64;
    let n = 48_000 * 7;
    // out[i + base] đứng cùng thời điểm với mic[i + base + shift]; tìm lag sao cho
    // out[i + base] giống mic[i + base + shift - lag].
    let base = MAX_LAG as i64 + (-shift).max(0);
    let end = base + n as i64;
    if end + 2 >= out.samples.len() as i64 || end + shift + 2 >= mic.samples.len() as i64 {
        return None;
    }
    // Cộng tương quan của từng đoạn 0,7 giây. Hai thiết bị lệch clock nên đỉnh trôi dần: thử nhiều mức lệch và
    // lấy mức làm các đoạn khớp nhau nhất.
    let (hop, center) = (FFT / 2, 4_000);
    let mut parts = Vec::new();
    for at in (base..=end - FFT as i64).step_by(hop) {
        let from = (at + shift) as usize - center;
        let (x, y) = (&mic.samples[from..from + FFT], &out.samples[at as usize..]);
        if x.iter().filter(|v| **v != 0.0).count() > FFT / 2 {
            let phase = phase_correlation(x, &y[..FFT]);
            let lags = (0..MAX_LAG).map(|lag| phase[(lag + FFT - center) % FFT]);
            parts.push(((at - base) as f64, lags.collect::<Vec<f64>>()));
        }
    }
    let mut best: (usize, f64, Vec<f64>) = (0, f64::MIN, Vec::new());
    for ppm in (-100..=100).step_by(10) {
        let mut sum = vec![0.0; MAX_LAG];
        for (at, part) in &parts {
            let moved = (at * f64::from(ppm) * 1e-6).round() as i64;
            for (lag, s) in sum.iter_mut().enumerate() {
                let lag = usize::try_from(lag as i64 + moved).unwrap_or(0);
                *s += part.get(lag).copied().unwrap_or(0.0) / parts.len() as f64;
            }
        }
        for lag in 0..MAX_LAG {
            if sum[lag] > best.1 {
                best = (lag, sum[lag], sum.clone());
            }
        }
    }
    let (peak, correlation, all) = best;
    if parts.is_empty() {
        return None;
    }
    let ms = peak as f64 / 48.0;
    let elsewhere = all
        .iter()
        .enumerate()
        .filter(|(lag, _)| lag.abs_diff(peak) > 24)
        .fold(1e-30f64, |m, (_, r)| m.max(r.abs()));
    let from = (base + shift) as usize - (ms * 48.0).round() as usize;
    let blocks = mic.samples[from..from + n]
        .as_chunks::<48>()
        .0
        .iter()
        .zip(out.samples[base as usize..end as usize].as_chunks::<48>().0);
    // VB-CABLE làm tròn mọi thứ dưới khoảng -108 dB về 0, nên chỉ xét khối micro có tiếng rõ.
    let (mut audible, mut dropouts) = (0, 0);
    for (_, out) in blocks.filter(|(mic, _)| mic.iter().any(|v| v.abs() > AUDIBLE)) {
        audible += 1;
        dropouts += usize::from(out.iter().all(|v| *v == 0.0));
    }
    Some(Measured {
        ms,
        correlation,
        prominence: correlation / elsewhere,
        audible,
        dropouts,
    })
}

struct Measured {
    ms: f64,
    correlation: f64,
    /// Đỉnh cao gấp mấy lần chỗ cao thứ hai, cách đỉnh hơn 0,5 ms.
    prominence: f64,
    /// Số khối 1 ms micro có tiếng rõ, và số khối trong đó đầu thu lại im lặng tuyệt đối.
    /// Micro tự xuất số 0 khi phòng yên, nên không thể chỉ đếm khoảng lặng ở đầu thu.
    audible: usize,
    dropouts: usize,
}

fn find<'a>(devices: &'a [DeviceInfo], text: &str) -> Result<&'a DeviceInfo, String> {
    devices
        .iter()
        .find(|d| d.name.to_lowercase().contains(&text.to_lowercase()))
        .ok_or_else(|| format!("không có thiết bị nào chứa \"{text}\""))
}

#[derive(Default)]
struct Heard {
    /// Khung đầu và khung cuối có mẫu khác 0.
    sound: Option<(u64, u64)>,
    frames: u64,
    peak: f32,
    gaps: u64,
    glitches: u64,
    /// (số mẫu đã giữ, mốc QPC 100 ns) của từng gói. Loopback không gửi gì khi thiết bị im, nên không được
    /// suy thời gian bằng cách đếm mẫu từ gói đầu tiên.
    marks: Vec<(usize, u64)>,
    /// (tuổi của mẫu cuối gói lúc nhận, ms; số mẫu của gói).
    ages: Vec<(f64, u32)>,
    samples: Vec<f32>,
}

impl Heard {
    /// Mốc 100 ns của mẫu thứ `i`.
    fn time_of(&self, i: usize) -> f64 {
        let at = self.marks.partition_point(|(from, _)| *from <= i);
        let (from, time) = self.marks[at.saturating_sub(1)];
        time as f64 + (i as f64 - from as f64) * 1e7 / 48_000.0
    }
}

#[derive(Clone, Copy)]
enum Open {
    /// Đọc theo nhịp riêng với buffer lớn: không bao giờ mất mẫu.
    Polling,
    /// Đúng cách NineVox mở micro.
    LikeEngine,
}

/// Nghe một endpoint cho tới khi `done`. Endpoint phát được đọc bằng loopback.
fn listen(id: &str, done: &AtomicBool, keep: usize, how: Open) -> Result<Heard, WasapiError> {
    let _com = ComGuard::new().expect("COM");
    let mut client = DeviceEnumerator::new()?
        .get_device(id)?
        .get_iaudioclient()?;
    let format = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None);
    let event = match how {
        Open::Polling => {
            let mode = StreamMode::PollingShared {
                autoconvert: true,
                buffer_duration_hns: 2_000_000,
            };
            client.initialize_client(&format, Direction::Capture, mode, None)?;
            None
        }
        Open::LikeEngine => {
            let mode = StreamMode::EventsShared {
                autoconvert: false,
                buffer_duration_hns: client.get_device_period()?.0,
            };
            client.initialize_client(&format, Direction::Capture, mode, None)?;
            Some(client.set_get_eventhandle()?)
        }
    };
    let capture = client.get_audiocaptureclient()?;
    let mut bytes = vec![0u8; client.get_buffer_size()? as usize * 8];
    client.start_stream()?;
    let (mut heard, mut zeros, mut first) = (Heard::default(), 0u32, true);
    while !done.load(Relaxed) {
        match &event {
            Some(event) => _ = event.wait_for_event(100),
            None => std::thread::sleep(Duration::from_millis(10)),
        }
        while capture.get_next_packet_size()?.unwrap_or(0) > 0 {
            let (n, info) = capture.read_from_device(&mut bytes)?;
            let age = (qpc_100ns() - info.timestamp as f64) / 1e4 - f64::from(n) / 48.0;
            heard.ages.push((age, n));
            heard.glitches += u64::from(info.flags.data_discontinuity && !first);
            first = false;
            if heard.samples.len() < keep {
                heard.marks.push((heard.samples.len(), info.timestamp));
            }
            for (i, frame) in bytes[..n as usize * 8]
                .as_chunks::<8>()
                .0
                .iter()
                .enumerate()
            {
                let v = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
                if v != 0.0 {
                    let at = heard.frames + i as u64;
                    heard.sound.get_or_insert((at, at)).1 = at;
                }
                if heard.samples.len() < keep {
                    heard.samples.push(v);
                }
                heard.peak = heard.peak.max(v.abs());
                zeros = if v == 0.0 { zeros + 1 } else { 0 };
                heard.gaps += u64::from(zeros == 48);
            }
            heard.frames += u64::from(n);
        }
    }
    Ok(heard)
}

/// Mốc 100 ns của QPC lúc này.
fn qpc_100ns() -> f64 {
    let (mut now, mut frequency) = (0i64, 0i64);
    // SAFETY: con trỏ tới biến cục bộ hợp lệ.
    unsafe {
        let _ = QueryPerformanceCounter(&raw mut now);
        let _ = QueryPerformanceFrequency(&raw mut frequency);
    }
    now as f64 * 1e7 / frequency as f64
}

/// So `IAudioClock` với loopback trên cùng một thiết bị phát.
fn clock_check(device: &DeviceInfo, period: Option<u32>) -> Result<(), WasapiError> {
    const SECONDS: usize = 6;
    let done = Arc::new(AtomicBool::new(false));
    let (id, flag) = (device.id.clone(), done.clone());
    let listener =
        std::thread::spawn(move || listen(&id, &flag, 48_000 * (SECONDS + 2), Open::Polling));
    std::thread::sleep(Duration::from_millis(500));

    let mut client = DeviceEnumerator::new()?
        .get_device(&device.id)?
        .get_iaudioclient()?;
    let format = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None);
    match period {
        Some(p) => client.initialize_shared_audio_stream(&format, TimingMode::Events, p)?,
        None => {
            let (default, _) = client.get_device_period()?;
            let mode = StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: default,
            };
            client.initialize_client(&format, Direction::Render, mode, None)?;
        }
    }
    let event = client.set_get_eventhandle()?;
    let size = client.get_buffer_size()?;
    let render = client.get_audiorenderclient()?;
    let mut noise = Noise::new(0.0025);
    let mut sent: Vec<f32> = Vec::with_capacity(48_000 * (SECONDS + 1));
    render.write_to_device(&noise.stereo(size as usize, |v| sent.push(v)), None)?;
    client.start_stream()?;
    let clock = client.get_audioclock()?;
    let ticks = clock.get_frequency()?.max(1) as f64;
    // Mốc phát (100 ns) của mẫu số 0 theo từng lần đọc đồng hồ, và số mẫu thiết bị lấy mỗi lần thức dậy.
    let (mut zero, mut pulls, mut gaps) = (Vec::new(), Vec::new(), Vec::new());
    let (mut before, mut last) = (size, qpc_100ns());
    let (mut queue, mut stale) = (Vec::new(), Vec::new());
    while sent.len() < 48_000 * SECONDS {
        let _ = event.wait_for_event(100);
        let now = qpc_100ns();
        let padding = client.get_current_padding()?;
        let settled = sent.len() > 48_000;
        if let Ok((position, at)) = clock.get_position()
            && settled
        {
            let played = position as f64 / ticks * 48_000.0;
            zero.push(at as f64 - played * 1e7 / 48_000.0);
            stale.push((now - at as f64) / 1e4);
            queue.push((sent.len() as f64 - played) / 48.0 - (now - at as f64) / 1e4);
        }
        if settled {
            pulls.push(before.saturating_sub(padding));
            gaps.push((now - last) / 1e4);
        }
        last = now;
        let free = (size - padding) as usize;
        if free > 0 {
            render.write_to_device(&noise.stereo(free, |v| sent.push(v)), None)?;
        }
        before = size;
    }
    done.store(true, Relaxed);
    let heard = listener.join().expect("luồng nghe")?;
    client.stop_stream()?;

    zero.sort_by(f64::total_cmp);
    let zero = zero[zero.len() / 2];
    // Tìm một đoạn 1 giây ở giữa phiên, quanh lúc nó phải xuất hiện.
    let (from, n) = (48_000 * 3, 48_000);
    let clock_time = zero + from as f64 * 1e7 / 48_000.0;
    let x = whiten(&sent[from..from + n]);
    let y = whiten(&heard.samples);
    let energy = |s: &[f32]| s.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
    let ex = energy(&x);
    let (mut at, mut r) = (0, f64::MIN);
    for i in 0..y.len().saturating_sub(x.len()) {
        if (heard.time_of(i) - clock_time).abs() > 2e6 {
            continue;
        }
        let part = &y[i..i + x.len()];
        let dot: f64 = x
            .chunks(256)
            .zip(part.chunks(256))
            .map(|(a, b)| f64::from(a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>()))
            .sum();
        if dot > r {
            (at, r) = (i, dot);
        }
    }
    r /= (ex * energy(&y[at..at + x.len()])).sqrt();
    let loopback_time = heard.time_of(at);
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let range = |v: &[f64]| {
        let (min, max) = v
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        format!("{min:.1}..{max:.1}")
    };
    pulls.sort_unstable();
    println!("{}: buffer {size} mẫu", device.name);
    println!(
        "  mỗi lần thức dậy thiết bị đã lấy {}..{} mẫu, cách nhau {} ms",
        pulls[0],
        pulls[pulls.len() - 1],
        range(&gaps)
    );
    println!(
        "  hàng đợi theo IAudioClock: {:.1} ms ({}), mốc đồng hồ cũ {} ms",
        mean(&queue),
        range(&queue),
        range(&stale)
    );
    println!(
        "  loopback nghe thấy mẫu đó {:+.1} ms so với IAudioClock (tương quan {r:.3})",
        (loopback_time - clock_time) / 1e4
    );
    Ok(())
}

fn clock_in_check(mic: &DeviceInfo, noise: Option<&DeviceInfo>) -> Result<(), String> {
    let done = Arc::new(AtomicBool::new(false));
    let player = noise.map(|d| {
        let (id, flag) = (d.id.clone(), done.clone());
        std::thread::spawn(move || play_noise(&id, &flag))
    });
    std::thread::sleep(Duration::from_millis(500));
    let threads = [Open::LikeEngine, Open::Polling].map(|how| {
        let (id, flag) = (mic.id.clone(), done.clone());
        std::thread::spawn(move || listen(&id, &flag, KEEP, how))
    });
    std::thread::sleep(Duration::from_millis(8200));
    done.store(true, Relaxed);
    let [engine, tool] = threads.map(|t| t.join().expect("luồng nghe").map_err(|e| e.to_string()));
    let (engine, tool) = (engine?, tool?);
    if let Some(player) = player {
        player
            .join()
            .expect("luồng phát nhiễu")
            .map_err(|e| e.to_string())?;
    }
    for (name, heard) in [("như NineVox", &engine), ("công cụ", &tool)] {
        let ages: Vec<f64> = heard.ages.iter().skip(20).map(|(a, _)| *a).collect();
        let sizes: Vec<u32> = heard.ages.iter().skip(20).map(|(_, n)| *n).collect();
        println!(
            "{name}: gói {:?}..{:?} mẫu, tuổi mẫu cuối trung bình {:.1} ms",
            sizes.iter().min(),
            sizes.iter().max(),
            ages.iter().sum::<f64>() / ages.len().max(1) as f64
        );
    }
    // Trễ đo được phải là 0 ở cả hai chiều nếu hai mốc nói cùng một thời điểm.
    for (name, a, b) in [
        ("công cụ sau NineVox", &engine, &tool),
        ("NineVox sau công cụ", &tool, &engine),
    ] {
        if let Some(m) = measure_latency(a, b) {
            println!(
                "{name}: {:.1} ms (tương quan {:.3}, đỉnh nổi {:.1} lần)",
                m.ms, m.correlation, m.prominence
            );
        }
    }
    Ok(())
}
