//! Chạy giao diện thật không cần cửa sổ: bố cục, giữ trạng thái và logic đóng/tray.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{Context, Event, Pos2, RawInput, Rect, Shape};

use super::*;
use crate::ai::library::Library;
use crate::ai::model::{ModelInfo, Voice, fixtures};
use crate::ai::scout::{self, Folder, Job, Places, Report};
use crate::ai::{EngineChoice, Problem};
use crate::audio::engine::{Status, StreamInfo, StreamPath};
use crate::audio::latency::LatencyMode;
use crate::audio::stats::Stats;
use crate::config::{AccentChoice, Config, DeviceRef, GlassChoice, LanguageChoice};
use crate::dsp::settings::{
    Band, BandKind, DeepVoice, DspSettings, EqPreset, FLAT_BANDS, FemaleVoice, Stage, VoiceKind,
    VoiceMode,
};
use crate::i18n::{Lang, looks_vietnamese};
use crate::platform::http::Failure;
use crate::session::{MonitorView, ProfileState};
use crate::soundtest::{Channels, Ending, Level, Status as SoundtestStatus, Take};
use crate::test_util::TempDir;
use crate::update::tests::{self as update_tests, Fake};

const NARROW: [f32; 2] = MIN_WINDOW_SIZE;
const LANGS: [Lang; 2] = [Lang::Vi, Lang::En];
/// Tên thiết bị dài, không dấu để không lẫn với câu tiếng Việt còn sót.
const LONG: &str =
    "CABLE Input 16 channels (VB-Audio Virtual Cable) on the rear USB port of this PC";

fn device(id: &str, name: &str) -> Option<DeviceRef> {
    Some(DeviceRef {
        id: id.into(),
        name: name.into(),
    })
}

fn app(ctx: &Context, lang: Lang) -> NineVoxApp {
    let mut config = Config::fresh_for(lang);
    config.app.language = match lang {
        Lang::Vi => LanguageChoice::Vietnamese,
        Lang::En => LanguageChoice::English,
    };
    config.input = device("mic", LONG);
    config.output = device("cable", LONG);
    NineVoxApp::with_session(ctx, Session::new(config, "khong-ton-tai.json".into()))
}

pub(crate) fn running(name: &str) -> (Status, Stats) {
    let stream = |path| {
        Box::new(StreamInfo {
            name: name.into(),
            device_rate: 44_100,
            channels: 2,
            period_ms: 10.0,
            buffer_frames: 1056,
            path,
            device_period_ms: (10.0, 3.0),
            engine_range: None,
            stream_latency_ms: 0.0,
        })
    };
    let reason = text!(
        "driver không nhận chu kỳ thấp nên phải dùng chu kỳ mặc định của Windows",
        "the driver does not accept a short period, so the Windows default is used"
    );
    let status = Status::Running {
        input: stream(StreamPath::LowLatency),
        output: stream(StreamPath::Default(Some(reason))),
        since: Instant::now(),
        mode: LatencyMode::Balanced,
        stepped_back: true,
    };
    let stats = Stats::default();
    stats.underruns.store(12_345, Relaxed);
    stats.device_dry.store(678, Relaxed);
    stats.overruns.store(9, Relaxed);
    (status, stats)
}

struct Frames {
    ctx: Context,
    time: f64,
    /// Khoảng cách giữa hai khung hình, giây.
    step: f64,
    focused: bool,
    modifiers: Modifiers,
    /// Chạy cả phần ghi nhận thay đổi của vòng lặp chính: hoàn tác và tự lưu.
    live: bool,
}

impl Frames {
    fn new() -> Self {
        Self {
            ctx: Context::default(),
            time: 0.0,
            step: 0.5,
            focused: true,
            modifiers: Modifiers::NONE,
            live: false,
        }
    }

    fn frame(
        &mut self,
        app: &mut NineVoxApp,
        size: [f32; 2],
        events: Vec<Event>,
    ) -> egui::FullOutput {
        self.time += self.step;
        let mut events = events;
        events.insert(0, Event::ModifiersChanged(self.modifiers));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size.into())),
            time: Some(self.time),
            events,
            focused: self.focused,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            let busy = app.is_busy(&ctx);
            app.handle_keys(&ctx);
            if self.live {
                app.session.poll(busy);
            }
            app.sync_look(&ctx);
            app.chrome(ui);
            app.show_dialog(&ctx);
            app.show_toast(&ctx);
        });
        output.textures_delta.clear();
        output
    }

    /// Vài khung hình để bố cục ổn định, rồi trả về khung cuối.
    fn settle(&mut self, app: &mut NineVoxApp, size: [f32; 2]) -> egui::FullOutput {
        for _ in 0..3 {
            self.frame(app, size, Vec::new());
        }
        self.frame(app, size, Vec::new())
    }
}

impl Frames {
    fn click(&mut self, app: &mut NineVoxApp, size: [f32; 2], pos: Pos2) {
        for pressed in [true, false] {
            let click = Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(app, size, vec![Event::PointerMoved(pos), click]);
        }
    }
}

struct Drawn {
    text: String,
    rect: Rect,
    /// Vùng được phép vẽ.
    clip: Rect,
    /// Đã bị rút gọn bằng dấu "…".
    elided: bool,
}

/// Mọi chữ trong khung hình, theo thứ tự vẽ.
fn texts(output: &egui::FullOutput) -> Vec<Drawn> {
    fn walk(shape: &Shape, clip: Rect, out: &mut Vec<Drawn>) {
        match shape {
            Shape::Vec(list) => list.iter().for_each(|s| walk(s, clip, out)),
            Shape::Text(t) if !t.galley.text().trim().is_empty() => out.push(Drawn {
                text: t.galley.text().into(),
                rect: t.visual_bounding_rect(),
                clip,
                elided: t.galley.elided,
            }),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for s in &output.shapes {
        walk(&s.shape, s.clip_rect, &mut out);
    }
    out
}

fn check_fit(output: &egui::FullOutput, size: [f32; 2], what: &str) {
    check_texts(&texts(output), size, what);
}

fn check_texts(texts: &[Drawn], size: [f32; 2], what: &str) {
    assert!(texts.len() > 10, "{what}: gần như trống");
    for Drawn {
        text,
        rect,
        clip,
        elided,
    } in texts
    {
        let (left, right) = (clip.left().max(0.0) - 1.0, clip.right().min(size[0]) + 1.0);
        assert!(
            rect.left() >= left && rect.right() <= right,
            "{what}: chữ {text:?} bị cắt ngang ({rect:?} ngoài {left}..{right})"
        );
        // Chỉ dữ liệu của người dùng, dòng tóm tắt profile và cảnh báo trên màn hình nhỏ của bàn được rút gọn; tất cả
        // có tooltip đủ chữ, và cảnh báo hiện trọn ở Tổng quan.
        // Ở cửa sổ hẹp, nút Profile ở góc cũng rút gọn tên dài, kể cả tên profile có sẵn này.
        let narrow_key = size[0] < 760.0
            && ["Soundtest bàn phím", "Keyboard Sound Test"].contains(&text.as_str());
        let may_shorten = narrow_key
            || text.contains(LONG)
            || text.contains(" · EQ ")
            || [
                "đã tự lùi về",
                "switched to",
                "Giọng nữ AI không chạy",
                "voice is not running",
            ]
            .iter()
            .any(|t| text.contains(t));
        assert!(!elided || may_shorten, "{what}: chữ {text:?} bị rút gọn");
        // Nút chọn ngôn ngữ luôn viết bằng chính ngôn ngữ đó.
        let leaked = i18n::lang() == Lang::En && looks_vietnamese(text) && text != "Tiếng Việt";
        assert!(!leaked, "{what}: còn tiếng Việt {text:?}");
    }
    // Hai đoạn chữ cùng vùng vẽ không được đè lên nhau.
    for (i, a) in texts.iter().enumerate() {
        for b in &texts[i + 1..] {
            let both = a.rect.intersect(b.rect);
            let overlap = a.clip == b.clip && both.width() > 3.0 && both.height() > 5.0;
            assert!(
                !overlap,
                "{what}: {:?} đè lên {:?} tại {both:?}",
                a.text, b.text
            );
        }
    }
}

/// Không control nào được đè lên control khác hay ra ngoài cửa sổ. Phần đã cuộn khuất dưới mép trang không tính.
fn check_controls(ctx: &Context, size: [f32; 2], what: &str) {
    let controls: Vec<(Rect, Rect)> = ctx.viewport(|v| {
        let widgets = &v.prev_pass.widgets;
        let background = widgets
            .layers()
            .filter(|(layer, _)| layer.order == egui::Order::Background);
        background
            .flat_map(|(_, list)| list)
            .filter(|w| w.sense.senses_click() && w.rect.is_positive())
            .map(|w| (w.rect, w.interact_rect))
            .collect()
    });
    assert!(
        controls.len() > 8,
        "{what}: chỉ có {} control",
        controls.len()
    );
    for (i, (whole, a)) in controls.iter().enumerate() {
        assert!(
            whole.left() >= -1.0 && whole.right() <= size[0] + 1.0,
            "{what}: control {whole:?} ra ngoài cửa sổ"
        );
        for (_, b) in &controls[i + 1..] {
            let both = a.intersect(*b);
            let nested = a.contains_rect(*b) || b.contains_rect(*a);
            let overlap = !nested && both.width() > 2.0 && both.height() > 2.0;
            assert!(!overlap, "{what}: control {a:?} đè lên {b:?}");
        }
    }
}

fn every_page_fits(lang: Lang, live: bool) {
    for size in [
        NARROW,
        [899.0, 700.0],
        [961.0, 700.0],
        WINDOW_SIZE,
        [1920.0, 1080.0],
    ] {
        let mut frames = Frames::new();
        let mut app = app(&frames.ctx, lang);
        if live {
            app.session.fake = Some(running(LONG));
            app.session.config.muted = true;
            app.session.config.app.status_sound = true;
            app.session.last_error = Some(text!(
                "Không mở được {LONG}: {LONG}",
                "Could not open {LONG}: {LONG}"
            ));
            app.session.notice = Some(text!("Thiết bị đã đổi", "The device changed"));
        }
        for advanced in [false, true] {
            app.session.config.advanced_eq = advanced;
            for page in Page::ALL {
                app.open_page(page);
                let output = frames.settle(&mut app, size);
                let what = format!("{lang:?} {page:?} {size:?} chạy={live} nâng cao={advanced}");
                check_fit(&output, size, &what);
                check_controls(&frames.ctx, size, &what);
            }
        }
    }
}

// Bốn test riêng để chạy song song.
#[test]
fn every_page_fits_in_vietnamese_when_stopped() {
    every_page_fits(Lang::Vi, false);
}

#[test]
fn every_page_fits_in_vietnamese_when_running() {
    every_page_fits(Lang::Vi, true);
}

#[test]
fn every_page_fits_in_english_when_stopped() {
    every_page_fits(Lang::En, false);
}

#[test]
fn every_page_fits_in_english_when_running() {
    every_page_fits(Lang::En, true);
}

/// Mọi trạng thái trên header, ở cả kiểu một hàng lẫn hai hàng.
#[test]
fn header_fits_every_state() {
    for lang in LANGS {
        for size in [NARROW, [899.0, 700.0], [961.0, 700.0], WINDOW_SIZE] {
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            let id = app.session.config.profiles[1].id;
            app.session.apply_profile(id).unwrap();
            app.session.config.dsp.input_gain_db = 3.0;
            for (status, muted, bypass) in [
                (Status::Stopped, false, false),
                (Status::Starting, false, false),
                (Status::Error(text!("hỏng", "broken")), false, false),
                (running("Mic").0, false, false),
                (running("Mic").0, true, false),
                (running("Mic").0, false, true),
            ] {
                let what = format!("{lang:?} {size:?} {status:?} {muted} {bypass}");
                app.session.fake = Some((status, Stats::default()));
                app.session.config.muted = muted;
                app.session.config.bypass = bypass;
                let output = frames.settle(&mut app, size);
                check_fit(&output, size, &what);
                check_controls(&frames.ctx, size, &what);
                // Ô trạng thái cạnh logo rộng 150 điểm; dài hơn là lấn sang ô bên phải.
                let status = &texts(&output)[1];
                assert!(
                    status.rect.right() <= 16.0 + 40.0 + 8.0 + 150.0,
                    "{what}: {}",
                    status.text
                );
            }
        }
    }
}

fn listening() -> (MonitorView, Stats) {
    let (status, stats) = running(LONG);
    let Status::Running { output, .. } = status else {
        unreachable!();
    };
    stats.fill.store(1_104.0);
    stats.render_queue.store(1_000.0);
    (MonitorView::Listening(output), stats)
}

/// Mọi trạng thái nghe thử ở mọi nơi có nó, kể cả câu lỗi dài và lúc đang Mute.
#[test]
fn monitor_fits_and_says_who_hears_what() {
    for lang in LANGS {
        for size in [NARROW, [961.0, 700.0], WINDOW_SIZE] {
            let size = [size[0], 1700.0];
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            app.session.config.monitor.device = device("tai-nghe", LONG);
            app.session.fake = Some(running(LONG));
            let error = text!("Tai nghe bị ngắt: {LONG}", "Interrupted: {LONG}");
            for view in [
                MonitorView::Off,
                MonitorView::Opening,
                listening().0,
                MonitorView::Failed(error),
            ] {
                app.session.fake_monitor = Some((view.clone(), listening().1));
                for (muted, bypass) in [(false, false), (true, false), (true, true)] {
                    app.session.config.muted = muted;
                    app.session.config.bypass = bypass;
                    for page in [
                        Page::Overview,
                        Page::Noise,
                        Page::Eq,
                        Page::Devices,
                        Page::Diagnostics,
                    ] {
                        app.open_page(page);
                        let output = frames.settle(&mut app, size);
                        let what = format!("{lang:?} {page:?} {size:?} {view:?} {muted} {bypass}");
                        check_fit(&output, size, &what);
                        check_controls(&frames.ctx, size, &what);
                        let all = texts(&output);
                        let shows = |vi: &str, en: &str| {
                            let text = if lang == Lang::Vi { vi } else { en };
                            all.iter().any(|t| t.text.contains(text))
                        };
                        if let MonitorView::Listening(_) = view {
                            let side = if bypass {
                                shows("Đang nghe A", "Hearing A")
                            } else {
                                shows("Đang nghe B", "Hearing B")
                            };
                            assert!(side, "{what}");
                        }
                        let adjusts = matches!(page, Page::Overview | Page::Noise | Page::Eq);
                        if adjusts {
                            let warned = shows("Discord đang Mute", "Discord is muted");
                            assert_eq!(warned, muted && view.is_on(), "{what}");
                        }
                    }
                }
            }
        }
    }
}

/// Thanh Âm lượng nghe ở Tổng quan và Thiết bị: cùng khoảng, có dấu cộng, vạch 0 dB đúng chỗ của núm, và cảnh báo
/// chỉ khi đang tăng thêm.
#[test]
fn listening_volume_shows_the_boost_and_where_it_starts() {
    /// Tâm của các núm trượt, và x của các vạch đứng ngắn.
    fn marks(output: &egui::FullOutput) -> (Vec<Pos2>, Vec<Pos2>) {
        fn walk(shape: &Shape, handles: &mut Vec<Pos2>, ticks: &mut Vec<Pos2>) {
            match shape {
                Shape::Vec(list) => list.iter().for_each(|s| walk(s, handles, ticks)),
                Shape::Rect(r)
                    if (15.0..20.0).contains(&r.rect.width())
                        && (20.0..26.0).contains(&r.rect.height()) =>
                {
                    handles.push(r.rect.center());
                }
                Shape::LineSegment { points: [a, b], .. }
                    if a.x == b.x && ((a.y - b.y).abs() - 4.0).abs() < 0.1 =>
                {
                    ticks.push(a.lerp(*b, 0.5));
                }
                _ => {}
            }
        }
        let (mut handles, mut ticks) = (Vec::new(), Vec::new());
        for s in &output.shapes {
            walk(&s.shape, &mut handles, &mut ticks);
        }
        (handles, ticks)
    }

    for lang in LANGS {
        for size in [NARROW, [899.0, 700.0], [961.0, 700.0], WINDOW_SIZE] {
            let size = [size[0], 1700.0];
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            app.session.config.monitor.device = device("tai-nghe", LONG);
            for page in [Page::Overview, Page::Devices] {
                app.open_page(page);
                let label = if lang == Lang::Vi {
                    "Âm lượng nghe"
                } else {
                    "Listening volume"
                };
                let mut row = None;
                for (volume, number) in [
                    (-40.0, "-40"),
                    (-12.0, "-12"),
                    (0.0, "0"),
                    (6.0, "+6"),
                    (12.0, "+12"),
                ] {
                    app.session.config.monitor.volume_db = volume;
                    let output = frames.settle(&mut app, size);
                    let what = format!("{lang:?} {page:?} {size:?} {volume} dB");
                    check_fit(&output, size, &what);
                    check_controls(&frames.ctx, size, &what);
                    let kept = app.session.config.monitor.volume_db;
                    assert_eq!(kept, volume, "{what}: vẽ thanh không được đổi giá trị");

                    let all = texts(&output);
                    let title = all.iter().find(|t| t.text == label).expect(label).rect;
                    let (handles, ticks) = marks(&output);
                    // Hàng hẹp thì nhãn nằm trên thanh.
                    let near = |p: &&Pos2| {
                        (-12.0..40.0).contains(&(p.y - title.center().y)) && p.x > title.left()
                    };
                    let handle = *handles.iter().find(near).expect("núm trượt");
                    let beside = |p: &&Pos2| (p.y - handle.y).abs() < 16.0;
                    let ticks: Vec<&Pos2> = ticks.iter().filter(beside).collect();
                    assert_eq!(ticks.len(), 2, "{what}: vạch trên và dưới");
                    if volume == 0.0 {
                        for tick in &ticks {
                            assert!((tick.x - handle.x).abs() < 0.6, "{what}: lệch vạch");
                        }
                    } else {
                        assert_eq!(handle.x > ticks[0].x, volume > 0.0, "{what}");
                    }
                    let shown = all.iter().any(|t| {
                        let text = t.text.trim_end_matches(" dB").trim();
                        text == number && (t.rect.center().y - handle.y).abs() < 6.0
                    });
                    assert!(shown, "{what}: phải hiện {number}");
                    let boost = number.trim_start_matches('+');
                    let warned = all.iter().any(|t| {
                        t.text.contains(&format!("tăng thêm {boost} dB"))
                            || t.text.contains(&format!("Boosted by {boost} dB"))
                    });
                    assert_eq!(warned, volume > 0.0, "{what}: cảnh báo");
                    row = Some(handle);
                }
                // Núm đang ở đầu +12 dB. Bấm vào đầu trái rồi trở lại đầu phải.
                let right = row.unwrap();
                let left = pos_left(&mut frames, &mut app, size, right);
                frames.click(&mut app, size, left);
                assert_eq!(app.session.config.monitor.volume_db, -40.0);
                frames.click(&mut app, size, right);
                assert_eq!(app.session.config.monitor.volume_db, 12.0);
            }
            assert!(!app.session.can_undo(), "không lẫn vào Hoàn tác");
        }
    }

    /// Chỗ của núm khi ở -40 dB, cùng hàng với `row`.
    fn pos_left(frames: &mut Frames, app: &mut NineVoxApp, size: [f32; 2], row: Pos2) -> Pos2 {
        app.session.config.monitor.volume_db = -40.0;
        let output = frames.settle(app, size);
        let found = marks(&output).0;
        let left = found
            .into_iter()
            .find(|p| (p.y - row.y).abs() < 2.0 && p.x < row.x);
        app.session.config.monitor.volume_db = 12.0;
        frames.settle(app, size);
        left.expect("núm ở đầu trái")
    }
}

fn take(ending: Ending) -> Take {
    Take {
        path: "recordings/ninevox-20261229-231500-keyboard-Q1-HMX-Violet.wav".into(),
        seconds: 12.5,
        channels: Channels::Duplicated,
        level: Some(Level {
            peak_db: -8.25,
            rms_db: -41.75,
        }),
        limited_db: 0.0,
        gaps: 0,
        bypasses_windows: true,
        stages: Vec::new(),
        ending,
    }
}

/// Mọi trạng thái của thẻ soundtest, ở hai ngôn ngữ và cỡ cửa sổ hẹp lẫn rộng.
#[test]
fn soundtest_fits_and_reports_the_truth() {
    let why = text!("đường tiếng đã dừng", "the audio stopped");
    let loud = Take {
        limited_db: 4.0,
        channels: Channels::Stereo,
        level: Some(Level {
            peak_db: -1.0,
            rms_db: -30.0,
        }),
        ..take(Ending::Stopped)
    };
    let processed = Take {
        channels: Channels::Processed,
        stages: vec![Stage::HighPass, Stage::Denoise, Stage::Gate, Stage::Eq],
        gaps: 3,
        level: Some(Level {
            peak_db: -25.0,
            rms_db: -60.0,
        }),
        ..take(Ending::Interrupted(why))
    };
    let silent = Take {
        level: None,
        channels: Channels::Mixed,
        bypasses_windows: false,
        ..take(Ending::Complete)
    };
    let quiet = Take {
        channels: Channels::Mono,
        level: Some(Level {
            peak_db: -60.0,
            rms_db: -65.0,
        }),
        ..take(Ending::Complete)
    };
    let recording = SoundtestStatus::Recording {
        seconds: 12.3,
        total: 60,
        peak_db: -9.5,
    };
    let done = |take: &Take| SoundtestStatus::Done(take.clone().into());
    let failed = SoundtestStatus::Failed(text!("Chưa ghi được gì", "Nothing was recorded"));
    // Trạng thái, và những câu phải thấy: tiếng Việt, tiếng Anh.
    let cases: [(SoundtestStatus, &[(&str, &str)]); 9] = [
        (
            done(&quiet),
            &[
                ("chỉ thu một kênh", "records one channel"),
                ("chỉ có tiếng nền", "only background noise"),
            ],
        ),
        (
            SoundtestStatus::Idle,
            &[("Ghi trung thực", "Unprocessed"), ("30 giây", "30 s")],
        ),
        (
            SoundtestStatus::Countdown { left: 2.4 },
            &[("Bắt đầu ghi sau 3…", "Recording in 3…"), ("Hủy", "Cancel")],
        ),
        (
            recording,
            &[
                ("12.3 / 60 giây · còn 48", "12.3 / 60 s · 48 left"),
                ("Dừng và lưu", "Stop and save"),
                ("-9.5 dBFS", "-9.5 dBFS"),
            ],
        ),
        (
            done(&take(Ending::Complete)),
            &[
                ("WAV 48 kHz · 24-bit · mono", "WAV 48 kHz · 24-bit · mono"),
                ("giống hệt nhau", "identical"),
                ("đỉnh -8.2 · RMS -41.8 dBFS", "peak -8.2 · RMS -41.8 dBFS"),
                ("Mức tốt", "Good level"),
            ],
        ),
        (
            done(&loud),
            &[
                ("· stereo", "· stereo"),
                ("Dừng sớm", "Stopped early"),
                ("Giảm Input gain khoảng 12 dB", "by about 12 dB"),
            ],
        ),
        (
            done(&processed),
            &[
                ("Bị ngắt giữa chừng", "Interrupted"),
                ("đường tiếng đã dừng", "the audio stopped"),
                ("Mất mẫu ở 3 chỗ", "lost in 3 places"),
                ("Không phải bản trung thực", "Not an unprocessed recording"),
                ("tăng Input gain khoảng 16 dB", "by about 16 dB"),
            ],
        ),
        (
            done(&silent),
            &[
                ("im lặng tuyệt đối", "completely silent"),
                ("Audio enhancements", "Audio enhancements"),
            ],
        ),
        (failed, &[("Chưa ghi được gì", "Nothing was recorded")]),
    ];
    for lang in LANGS {
        for size in [NARROW, [961.0, 700.0], WINDOW_SIZE] {
            let size = [size[0], 2400.0];
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            app.open_page(Page::Overview);
            let id = app.session.soundtest_profile().unwrap().id;
            app.session.apply_profile(id).unwrap();
            app.session.fake = Some(running(LONG));
            for (status, expected) in &cases {
                for muted in [false, true] {
                    app.session.config.muted = muted;
                    app.session.fake_soundtest = Some(status.clone());
                    let output = frames.settle(&mut app, size);
                    let what = format!("{lang:?} {size:?} {status:?} mute={muted}");
                    check_fit(&output, size, &what);
                    check_controls(&frames.ctx, size, &what);
                    let all = texts(&output);
                    for (vi, en) in *expected {
                        let text = if lang == Lang::Vi { vi } else { en };
                        let shown = all.iter().any(|t| t.text.contains(text));
                        assert!(shown, "{what}: thiếu {text:?}");
                    }
                }
            }
            // Người dùng tự bật lại vài khâu: phải nói rõ trước khi ghi.
            app.session.fake_soundtest = None;
            app.session.config.dsp.denoise.enabled = true;
            app.session.config.dsp.compressor.enabled = true;
            let output = frames.settle(&mut app, size);
            check_fit(&output, size, "bật lại khâu xử lý");
            check_controls(&frames.ctx, size, "bật lại khâu xử lý");
            let warning = [
                (Lang::Vi, "Đang bật Khử noise, Compressor"),
                (Lang::En, "Noise reduction, Compressor is on"),
            ];
            let warning = warning.iter().find(|(l, _)| *l == lang).unwrap().1;
            let all = texts(&output);
            assert!(all.iter().any(|t| t.text.contains(warning)), "{warning}");
        }
    }
}

/// Người chỉ dùng Discord không thấy thẻ này; mở và đóng bằng chuột được.
#[test]
fn soundtest_stays_out_of_the_way_until_asked() {
    let size = [WINDOW_SIZE[0], 1700.0];
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::En);
    app.open_page(Page::Overview);
    app.session.fake = Some(running("Mic"));
    let shown = |app: &mut NineVoxApp, frames: &mut Frames| {
        let output = frames.settle(app, size);
        let all = texts(&output);
        all.iter().any(|t| t.text == "Record sound test")
    };
    assert!(!shown(&mut app, &mut frames));
    let output = frames.settle(&mut app, size);
    let all = texts(&output);
    let open = all.iter().find(|t| t.text == "Keyboard sound test");
    frames.click(&mut app, size, open.unwrap().rect.center());
    assert!(shown(&mut app, &mut frames));
    // Tự mở ở profile khác thì có nút đưa về đúng profile.
    let all = texts(&frames.settle(&mut app, size));
    let apply = all.iter().find(|t| t.text == "Apply sound test profile");
    frames.click(&mut app, size, apply.unwrap().rect.center());
    assert!(app.session.uses_soundtest_profile());
    assert!(shown(&mut app, &mut frames));
    app.soundtest.open = false;
    app.session.apply_profile(1).unwrap();
    assert!(!shown(&mut app, &mut frames));
}

/// Phím gõ trong lúc ghi là âm thanh: không được lọt vào cửa sổ, kể cả khi tay còn gõ lúc vừa hết giờ.
#[test]
fn typing_while_recording_never_reaches_the_window() {
    let frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::Vi);
    let key = |pressed| Event::Key {
        key: Key::Space,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    let start = Instant::now();
    let kept = |app: &mut NineVoxApp, ms: u64| {
        let moved = Event::PointerMoved(Pos2::ZERO);
        let mut input = RawInput {
            events: vec![key(true), Event::Text(" ".into()), key(false), moved],
            ..Default::default()
        };
        app.ignore_typing_while_recording(&mut input, start + Duration::from_millis(ms));
        input.events.len()
    };
    assert_eq!(kept(&mut app, 0), 4, "bình thường thì không chặn gì");
    app.session.fake_soundtest = Some(SoundtestStatus::Countdown { left: 1.0 });
    assert_eq!(kept(&mut app, 100), 2, "còn phím nhả và chuột");
    app.session.fake_soundtest = Some(SoundtestStatus::Recording {
        seconds: 1.0,
        total: 10,
        peak_db: -9.0,
    });
    assert_eq!(kept(&mut app, 200), 2);
    app.session.fake_soundtest = Some(SoundtestStatus::Idle);
    assert_eq!(kept(&mut app, 900), 2, "vừa hết giờ, tay còn gõ");
    assert_eq!(kept(&mut app, 1800), 2, "gõ tiếp thì vẫn chờ");
    assert_eq!(kept(&mut app, 2900), 4, "ngừng gõ hơn một giây");
}

/// Bấm nút ở trang nào cũng là một công tắc: trang khác thấy ngay.
#[test]
fn every_page_shares_one_listen_switch() {
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::En);
    app.session.config.monitor.device = device("headphones", "Headphones");
    app.session.fake = Some(running("Mic"));
    let mut on = false;
    for page in [Page::Overview, Page::Eq, Page::Noise, Page::Overview] {
        app.open_page(page);
        let output = frames.settle(&mut app, WINDOW_SIZE);
        let label = if on { "Stop listening" } else { "Listen" };
        let all = texts(&output);
        let at = all.iter().find(|t| t.text == label).expect(label);
        frames.click(&mut app, WINDOW_SIZE, at.rect.center());
        on = !on;
        assert_eq!(app.session.monitor().is_on(), on, "{page:?}");
    }
    assert!(app.session.is_active());
}

#[test]
fn drawing_pages_does_not_change_settings() {
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::Vi);
    let before = app.session.config.clone();
    for page in Page::ALL {
        app.open_page(page);
        frames.settle(&mut app, WINDOW_SIZE);
        assert!(app.session.config == before, "{page:?} tự đổi cấu hình");
    }
    assert!(!app.session.can_undo());
}

/// Mỗi thanh đơn giản ghi mức tác động thật bằng dB, vừa ở cửa sổ nhỏ nhất, kể cả khi kéo hết cỡ.
#[test]
fn simple_sliders_show_their_effect_and_fit() {
    for lang in LANGS {
        for size in [NARROW, [899.0, 700.0], [961.0, 700.0], WINDOW_SIZE] {
            let size = [size[0], 1500.0];
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            app.open_page(Page::Eq);
            let mut shown = |app: &mut NineVoxApp| -> Vec<String> {
                let output = frames.settle(app, size);
                check_fit(&output, size, "thanh EQ đơn giản");
                check_controls(&frames.ctx, size, "thanh EQ đơn giản");
                let texts = texts(&output).into_iter().map(|t| t.text);
                texts.filter(|t| t.ends_with(" dB")).collect()
            };
            let has = |all: &[String], wanted: &[&str]| {
                for text in wanted {
                    assert!(all.iter().any(|t| t == text), "{text}: {all:?}");
                }
            };
            assert_eq!(shown(&mut app).iter().filter(|t| *t == "0.0 dB").count(), 6);
            app.session.config.dsp.eq.select(EqPreset::Podcast);
            let podcast = ["+3.0 dB", "+3.5 dB", "+2.0 dB", "-5.0 dB", "-3.0 dB"];
            has(&shown(&mut app), &podcast);
            let tone = &mut app.session.config.dsp.eq.tone;
            (tone.warmth, tone.clarity, tone.rumble, tone.hiss) = (-100.0, 100.0, 100.0, 100.0);
            has(&shown(&mut app), &["-8.0 dB", "+8.0 dB", "-12.0 dB"]);
        }
    }
}

/// egui làm tròn giá trị của thanh trượt ngay khi vẽ. Cấu hình vừa nâng cấp phải qua được việc đó mà không đổi gì,
/// nếu không thì mở trang EQ cũng tạo một bước hoàn tác và dấu `*` ở profile.
#[test]
fn drawing_an_upgraded_configuration_does_not_change_it() {
    let old = include_str!("../../tests/data/config-0.3.1.json");
    let config = Config::parse(old).unwrap().0;
    let mut frames = Frames::new();
    let mut app = NineVoxApp::with_session(
        &frames.ctx,
        Session::new(config, "khong-ton-tai.json".into()),
    );
    app.session.config.advanced_eq = false;
    for id in [1, 2, 3, 4] {
        app.session.apply_profile(id).unwrap();
        app.open_page(Page::Eq);
        let before = app.session.config.clone();
        frames.settle(&mut app, WINDOW_SIZE);
        assert!(app.session.config == before, "profile {id} tự đổi");
        assert!(matches!(app.session.profile_state(), ProfileState::Saved(p) if p.id == id));
    }
}

#[test]
fn look_changes_keep_page_and_edits() {
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::Vi);
    app.open_page(Page::Eq);
    app.session.config.advanced_eq = true;
    app.session.config.dsp.input_gain_db = 7.5;
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System] {
        for accent in AccentChoice::ALL {
            for glass in [GlassChoice::On, GlassChoice::Off, GlassChoice::Auto] {
                app.session.config.app.theme = theme;
                app.session.config.app.accent = accent;
                app.session.config.app.glass = glass;
                let output = frames.settle(&mut app, WINDOW_SIZE);
                check_fit(&output, WINDOW_SIZE, "đổi giao diện");
                // Không có cửa sổ thật thì kính luôn phải lùi về nền đặc.
                assert!(!app.glass);
                let p = pal(&frames.ctx);
                assert!(p == theme::Palette::new(p.dark, accent, false));
                assert_eq!(app.page, Page::Eq);
                assert!(app.session.config.advanced_eq);
                assert_eq!(app.session.config.dsp.input_gain_db, 7.5);
            }
        }
    }
}

/// Mục Màu có đúng ba tông, bấm là đổi ngay và chỉ đổi màu. Theme và Ngôn ngữ vẫn có lựa chọn theo Windows.
#[test]
fn settings_offer_three_languages_and_three_colors() {
    for (lang, color, glass, tones, systems) in [
        (
            Lang::Vi,
            "Màu",
            "Kính mờ",
            ["NineVox", "Xanh lá", "Xanh dương"],
            ["Theo hệ thống", "Theo Windows"],
        ),
        (
            Lang::En,
            "Color",
            "Glass effect",
            ["NineVox", "Green", "Blue"],
            ["System", "System"],
        ),
    ] {
        let mut frames = Frames::new();
        let mut app = app(&frames.ctx, lang);
        app.open_page(Page::Settings);
        for (tone, name) in AccentChoice::ALL.into_iter().zip(tones).rev() {
            let mut before = app.session.config.clone();
            // Chữ "NineVox" còn có ở header, nên bấm đúng vào nút.
            frames.press_item(&mut app, WINDOW_SIZE, name);
            before.app.accent = tone;
            assert!(app.session.config == before, "{name}: chỉ đổi màu");
            let output = frames.settle(&mut app, WINDOW_SIZE);
            check_fit(&output, WINDOW_SIZE, name);
            let p = pal(&frames.ctx);
            assert!(p == theme::Palette::new(p.dark, tone, false), "{name}");
            let all: Vec<String> = texts(&output).into_iter().map(|t| t.text).collect();
            let at = |name: &str| all.iter().position(|t| t == name).expect(name);
            // Giữa nhãn "Màu" và nhãn "Kính mờ" là ba nút và một dòng giải thích.
            assert_eq!(all[at(color) + 1..at(glass) - 1], tones);
            assert!(all.iter().all(|t| !t.contains("Ahri")), "{all:?}");
            for name in ["Tiếng Việt", "English"].into_iter().chain(systems) {
                let count = all.iter().filter(|t| *t == name).count();
                let wanted = systems.iter().filter(|s| **s == name).count().max(1);
                assert_eq!(count, wanted, "{name}");
            }
        }
    }
}

/// Thẻ Giới thiệu nằm cuối trang Cài đặt ở mọi bề ngang, cạnh hoặc ngay dưới thẻ Cập nhật, đủ ý, và logo mang đúng màu của
/// tông.
#[test]
fn settings_end_with_the_about_card() {
    let version = env!("CARGO_PKG_VERSION");
    for (lang, title, updates, data, lines, button) in [
        (
            Lang::Vi,
            "Giới thiệu",
            "Cập nhật",
            "Dữ liệu và khôi phục",
            [
                "NineVox".to_owned(),
                format!("Phiên bản {version} · Miễn phí, mã nguồn mở"),
                "Tác giả: Quoc (Nanichoke)".into(),
                "Làm sạch tiếng mic trước khi gửi tới Discord, OBS hay ứng dụng khác: khử noise, EQ và đổi giọng.".into(),
                "VB-CABLE không đi kèm NineVox: bạn tự cài từ trang của VB-Audio.".into(),
                "Engine và model giọng AI cũng không đi kèm. Chúng là của bên thứ ba và có điều khoản riêng.".into(),
            ],
            "Giấy phép bên thứ ba",
        ),
        (
            Lang::En,
            "About",
            "Updates",
            "Data and recovery",
            [
                "NineVox".to_owned(),
                format!("Version {version} · Free and open source"),
                "Author: Quoc (Nanichoke)".into(),
                "Cleans up your mic before it reaches Discord, OBS, or any other app: noise reduction, EQ, and a voice changer.".into(),
                "VB-CABLE is not included with NineVox. You install it yourself from the VB-Audio website.".into(),
                "The AI voice engine and models are not included either. They belong to third parties and have their own terms.".into(),
            ],
            "Third-party licenses",
        ),
    ] {
        let looks = AccentChoice::ALL
            .into_iter()
            .flat_map(|tone| [ThemeChoice::Dark, ThemeChoice::Light].map(|theme| (tone, theme)));
        for (tone, theme) in looks {
            // Đủ cao để thấy cả trang: một cột, hai cột, và màn hình rộng.
            for size in [[NARROW[0], 2600.0], TALL, [1920.0, 1600.0]] {
                let what = format!("{lang:?} {tone:?} {theme:?} {size:?}");
                let mut frames = Frames::new();
                let mut app = app(&frames.ctx, lang);
                (app.session.config.app.accent, app.session.config.app.theme) = (tone, theme);
                app.open_page(Page::Settings);
                let output = frames.settle(&mut app, size);
                check_fit(&output, size, &what);
                check_controls(&frames.ctx, size, &what);
                let p = pal(&frames.ctx);
                assert_eq!(p.dark, theme == ThemeChoice::Dark, "{what}");

                let drawn = texts(&output);
                let start = drawn.iter().position(|t| t.text == title).expect(&what);
                let (above, card) = drawn.split_at(start);
                let (top, clip) = (card[0].rect.top(), card[0].clip);
                let beside = above.iter().position(|t| t.text == updates).expect(&what);
                let (above, beside) = above.split_at(beside);
                assert!(above.iter().any(|t| t.text == data), "{what}");
                for t in above.iter().filter(|t| t.clip == clip) {
                    assert!(t.rect.bottom() < top, "{what}: {:?} nằm dưới", t.text);
                }
                let side_by_side = (beside[0].rect.top() - top).abs() < 1.5;
                assert_eq!(side_by_side, size[0] > 800.0, "{what}");
                if side_by_side {
                    assert!(beside[0].rect.left() < card[0].rect.left(), "{what}");
                }
                let card: Vec<&Drawn> = card.iter().filter(|t| t.clip == clip).collect();
                let shown: Vec<&str> = card.iter().map(|t| t.text.as_str()).collect();
                let wanted = [title].into_iter().chain(lines.iter().map(String::as_str));
                assert_eq!(shown, wanted.chain([button]).collect::<Vec<_>>(), "{what}");

                // Chín thanh của logo, đúng thứ tự màu, nằm cạnh tên.
                let name = card[1].rect;
                let bars: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        Shape::LineSegment { points, stroke }
                            if points[0].y > top && points[0].x < name.left() =>
                        {
                            Some(stroke.color)
                        }
                        _ => None,
                    })
                    .filter(|c| p.logo.contains(c))
                    .collect();
                assert_eq!(bars, p.logo, "{what}");
            }
        }
    }
}

/// Đổi ngôn ngữ có tác dụng ngay ở khung hình sau, kể cả với lỗi và thông báo đã có từ trước.
#[test]
fn switching_language_takes_effect_at_once() {
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::Vi);
    let before = app.session.config.clone();
    app.session.last_error = Some(text!(
        "Không mở được micro",
        "Could not open the microphone"
    ));
    app.toast(text!("Đã lưu profile.", "Profile saved."), false);
    frames.settle(&mut app, WINDOW_SIZE);
    let shown = |app: &mut NineVoxApp, frames: &mut Frames| -> Vec<String> {
        let output = frames.frame(app, WINDOW_SIZE, Vec::new());
        texts(&output).into_iter().map(|t| t.text).collect()
    };
    for (choice, expected) in [
        (
            LanguageChoice::English,
            [
                "Overview",
                "Could not open the microphone",
                "Profile saved.",
            ],
        ),
        (
            LanguageChoice::Vietnamese,
            ["Tổng quan", "Không mở được micro", "Đã lưu profile."],
        ),
    ] {
        app.session.config.app.language = choice;
        let all = shown(&mut app, &mut frames);
        for text in expected {
            assert!(all.iter().any(|t| t == text), "{text}: {all:?}");
        }
    }
    assert!(
        app.session.config == before,
        "tên profile và mọi mục khác giữ nguyên"
    );
}

#[test]
fn dialogs_fit_and_escape_cancels() {
    for lang in LANGS {
        dialogs_fit(lang);
    }
}

fn dialogs_fit(lang: Lang) {
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, lang);
    let id = app.session.config.profiles[0].id;
    let name = "Long name ".repeat(5);
    let (dir, web) = (TempDir::new("hop-thoai"), newer_online());
    app.updates = update_tests::open(&dir, &web);
    app.updates.check(1);
    update_tests::settle(&mut app.updates);
    for dialog in [
        Dialog::DownloadUpdate,
        Dialog::Close { remember: true },
        Dialog::NewProfile { name: name.clone() },
        Dialog::Rename { id, name },
        Dialog::Delete { id },
    ] {
        app.dialog = Some(dialog);
        let output = frames.settle(&mut app, NARROW);
        assert!(app.dialog.is_some());
        for Drawn { text, rect, .. } in texts(&output) {
            assert!(rect.right() <= NARROW[0], "{text}");
            let leaked = lang == Lang::En && looks_vietnamese(&text);
            assert!(!leaked, "còn tiếng Việt: {text}");
        }
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frames.frame(&mut app, NARROW, vec![escape]);
        assert!(app.dialog.is_none());
    }
    assert_eq!(app.session.config.profiles.len(), 4);
    assert!(!app.quitting);
}

const CTRL_ALT: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    ..Modifiers::NONE
};

/// Trang Cài đặt đang chờ phím cho Mute, chức năng đang giữ sẵn `Ctrl+Alt+K`.
fn capturing(lang: Lang) -> (Frames, NineVoxApp) {
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, lang);
    let hotkeys = &mut app.session.config.app.hotkeys;
    let old = "Ctrl+Alt+K".parse().unwrap();
    hotkeys.assign(HotkeyAction::Mute, old).unwrap();
    app.open_page(Page::Settings);
    frames.settle(&mut app, WINDOW_SIZE);
    app.capturing = Some(Capture::new(HotkeyAction::Mute));
    (frames, app)
}

impl Frames {
    fn key(&mut self, app: &mut NineVoxApp, key: Key, pressed: bool) -> Vec<String> {
        let event = Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: self.modifiers,
        };
        let output = self.frame(app, WINDOW_SIZE, vec![event]);
        texts(&output).into_iter().map(|t| t.text).collect()
    }

    /// Giữ `held`, nhấn rồi nhả `key` như trên bàn phím thật, mỗi việc một khung hình.
    fn chord(&mut self, app: &mut NineVoxApp, held: &[(Key, Modifiers)], key: Key) {
        self.keys(app, held, &[key]);
    }

    fn keys(&mut self, app: &mut NineVoxApp, held: &[(Key, Modifiers)], keys: &[Key]) {
        for (modifier, bit) in held {
            self.modifiers = self.modifiers | *bit;
            self.key(app, *modifier, true);
            assert!(
                app.capturing.is_some(),
                "{modifier:?} đứng riêng phải chờ tiếp"
            );
            assert!(app.toast.is_none(), "{modifier:?} không được báo lỗi");
        }
        for key in keys {
            self.key(app, *key, true);
        }
        for key in keys {
            self.key(app, *key, false);
        }
        self.modifiers = Modifiers::NONE;
        for (modifier, _) in held {
            self.key(app, *modifier, false);
        }
    }
}

fn mute_keys(app: &NineVoxApp) -> String {
    app.session
        .config
        .app
        .hotkeys
        .mute
        .keys
        .unwrap()
        .to_string()
}

#[test]
fn hotkey_capture_waits_for_the_main_key() {
    let (ctrl, alt, shift) = (Modifiers::CTRL, Modifiers::ALT, Modifiers::SHIFT);
    let cases: [(&[(Key, Modifiers)], Key, &str); 8] = [
        (&[(Key::ControlLeft, ctrl)], Key::M, "Ctrl+M"),
        (&[(Key::ControlRight, ctrl)], Key::M, "Ctrl+M"),
        (
            &[(Key::ControlLeft, ctrl), (Key::AltLeft, alt)],
            Key::M,
            "Ctrl+Alt+M",
        ),
        (
            &[(Key::AltRight, alt), (Key::ControlRight, ctrl)],
            Key::M,
            "Ctrl+Alt+M",
        ),
        (
            &[(Key::ControlLeft, ctrl), (Key::ShiftLeft, shift)],
            Key::F9,
            "Ctrl+Shift+F9",
        ),
        (
            &[(Key::ShiftRight, shift), (Key::ControlRight, ctrl)],
            Key::F9,
            "Ctrl+Shift+F9",
        ),
        (&[(Key::AltLeft, alt)], Key::Num0, "Alt+0"),
        // Ctrl+Z là Hoàn tác của app, nhưng khi đang đặt phím thì không.
        (
            &[(Key::ControlLeft, ctrl), (Key::AltLeft, alt)],
            Key::Z,
            "Ctrl+Alt+Z",
        ),
    ];
    for (held, key, expected) in cases {
        let (mut frames, mut app) = capturing(Lang::Vi);
        frames.chord(&mut app, held, key);
        assert!(app.capturing.is_none() && app.toast.is_none(), "{expected}");
        assert_eq!(mute_keys(&app), expected);
    }
}

#[test]
fn two_main_keys_are_saved_after_everything_is_released() {
    let ctrl = (Key::ControlRight, Modifiers::CTRL);
    let (mut frames, mut app) = capturing(Lang::En);
    frames.keys(&mut app, &[ctrl], &[Key::U, Key::I]);
    assert!(app.capturing.is_none() && app.toast.is_none());
    assert_eq!(mute_keys(&app), "Ctrl+U+I");

    // Phần đầu của tổ hợp và thứ tự ngược lại đều bị từ chối cho chức năng khác.
    app.capturing = Some(Capture::new(HotkeyAction::Bypass));
    for keys in [&[Key::U][..], &[Key::I], &[Key::I, Key::U]] {
        frames.keys(&mut app, &[ctrl], keys);
        let shown = app.toast.take().expect("phải báo trùng");
        assert!(shown.text.as_str().contains("Mute"), "{}", shown.text);
        assert!(app.capturing.is_some());
        assert_eq!(app.session.config.app.hotkeys.bypass.keys, None);
    }
}

/// Chưa thả tay thì chưa lưu và chưa đăng ký, nên phím vừa đặt không tự chạy vì đang bị giữ.
#[test]
fn new_hotkey_is_saved_and_registered_only_after_release() {
    let (mut frames, mut app) = capturing(Lang::Vi);
    assert!(app.wanted_hotkeys().is_none(), "đang chờ thì gỡ phím cũ");
    frames.modifiers = CTRL_ALT;
    for _ in 0..3 {
        let shown = frames.key(&mut app, Key::M, true);
        assert!(shown.iter().any(|t| t == "Ctrl+Alt+M+…"), "{shown:?}");
        assert!(app.wanted_hotkeys().is_none(), "tay còn giữ phím");
        assert_eq!(mute_keys(&app), "Ctrl+Alt+K");
    }
    frames.key(&mut app, Key::M, false);
    assert!(app.wanted_hotkeys().is_none(), "còn giữ Ctrl+Alt");
    frames.modifiers = Modifiers::NONE;
    frames.frame(&mut app, WINDOW_SIZE, Vec::new());
    assert_eq!(mute_keys(&app), "Ctrl+Alt+M");
    assert_eq!(app.wanted_hotkeys(), Some(app.session.config.app.hotkeys));

    // Rời cửa sổ khi còn giữ phím: hủy, và phím cũ dùng lại được ngay.
    app.capturing = Some(Capture::new(HotkeyAction::Mute));
    frames.key(&mut app, Key::F9, true);
    frames.focused = false;
    frames.frame(&mut app, WINDOW_SIZE, Vec::new());
    assert!(app.wanted_hotkeys().is_some());
    assert_eq!(mute_keys(&app), "Ctrl+Alt+M");
}

/// Tổ hợp hai phím phải nói rõ nó giữ lại phím nào, và chữ dài nhất vẫn đọc được trọn vẹn.
#[test]
fn two_key_hotkeys_warn_and_fit() {
    for (lang, warning) in [(Lang::Vi, "giữ lại cả"), (Lang::En, "also holds back")] {
        for size in [NARROW, [961.0, 700.0], WINDOW_SIZE] {
            let size = [size[0], 1800.0];
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            app.open_page(Page::Settings);
            let hotkeys = &mut app.session.config.app.hotkeys;
            for (action, keys) in HotkeyAction::ALL.into_iter().zip([
                "Ctrl+U+I",
                "Ctrl+Alt+Shift+PageDown+PageUp",
                "Ctrl+Alt+M",
                "Ctrl+Shift+Insert+Space",
            ]) {
                hotkeys.assign(action, keys.parse().unwrap()).unwrap();
            }
            hotkeys.next_profile.enabled = false;
            let output = frames.settle(&mut app, size);
            check_fit(&output, size, "bốn phím tắt");
            check_controls(&frames.ctx, size, "bốn phím tắt");
            let warnings: Vec<_> = texts(&output)
                .into_iter()
                .filter(|t| t.text.contains(warning))
                .collect();
            assert_eq!(warnings.len(), 2, "chỉ tổ hợp hai phím đang bật");
            assert!(warnings[0].text.contains("Ctrl+U ") && warnings[0].text.contains("Ctrl+I"));
        }
    }
}

#[test]
fn refused_keys_keep_the_old_hotkey_and_keep_waiting() {
    let (ctrl, alt) = (
        (Key::ControlLeft, Modifiers::CTRL),
        (Key::AltLeft, Modifiers::ALT),
    );
    let cases: [(&[(Key, Modifiers)], Key, &str, &str); 7] = [
        (&[], Key::M, "cần đi kèm Ctrl", "needs Ctrl or Alt"),
        (&[], Key::F12, "Windows giữ F12", "reserves F12"),
        (&[ctrl], Key::Enter, "Phím Enter chưa", "Enter key is not"),
        (&[ctrl], Key::Z, "soạn thảo", "common editing shortcut"),
        (&[alt], Key::F4, "phím của Windows", "a Windows shortcut"),
        (
            &[ctrl, alt],
            Key::Delete,
            "phím của Windows",
            "a Windows shortcut",
        ),
        (&[ctrl, alt], Key::B, "đang dùng cho", "already used for"),
    ];
    for lang in LANGS {
        for (held, key, vi, en) in cases {
            let (mut frames, mut app) = capturing(lang);
            let taken = "Ctrl+Alt+B".parse().unwrap();
            let hotkeys = &mut app.session.config.app.hotkeys;
            hotkeys.assign(HotkeyAction::Bypass, taken).unwrap();
            let before = app.session.config.clone();
            frames.chord(&mut app, held, key);
            let shown = app.toast.take().expect("phải báo lỗi");
            assert!(shown.error);
            let expected = if lang == Lang::En { en } else { vi };
            assert!(shown.text.as_str().contains(expected), "{}", shown.text);
            assert!(app.session.config == before, "phím cũ phải còn nguyên");
            // Không phải bấm lại nút: thử ngay tổ hợp khác.
            frames.chord(&mut app, &[ctrl, alt], Key::M);
            assert_eq!(mute_keys(&app), "Ctrl+Alt+M");
            assert!(app.capturing.is_none());
        }
    }
}

#[test]
fn capture_ends_without_changes_when_the_user_leaves() {
    let ctrl = (Key::ControlLeft, Modifiers::CTRL);
    for held in [&[][..], &[ctrl][..]] {
        let (mut frames, mut app) = capturing(Lang::Vi);
        frames.chord(&mut app, held, Key::Escape);
        assert!(app.capturing.is_none() && app.toast.is_none());
        assert_eq!(mute_keys(&app), "Ctrl+Alt+K");
    }
    // Alt+Tab, đổi trang hay hộp thoại: không được chờ mãi, vì lúc chờ mọi phím tắt đều bị gỡ.
    let leave: [fn(&mut Frames, &mut NineVoxApp); 4] = [
        |frames, _| frames.focused = false,
        |_, app| app.open_page(Page::Eq),
        |_, app| app.dialog = Some(Dialog::Close { remember: false }),
        |_, app| app.visible = false,
    ];
    for leave in leave {
        let (mut frames, mut app) = capturing(Lang::Vi);
        leave(&mut frames, &mut app);
        frames.frame(&mut app, WINDOW_SIZE, Vec::new());
        assert!(app.capturing.is_none());
        assert_eq!(mute_keys(&app), "Ctrl+Alt+K");
    }
}

#[test]
fn waiting_button_shows_held_keys_and_fits() {
    for (lang, text) in [
        (Lang::Vi, "Ctrl+Alt+… (Esc để hủy)"),
        (Lang::En, "Ctrl+Alt+… (Esc cancels)"),
    ] {
        for size in [NARROW, WINDOW_SIZE] {
            let (mut frames, mut app) = capturing(lang);
            // Đủ cao để cả thẻ phím tắt nằm trong khung hình ở cửa sổ hẹp.
            let size = [size[0], 1600.0];
            frames.modifiers = CTRL_ALT;
            let output = frames.settle(&mut app, size);
            check_fit(&output, size, text);
            assert!(texts(&output).iter().any(|t| t.text == text), "{text}");
            frames.modifiers = CTRL_ALT | Modifiers::SHIFT;
            check_fit(&frames.settle(&mut app, size), size, "đủ ba phím bổ trợ");
            check_controls(&frames.ctx, size, text);
        }
    }
}

#[test]
fn close_never_strands_the_user() {
    use CloseAction::*;
    for choice in [OnClose::Ask, OnClose::Tray, OnClose::Exit] {
        assert_eq!(close_action(choice, false, false), Exit);
        assert_eq!(close_action(choice, true, true), Exit);
    }
    assert_eq!(close_action(OnClose::Ask, true, false), Ask);
    assert_eq!(close_action(OnClose::Tray, true, false), Hide);
    assert_eq!(close_action(OnClose::Exit, true, false), Exit);
}

/// Bấm vào chữ `label` đang hiện trên trang.
fn press(frames: &mut Frames, app: &mut NineVoxApp, label: &str) {
    let output = frames.settle(app, TALL);
    let drawn = texts(&output);
    let found = drawn.iter().find(|t| t.text == label);
    let at = found.unwrap_or_else(|| panic!("không thấy {label:?}")).rect;
    frames.click(app, TALL, at.center());
}

/// Đủ cao để thấy cả trang mà không cuộn.
const TALL: [f32; 2] = [1280.0, 1600.0];

#[test]
fn voice_page_switches_presets_and_modes() {
    for (lang, on, cinema, female, anime) in [
        (
            Lang::Vi,
            "Bật đổi giọng",
            "Trầm radio",
            "Giọng nữ nhanh (DSP)",
            "Anime/vui",
        ),
        (
            Lang::En,
            "Enable voice changer",
            "Radio deep",
            "Fast female voice (DSP)",
            "Anime/fun",
        ),
    ] {
        let mut frames = Frames::new();
        let mut app = app(&frames.ctx, lang);
        app.open_page(Page::Voice);
        press(&mut frames, &mut app, on);
        assert!(app.session.config.dsp.voice.enabled);
        press(&mut frames, &mut app, cinema);
        let voice = app.session.config.dsp.voice;
        assert_eq!(voice.deep, DeepVoice::presets()[2].1);
        press(&mut frames, &mut app, female);
        press(&mut frames, &mut app, anime);
        let voice = app.session.config.dsp.voice;
        assert_eq!(voice.mode, VoiceMode::Female);
        assert_eq!(voice.female, FemaleVoice::presets()[2].1);
        press(&mut frames, &mut app, on);
        assert!(!app.session.config.dsp.voice.enabled);
    }
}

/// Lời nhắc dùng có trách nhiệm là thẻ đầu tiên của trang, trên cả chỗ chọn giọng, và còn đủ ba ý.
#[test]
fn the_voice_page_starts_with_the_responsible_use_note() {
    for (lang, back, title, switch, lines) in [
        (
            Lang::Vi,
            "Về bàn",
            "Dùng có trách nhiệm",
            "Đổi giọng khi nói",
            [
                "Không dùng để giả làm người khác hoặc lừa dối người nghe.",
                "Chỉ dùng model có giấy phép rõ ràng và được người có giọng đồng ý.",
                "File .pth lạ có thể chứa mã độc. NineVox sẽ không tự chạy chúng.",
            ],
        ),
        (
            Lang::En,
            "Back to desk",
            "Use responsibly",
            "Live voice changer",
            [
                "Do not use it to impersonate someone or deceive listeners.",
                "Only use models with a clear license and the speaker's consent.",
                "Unknown .pth files can contain malicious code. NineVox will never run them on its own.",
            ],
        ),
    ] {
        for kind in [
            VoiceKind::Dsp(VoiceMode::Deep),
            VoiceKind::Dsp(VoiceMode::Female),
            VoiceKind::Ai,
        ] {
            for size in [NARROW, WINDOW_SIZE, TALL] {
                let what = format!("{lang:?} {kind:?} {size:?}");
                let mut frames = Frames::new();
                let mut app = app(&frames.ctx, lang);
                app.session.config.dsp.voice.choose(kind);
                app.open_page(Page::Voice);
                let drawn = texts(&frames.settle(&mut app, size));
                let one = |text: &str| -> Rect {
                    let same = drawn.iter().filter(|t| t.text == text);
                    let same: Vec<Rect> = same.map(|t| t.rect).collect();
                    assert_eq!(same.len(), 1, "{what}: {text}");
                    same[0]
                };
                let (header, note) = (one(back), one(title));
                let mut last = header;
                for text in [title].into_iter().chain(lines).chain([switch]) {
                    let rect = one(text);
                    assert!(rect.top() > last.top(), "{what}: {text}");
                    last = rect;
                }
                // Không có gì chen giữa hàng tên trang và lời nhắc.
                let between =
                    |t: &&Drawn| t.rect.top() > header.bottom() && t.rect.top() < note.top();
                let first = drawn.iter().find(between).map(|t| &t.text);
                assert_eq!(first, None, "{what}");
            }
        }
    }
}

/// Kiểm tra thư viện ngay tại chỗ, như luồng nền vẫn làm.
fn check_library(app: &mut NineVoxApp) {
    let config = &app.session.config;
    let models = config.library.models.iter();
    let job = Job {
        engine_dir: config.ai.engine_dir.clone(),
        models: models.map(|m| (m.id, m.dir.clone(), m.bytes)).collect(),
    };
    app.session
        .show_report(scout::run(&job, &Places::default()));
}

/// Dùng, đổi tên và bỏ model từ giao diện: đúng model, đúng thanh của nó, và file trên đĩa còn nguyên.
#[test]
fn the_voice_library_works_from_the_page() {
    let dir = TempDir::new("ui-lib");
    let (one, two) = (dir.0.join("mot"), dir.0.join("hai"));
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::Vi);
    app.open_page(Page::Voice);
    let drawn = texts(&frames.settle(&mut app, TALL));
    assert!(drawn.iter().any(|t| t.text.contains("Chưa có model nào")));
    assert!(drawn.iter().any(|t| t.text == "Thêm model…"));
    assert!(drawn.iter().any(|t| t.text.contains("giả làm người khác")));

    app.session.add_model(&fixtures::model(&one)).unwrap();
    check_library(&mut app);
    let told = app.session.add_model(&fixtures::model(&two)).unwrap();
    assert!(told.as_str().contains("cùng một model"));
    check_library(&mut app);
    app.session.edit_model(2, "Giọng hai", "");
    app.session.config.library.find_mut(2).unwrap().voice.pitch = 6.0;
    let drawn = texts(&frames.settle(&mut app, TALL));
    let count = |text: &str| drawn.iter().filter(|t| t.text.contains(text)).count();
    assert_eq!(count("dùng được"), 2);
    assert_eq!(count("2.0.0-rc.0 · 2 giọng"), 2);
    assert_eq!(count("chưa rõ — chỉ dùng cá nhân"), 2);
    assert_eq!(count("Trùng tên và dung lượng"), 2);
    assert_eq!(count("2 model, "), 1, "tổng dung lượng");

    // Đang ở giọng DSP: "Dùng" chuyển luôn sang giọng AI, nhưng không tự bật.
    let second = drawn.iter().rfind(|t| t.text == "Dùng").unwrap();
    frames.click(&mut app, TALL, second.rect.center());
    let voice = app.session.config.dsp.voice;
    assert_eq!((voice.kind(), voice.is_on()), (VoiceKind::Ai, false));
    assert_eq!(app.session.config.active_model().unwrap().id, 2);
    assert_eq!(voice.ai.pitch, 6.0);
    let drawn = texts(&frames.settle(&mut app, TALL));
    assert_eq!(drawn.iter().filter(|t| t.text == "đang chọn").count(), 1);

    app.dialog = Some(Dialog::EditModel {
        id: 2,
        name: "Giọng sáng".into(),
        source: "trang chính thức".into(),
    });
    press(&mut frames, &mut app, "Lưu");
    let model = app.session.config.library.find(2).unwrap();
    assert_eq!(
        (&*model.name, model.source()),
        ("Giọng sáng", "trang chính thức")
    );
    app.dialog = Some(Dialog::RemoveModel { id: 2 });
    let drawn = texts(&frames.settle(&mut app, TALL));
    assert!(drawn.iter().any(|t| t.text.contains("vẫn còn nguyên")));
    press(&mut frames, &mut app, "Bỏ khỏi thư viện");
    assert!(app.dialog.is_none());
    assert_eq!(app.session.config.library.models.len(), 1);
    assert_eq!(app.session.config.active_model(), None);
    assert!(two.join("waveform_generator.bin").is_file());
}

/// Hai hộp thoại của thư viện vừa cửa sổ nhỏ nhất ở cả hai ngôn ngữ, với tên dài nhất.
#[test]
fn library_dialogs_fit() {
    for lang in LANGS {
        for size in [NARROW, WINDOW_SIZE] {
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            app.open_page(Page::Voice);
            app.session.config.library = library(&mut app.session);
            for dialog in [
                Dialog::EditModel {
                    id: 1,
                    name: "W W W".into(),
                    source: String::new(),
                },
                Dialog::RemoveModel { id: 1 },
                Dialog::RemoveModel { id: 2 },
            ] {
                app.dialog = Some(dialog);
                let output = frames.settle(&mut app, size);
                check_fit(&output, size, &format!("{lang:?} {size:?}"));
            }
        }
    }
}

/// Thư viện có đủ mọi tình trạng, đường dẫn nào cũng mang chữ `bi-mat`. Kết quả kiểm tra được đặt thẳng vào phiên.
fn library(session: &mut Session) -> Library {
    let info = |name: &str| ModelInfo {
        path: r"E:\bi-mat\model.toml".into(),
        name: name.into(),
        version: "2.0.0-rc.0".into(),
        voices: vec![Voice {
            index: 1,
            name: "jvs002".into(),
            pitch: Some(56.6),
        }],
        bytes: 41_951_616,
    };
    let long = "JVS corpus with a very long name to fill the line";
    let missing = Err(Problem::ModelFolderMissing);
    let places = [
        r"D:\bi-mat\mot-thu-muc-co-ten-rat-dai-de-thu-xem-nut-bam-co-vua-khong",
        r"F:\bi-mat\jvs",
    ];
    let mut library = Library::default();
    let mut models = Vec::new();
    for (i, (found, candidates)) in [
        (Some(Ok(info(long))), &places[..0]),
        (Some(Ok(info(long))), &places[..0]),
        (Some(missing), &places[..]),
        (Some(Err(Problem::LeavesFolder)), &places[..0]),
        (None, &places[..0]),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = format!(r"E:\bi-mat\{i}");
        let model = library.add(&dir, [].into_iter()).unwrap();
        model.name = ["", "W W W W W W W W W W W W W W W W W W W W", "Jvs", "", ""][i].into();
        model.favorite = i % 2 == 1;
        model.source = "x ".repeat(i * 20).trim().into();
        if let Some(found) = found {
            let folder = Folder {
                bytes: found.is_ok().then_some(42_340_498),
                candidates: candidates.iter().map(|c| String::from(*c)).collect(),
                moved: None,
                found,
                dir,
            };
            models.push((model.id, folder));
        }
    }
    let engine = Folder {
        dir: r"E:\bi-mat\engine".into(),
        found: Err(Problem::EngineFolderMissing),
        bytes: None,
        candidates: places.map(String::from).to_vec(),
        moved: None,
    };
    session.show_report(Report {
        engine: Some(engine),
        models,
    });
    library
}

/// Giọng AI và giọng DSP loại trừ nhau ngay ở nút chọn; giọng DSP đang dùng thành tiếng dự phòng.
#[test]
fn choosing_the_ai_voice_replaces_the_dsp_voice() {
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::Vi);
    app.open_page(Page::Voice);
    press(&mut frames, &mut app, "Bật đổi giọng");
    let state = |app: &NineVoxApp| {
        let v = &app.session.config.dsp.voice;
        (v.enabled, v.ai.enabled, v.ai.dsp_fallback, v.mode)
    };
    assert_eq!(state(&app), (true, false, false, VoiceMode::Deep));
    press(&mut frames, &mut app, "Giọng nữ AI (thử nghiệm)");
    assert_eq!(state(&app), (false, true, true, VoiceMode::Deep));
    press(&mut frames, &mut app, "Nữ DSP");
    assert_eq!(state(&app), (false, true, true, VoiceMode::Female));
    press(&mut frames, &mut app, "Giọng của bạn");
    assert_eq!(state(&app), (false, true, false, VoiceMode::Female));
    press(&mut frames, &mut app, "Thử đường truyền");
    assert_eq!(app.session.config.ai.engine, EngineChoice::Passthrough);
    press(&mut frames, &mut app, "Giọng trầm");
    assert_eq!(state(&app), (true, false, false, VoiceMode::Deep));
    press(&mut frames, &mut app, "Bật đổi giọng");
    assert_eq!(state(&app), (false, false, false, VoiceMode::Deep));
}

/// Mọi trạng thái của giọng AI: vừa cửa sổ, không lộ đường dẫn, và chỉ gọi là Beatrice khi đúng là Beatrice.
fn ai_voice_fits_and_tells_the_truth(lang: Lang) {
    /// Năm model trong thư viện làm trang dài hơn `TALL`.
    const WHOLE: [f32; 2] = [1280.0, 2600.0];
    use crate::ai::{engine::Info, host::*, model::PluginFile};
    let survey = |ok: bool| {
        let found = Survey {
            plugin: Ok(PluginFile {
                path: r"E:\bi-mat\Beatrice.vst3".into(),
                bytes: 12_345_678,
            }),
            model: Ok(ModelInfo {
                path: r"E:\bi-mat\model.toml".into(),
                name: "JVS corpus with a very long name to fill the line".into(),
                version: "2.0.0-rc.0".into(),
                voices: vec![Voice {
                    index: 1,
                    name: "jvs002".into(),
                    pitch: Some(56.6),
                }],
                bytes: 41_951_616,
            }),
            sidecar: Some(700_000),
        };
        let missing = Survey {
            sidecar: Some(700_000),
            ..Default::default()
        };
        std::sync::Arc::new(if ok { found } else { missing })
    };
    let info = |real| {
        Some(Info {
            name: if real {
                "Beatrice_2.0.0-rc.3"
            } else {
                "passthrough"
            }
            .into(),
            real,
            latency: 1800,
            latency_reported: real,
        })
    };
    let cases = [
        (AiState::Off, false, None, false),
        (
            AiState::NotConfigured(Problem::EngineNotChosen),
            false,
            None,
            false,
        ),
        (
            AiState::NotConfigured(Problem::ModelFolderMissing),
            true,
            None,
            false,
        ),
        (AiState::Loading, true, None, false),
        (AiState::Ready, true, info(true), true),
        (AiState::Ready, true, info(false), true),
        (AiState::Fallback(Problem::Crashed), true, info(true), false),
        (AiState::Failed(Problem::NoSound), true, info(true), false),
    ];
    for size in [NARROW, [899.0, 700.0], [961.0, 700.0], WINDOW_SIZE, WHOLE] {
        let mut frames = Frames::new();
        let mut app = app(&frames.ctx, lang);
        let (status, stats) = running(LONG);
        stats.ai_delay.store(2760.0);
        app.session.fake = Some((status, stats));
        app.session.config.ai.engine_dir = r"E:\bi-mat\engine".into();
        app.session.config.library = library(&mut app.session);
        app.session.config.ai.model_dir = r"E:\bi-mat\0".into();
        let voice = &mut app.session.config.dsp.voice;
        voice.choose(VoiceKind::Ai);
        voice.set_on(true);
        let controls = app.session.controls();
        controls.ai.open().unwrap();
        for (state, ok, info, heard) in cases.clone() {
            let real = info.as_ref().is_some_and(|i| i.real);
            controls.ai.heard.store(heard, Relaxed);
            app.session.fake_ai = Some(AiView {
                state,
                survey: survey(ok),
                info,
                usage: Usage {
                    cpu_percent: 312.0,
                    private_mb: 86.0,
                    working_set_mb: 1142.0,
                },
                pid: Some(1),
                failures: 4,
            });
            let before = app.session.config.clone();
            let what = format!("{lang:?} {size:?} {state:?} thật={real}");
            for page in [
                Page::Voice,
                Page::Overview,
                Page::Diagnostics,
                Page::Settings,
            ] {
                app.open_page(page);
                let output = frames.settle(&mut app, size);
                check_fit(&output, size, &what);
                check_controls(&frames.ctx, size, &what);
                let drawn = texts(&output);
                assert!(drawn[1].rect.right() <= 16.0 + 40.0 + 8.0 + 150.0, "{what}");
                let leak = drawn.iter().find(|t| t.text.contains("bi-mat"));
                assert!(leak.is_none(), "{what}: lộ đường dẫn");
                if page == Page::Voice && size == WHOLE && state == AiState::Ready {
                    let has = |text: &str| drawn.iter().any(|t| t.text.contains(text));
                    let unreal = ["AI engine chưa kết nối", "AI engine not connected"];
                    assert_eq!(unreal.iter().any(|t| has(t)), !real, "{what}");
                    assert_eq!(has("Beatrice_2"), real, "{what}");
                    let live = ["đang chạy", "running"];
                    let live = drawn.iter().any(|t| live.contains(&t.text.as_str()));
                    assert_eq!(live, real, "{what}");
                    let states = ["mất thư mục", "folder missing", "lỗi file", "file error"];
                    let told = drawn.iter().filter(|t| states.contains(&&*t.text));
                    assert_eq!(told.count(), 2, "{what}: hai model hỏng khác nhau");
                    assert!(has("80.8 MB") && has("2/5"), "{what}: tổng dung lượng thật");
                    assert!(
                        has("Studio") && has("~215 Hz") && has("2.0.0-rc.0"),
                        "{what}"
                    );
                }
            }
            assert!(
                app.session.config == before,
                "{what}: vẽ trang tự đổi cấu hình"
            );
        }
    }
}

#[test]
fn ai_voice_fits_and_tells_the_truth_in_vietnamese() {
    ai_voice_fits_and_tells_the_truth(Lang::Vi);
}

#[test]
fn ai_voice_fits_and_tells_the_truth_in_english() {
    ai_voice_fits_and_tells_the_truth(Lang::En);
}

/// Mọi hướng, khoảng thường và khoảng mở rộng, đang ở A hay B: vừa cửa sổ và nói đúng độ trễ.
#[test]
fn voice_page_and_header_fit_and_tell_the_truth() {
    for lang in LANGS {
        for size in [NARROW, [899.0, 700.0], [961.0, 700.0], WINDOW_SIZE, TALL] {
            for (mode, strong, bypass) in [
                (VoiceMode::Deep, false, false),
                (VoiceMode::Deep, true, true),
                (VoiceMode::Female, true, false),
            ] {
                let mut frames = Frames::new();
                let mut app = app(&frames.ctx, lang);
                let (status, stats) = running(LONG);
                stats.voice_delay.store(720.0);
                app.session.fake = Some((status, stats));
                app.session.config.bypass = bypass;
                let voice = &mut app.session.config.dsp.voice;
                (voice.enabled, voice.mode) = (true, mode);
                if strong {
                    voice.deep.depth = 150.0;
                    voice.female.pitch = 12.0;
                }
                let what = format!("{lang:?} {size:?} {mode:?} mạnh={strong} A={bypass}");
                for page in [Page::Voice, Page::Overview, Page::Diagnostics] {
                    app.open_page(page);
                    let output = frames.settle(&mut app, size);
                    check_fit(&output, size, &what);
                    check_controls(&frames.ctx, size, &what);
                    let drawn = texts(&output);
                    assert!(drawn[1].rect.right() <= 16.0 + 40.0 + 8.0 + 150.0, "{what}");
                    let told = drawn[1].text.contains('·');
                    assert_eq!(told, !bypass, "{what}: {}", drawn[1].text);
                    if page == Page::Voice && size == TALL {
                        assert!(drawn.iter().any(|t| t.text.contains("15 ms")), "{what}");
                        let extended = ["khoảng mở rộng", "extended range"];
                        let warned = |t: &Drawn| extended.iter().any(|e| t.text.contains(e));
                        assert_eq!(drawn.iter().any(warned), strong, "{what}");
                    }
                }
            }
        }
    }
}

// --- Bàn phòng thu ---

/// Một nút hoặc món đồ, đúng như trình đọc màn hình nhận được.
struct Item {
    label: String,
    rect: Rect,
    pressed: bool,
    focused: bool,
}

impl Frames {
    fn items(&mut self, app: &mut NineVoxApp, size: [f32; 2]) -> Vec<Item> {
        self.ctx.enable_accesskit();
        let output = self.settle(app, size);
        let update = output.platform_output.accesskit_update.unwrap();
        let focus = update.focus;
        let items = update.nodes.into_iter().filter_map(|(id, node)| {
            let (label, b) = (node.label()?, node.bounds()?);
            let min = Pos2::new(b.x0 as f32, b.y0 as f32);
            let max = Pos2::new(b.x1 as f32, b.y1 as f32);
            (node.role() == egui::Role::Button).then(|| Item {
                label: label.into(),
                rect: Rect::from_min_max(min, max),
                pressed: node.toggled() == Some(egui::accesskit::Toggled::True),
                focused: id == focus,
            })
        });
        items.collect()
    }

    /// Nút có đúng nhãn `label`, không có thì nút có nhãn bắt đầu bằng nó; phải có đúng một nút như vậy.
    fn item(&mut self, app: &mut NineVoxApp, size: [f32; 2], label: &str) -> Item {
        let mut found: Vec<Item> = self.items(app, size);
        let all: Vec<String> = found.iter().map(|i| i.label.clone()).collect();
        if all.iter().any(|l| l == label) {
            found.retain(|i| i.label == label);
        } else {
            found.retain(|i| i.label.starts_with(label));
        }
        assert_eq!(found.len(), 1, "{label:?} trong {all:?}");
        found.pop().unwrap()
    }

    fn press_item(&mut self, app: &mut NineVoxApp, size: [f32; 2], label: &str) {
        let at = self.item(app, size, label).rect.center();
        self.click(app, size, at);
    }
}

impl Frames {
    /// Bấm đúng vào chữ của nhãn `title`, như người dùng bấm "EQ ›" trên mixer.
    fn press_title(&mut self, app: &mut NineVoxApp, size: [f32; 2], title: &str) {
        let item = self.item(app, size, title).rect;
        let drawn = texts(&self.settle(app, size));
        let inside = |t: &&Drawn| t.text == title && item.contains(t.rect.center());
        let at = drawn.iter().find(inside).unwrap().rect.center();
        self.click(app, size, at);
    }

    /// Nhãn, vùng nắm và giá trị của mọi núm và cần gạt.
    fn sliders(&mut self, app: &mut NineVoxApp, size: [f32; 2]) -> Vec<(String, Rect, f32)> {
        self.ctx.enable_accesskit();
        let output = self.settle(app, size);
        let update = output.platform_output.accesskit_update.unwrap();
        let sliders = update.nodes.into_iter().filter_map(|(_, node)| {
            let ours = node.role() == egui::accesskit::Role::Slider;
            let (label, b) = (node.label().filter(|_| ours)?, node.bounds()?);
            let min = Pos2::new(b.x0 as f32, b.y0 as f32);
            let max = Pos2::new(b.x1 as f32, b.y1 as f32);
            let value = node.numeric_value().unwrap() as f32;
            Some((label.into(), Rect::from_min_max(min, max), value))
        });
        sliders.collect()
    }

    /// Vùng nắm và giá trị của núm hay cần gạt có nhãn bắt đầu bằng `label`.
    fn slider(&mut self, app: &mut NineVoxApp, size: [f32; 2], label: &str) -> (Rect, f32) {
        let mut found = self.sliders(app, size);
        found.retain(|(name, ..)| name.starts_with(label));
        assert_eq!(found.len(), 1, "{label}");
        (found[0].1, found[0].2)
    }

    fn button(&mut self, app: &mut NineVoxApp, size: [f32; 2], pos: Pos2, pressed: bool) {
        let event = Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(app, size, vec![Event::PointerMoved(pos), event]);
    }

    /// Nhấn ở điểm đầu, đi qua từng điểm rồi thả ở điểm cuối.
    fn drag(&mut self, app: &mut NineVoxApp, size: [f32; 2], path: &[Pos2]) {
        self.button(app, size, path[0], true);
        for at in path {
            self.frame(app, size, vec![Event::PointerMoved(*at)]);
        }
        self.button(app, size, *path.last().unwrap(), false);
        self.frame(app, size, Vec::new());
    }

    fn wheel(&mut self, app: &mut NineVoxApp, size: [f32; 2], at: Pos2, lines: f32) {
        self.frame(app, size, vec![Event::PointerMoved(at)]);
        let wheel = Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        };
        self.frame(app, size, vec![wheel]);
        self.frame(app, size, Vec::new());
    }

    fn tap(&mut self, app: &mut NineVoxApp, size: [f32; 2], key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            let event = Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            };
            self.frame(app, size, vec![event]);
        }
    }
}

/// Đường đi quanh núm từ mức này tới mức kia, mỗi bước vài độ.
fn around(dial: Rect, from: f32, to: f32) -> Vec<Pos2> {
    let steps = ((to - from).abs() / 2.0).ceil().max(1.0) as i32;
    (0..=steps)
        .map(|i| {
            let percent = egui::lerp(from..=to, i as f32 / steps as f32);
            let angle = (135.0 + 2.7 * percent).to_radians();
            dial.center() + dial.width() * 0.42 * vec2(angle.cos(), angle.sin())
        })
        .collect()
}

/// Như `app`, nhưng có chỗ lưu thật và chạy cả vòng ghi nhận thay đổi.
fn live_app(frames: &mut Frames, lang: Lang, dir: &TempDir) -> NineVoxApp {
    let mut app = app(&frames.ctx, lang);
    let config = app.session.config.clone();
    app.session = Session::new(config, dir.0.join("config.json"));
    app.session.fake = Some(running("Mic"));
    frames.live = true;
    frames.step = 0.02;
    app
}

/// Nút tròn trên mic bật tắt ngay tại bàn, biển tên dưới mic chỉ mở trang, và chỗ còn lại của mic không làm gì.
#[test]
fn the_mic_button_switches_the_voice_and_the_card_opens_the_page() {
    for lang in LANGS {
        for size in DESK_SIZES {
            for kind in [VoiceKind::Dsp(VoiceMode::Deep), VoiceKind::Ai] {
                let dir = TempDir::new("desk-mic");
                let mut frames = Frames::new();
                let mut app = live_app(&mut frames, lang, &dir);
                app.session.config.dsp.voice.choose(kind);
                app.session.config.dsp.voice.ai.pitch = 9.0;
                app.session.poll(false);
                let what = format!("{lang:?} {size:?} {kind:?}");
                let label = match lang {
                    Lang::Vi => "Bật/tắt đổi giọng",
                    Lang::En => "Turn voice changer on/off",
                };
                let title = Page::Voice.title();
                let before = app.session.config.clone();

                let button = frames.item(&mut app, size, label);
                let card = frames.item(&mut app, size, &format!("{title}. "));
                assert!(!button.pressed, "{what}");
                assert!(button.rect.width() >= 30.0, "{what}: {:?}", button.rect);
                assert!(button.rect.bottom() + 20.0 < card.rect.top(), "{what}");
                // Bấm vào thân mic bên cạnh nút.
                let beside = button.rect.center() - vec2(0.0, button.rect.height());
                frames.click(&mut app, size, beside);
                assert!(app.page == Page::Desk && app.session.config == before);

                frames.click(&mut app, size, button.rect.center());
                let voice = app.session.config.dsp.voice;
                assert_eq!(app.page, Page::Desk, "{what}");
                assert!(voice.is_on() && voice.kind() == kind, "{what}");
                assert!(voice.ai.pitch == 9.0 && app.session.config.ai == before.ai);
                assert!(frames.item(&mut app, size, label).pressed, "{what}");
                // Chưa có engine: nói rõ ngay trên bàn, và mic không hề nói là đang chạy.
                let mic = frames.item(&mut app, size, &format!("{title}. ")).label;
                let toast = app.toast.as_ref().map(|t| (t.error, t.text.to_string()));
                if kind == VoiceKind::Ai {
                    let (error, toast) = toast.unwrap();
                    assert!(error && toast.contains(title), "{toast}");
                    let claims = [t!("đang chạy", "running"), t!("sẵn sàng", "ready")];
                    assert!(!claims.iter().any(|c| mic.contains(c)), "{mic}");
                } else {
                    assert!(toast.is_none() && mic.contains(t!("đang chạy", "running")));
                }

                // Hoàn tác đưa về đúng như trước; bật lại rồi bấm lần nữa là tắt, lời nhắc cũ cũng hết.
                frames.tap(&mut app, size, Key::Z, Modifiers::CTRL);
                assert!(app.session.config.dsp == before.dsp, "{what}");
                frames.click(&mut app, size, button.rect.center());
                frames.click(&mut app, size, button.rect.center());
                let voice = app.session.config.dsp.voice;
                assert!(!voice.is_on() && voice.kind() == kind && app.toast.is_none());

                // Cả biển tên đều mở trang, và không bật tắt gì.
                for at in [card.rect.center(), card.rect.left_top() + vec2(6.0, 6.0)] {
                    frames.click(&mut app, size, at);
                    assert_eq!(app.page, Page::Voice, "{what}");
                    assert!(!app.session.config.dsp.voice.is_on(), "{what}");
                    app.open_page(Page::Desk);
                    frames.settle(&mut app, size);
                }
            }
        }
    }
}

/// Kéo quanh vòng 100 → 50 → 75: chỉ mức RNNoise đổi, mỗi lần kéo là một bước hoàn tác, và không mở trang.
#[test]
fn the_dial_turns_rnnoise_and_nothing_else() {
    for size in DESK_SIZES {
        let dir = TempDir::new("desk-dial");
        let mut frames = Frames::new();
        let mut app = live_app(&mut frames, Lang::En, &dir);
        let id = app.session.config.profiles[0].id;
        app.session.apply_profile(id).unwrap();
        app.session.config.dsp.denoise.amount = 100.0;
        app.session.poll(false);
        let before = app.session.config.dsp.clone();
        let label = "RNNoise amount";
        let (dial, shown) = frames.slider(&mut app, size, label);
        assert_eq!(shown, 100.0);
        assert!(dial.width() >= 60.0, "{size:?}: {dial:?}");

        // Chạm vào bất kỳ đâu trên núm, kể cả tâm và góc ngoài vòng, đều chưa đổi gì.
        for at in [dial.center(), dial.left_center() + vec2(8.0, 0.0), dial.min] {
            frames.click(&mut app, size, at + vec2(1.0, 1.0));
            assert!(app.page == Page::Desk && app.session.config.dsp == before);
        }
        for (from, to) in [(100.0, 50.0), (50.0, 75.0)] {
            frames.drag(&mut app, size, &around(dial, from, to));
            let amount = app.session.config.dsp.denoise.amount;
            assert!((amount - to).abs() <= 1.0, "{size:?}: {to} → {amount}");
            let rest = DspSettings {
                denoise: before.denoise,
                ..app.session.config.dsp.clone()
            };
            assert!(rest == before && app.page == Page::Desk, "{size:?}");
            let drawn = texts(&frames.settle(&mut app, size));
            let number = format!("{amount:.0} %");
            assert!(drawn.iter().any(|t| t.text == number), "{number}");
            assert!(drawn.iter().any(|t| t.text == "*"), "profile có dấu *");
        }
        // Kéo lố qua cuối cung, vòng hết vùng chết sang phía 0: vẫn đứng ở 100.
        frames.drag(&mut app, size, &around(dial, 75.0, 145.0));
        assert_eq!(app.session.config.dsp.denoise.amount, 100.0);
        for expected in [75.0, 50.0, 100.0] {
            frames.tap(&mut app, size, Key::Z, Modifiers::CTRL);
            let amount = app.session.config.dsp.denoise.amount;
            assert!((amount - expected).abs() <= 1.0, "{expected}: {amount}");
        }
        assert!(app.session.config.dsp == before);

        // Trang Giảm tiếng ồn dùng đúng số đó, và đổi ở trang thì núm theo.
        frames.drag(&mut app, size, &around(dial, 100.0, 60.0));
        let amount = app.session.config.dsp.denoise.amount;
        frames.press_title(&mut app, size, Page::Noise.title());
        assert_eq!(app.page, Page::Noise);
        let drawn = texts(&frames.settle(&mut app, size));
        let number = format!("{amount:.0}");
        assert!(
            drawn.iter().any(|t| t.text.starts_with(&number)),
            "{number}"
        );
        app.session.config.dsp.denoise.amount = 35.0;
        app.open_page(Page::Desk);
        assert_eq!(frames.slider(&mut app, size, label).1, 35.0);

        // RNNoise tắt: núm khóa và nói vì sao.
        app.session.config.dsp.denoise.enabled = false;
        frames.drag(&mut app, size, &around(dial, 35.0, 80.0));
        assert_eq!(app.session.config.dsp.denoise.amount, 35.0);
        assert!(
            app.toast
                .take()
                .unwrap()
                .text
                .to_string()
                .contains("is off")
        );
    }
}

/// Kéo từng cần: đúng band của nó, đúng theo con trỏ, không đụng cần bên cạnh, không mở trang, kể cả ở cửa sổ hẹp.
#[test]
fn every_fader_moves_only_its_own_band() {
    use super::controls::{FADERS, strips};
    for size in DESK_SIZES {
        let dir = TempDir::new("desk-faders");
        let mut frames = Frames::new();
        let mut app = live_app(&mut frames, Lang::En, &dir);
        app.session.config.dsp.eq.select(EqPreset::Podcast);
        app.session.poll(false);
        let start = app.session.config.dsp.clone();
        let simple = start.eq.bands();
        let mut moves = 0;
        for (i, (freq, _)) in FADERS.iter().enumerate() {
            let label = format!("EQ {freq:.0} Hz");
            let (area, old) = frames.slider(&mut app, size, &label);
            assert!(area.width() >= 30.0, "{size:?}: {area:?}");
            let before = strips(&app.session.config.dsp.eq.bands());
            // Kéo thẳng hai nấc rồi tạt hẳn sang cần bên cạnh.
            let direction = if i % 2 == 0 { -1.0 } else { 1.0 };
            let from = area.center();
            let to = from + vec2(area.width() * 1.5, 14.0 * direction);
            frames.drag(&mut app, size, &[from, from.lerp(to, 0.5), to]);
            moves += 1;
            let now = strips(&app.session.config.dsp.eq.bands());
            let (_, new) = frames.slider(&mut app, size, &label);
            assert!(
                (new - old) * direction < -0.5,
                "{size:?} {freq}: {old} → {new}"
            );
            assert_eq!(new, (now[i].db * 10.0).round() / 10.0);
            for other in (0..FADERS.len()).filter(|o| *o != i) {
                assert_eq!(now[other].db, before[other].db, "{size:?} {freq}");
            }
            assert_eq!(app.page, Page::Desk, "{size:?} {freq}");
        }
        let eq = app.session.config.dsp.eq;
        assert!(eq.preset == EqPreset::Custom && eq.tone == start.eq.tone);
        let drawn = texts(&frames.settle(&mut app, size));
        let has = |text: &str| drawn.iter().any(|t| t.text == text);
        assert!(has("Preset: Custom") && !drawn.iter().any(|t| t.text.contains("Podcast")));
        check_desk(&mut frames, &mut app, size, "sau khi kéo");

        // Bấm đúp: riêng band đó về 0, các band khác giữ nguyên.
        let before = strips(&app.session.config.dsp.eq.bands());
        let (area, _) = frames.slider(&mut app, size, "EQ 1000 Hz");
        for _ in 0..2 {
            frames.click(&mut app, size, area.center());
        }
        frames.frame(&mut app, size, Vec::new());
        moves += 1;
        let now = strips(&app.session.config.dsp.eq.bands());
        for i in 0..FADERS.len() {
            let wanted = if i == 4 { 0.0 } else { before[i].db };
            assert_eq!(now[i].db, wanted, "{size:?} {i}");
        }

        // Mỗi lần là đúng một bước hoàn tác, và về tới preset ban đầu.
        for _ in 0..moves {
            assert!(app.session.config.dsp != start);
            app.undo();
        }
        assert!(app.session.config.dsp == start, "{size:?}");
        assert!(app.session.config.dsp.eq.bands() == simple);

        // EQ đang tắt: vẫn chỉnh được như trên trang EQ, không tự bật, và nói là chưa nghe thấy.
        app.session.config.dsp.eq.enabled = false;
        frames.drag(&mut app, size, &[area.center(), area.min + vec2(9.0, 4.0)]);
        let eq = app.session.config.dsp.eq;
        assert!(!eq.enabled && eq.preset == EqPreset::Custom, "{size:?}");
        let drawn = texts(&frames.settle(&mut app, size));
        assert!(drawn.iter().any(|t| t.text == "off, not heard yet"));
        check_desk(&mut frames, &mut app, size, "EQ tắt");
    }
}

/// Số ở bàn và ở bảng PEQ là một: kéo ba cần rồi mở trang EQ, và sửa ở trang EQ thì cần theo.
#[test]
fn the_desk_and_the_eq_page_show_the_same_bands() {
    let size = WINDOW_SIZE;
    let dir = TempDir::new("desk-eq-page");
    let mut frames = Frames::new();
    let mut app = live_app(&mut frames, Lang::En, &dir);
    app.session.config.advanced_eq = true;
    app.session.config.dsp.eq.select(EqPreset::Custom);
    for (freq, move_by) in [(125.0, -20.0), (1000.0, 25.0), (8000.0, -31.0)] {
        let (area, _) = frames.slider(&mut app, size, &format!("EQ {freq:.0} Hz"));
        let at = area.center();
        frames.drag(&mut app, size, &[at, at + vec2(0.0, move_by)]);
    }
    let bands = app.session.config.dsp.eq.bands();
    let changed: Vec<usize> = (0..10).filter(|i| bands[*i].gain_db != 0.0).collect();
    assert_eq!(changed, [1, 4, 8], "160 Hz, 1250 Hz, 9 kHz");
    frames.press_title(&mut app, size, "EQ");
    assert_eq!(app.page, Page::Eq);
    // Cửa sổ cao để cả mười cột đều được vẽ trọn.
    let drawn = texts(&frames.settle(&mut app, [size[0], 1800.0]));
    for i in changed {
        let number = format!("{:.1}", bands[i].gain_db);
        let shown: Vec<&str> = drawn.iter().map(|t| t.text.as_str()).collect();
        assert!(shown.contains(&number.as_str()), "{number}: {shown:?}");
    }
    let mut bands = bands;
    bands[6].gain_db = 11.5;
    app.session.config.dsp.eq.edit_bands(bands);
    app.open_page(Page::Desk);
    assert_eq!(frames.slider(&mut app, size, "EQ 4000 Hz").1, 11.5);
}

/// Mười cột của PEQ hiện đủ mọi nút ở mọi bề ngang, với chữ dài nhất và số dài nhất: không bị cắt, rút gọn, xuống dòng hay đè
/// lên nhau. Các cột cao bằng nhau, xếp đúng thứ tự, thành một hàng khi đủ rộng và hai dãy năm cột khi hẹp.
#[test]
fn ten_band_columns_fit_at_every_width() {
    // Lề trang, lề thẻ và viền thẻ ở hai bên.
    let least = eq::ONE_ROW + 2.0 * (18.0 + 16.0 + 1.0);
    for lang in LANGS {
        for (width, rows) in [
            (640.0, 2),
            (760.0, 2),
            (899.0, 2),
            (961.0, 2),
            (least - 1.0, 2),
            (least, 1),
            (1120.0, 1),
            (1920.0, 1),
        ] {
            for kind in [BandKind::HighShelf, BandKind::HighPass] {
                let size = [width, 1700.0];
                let what = format!("{lang:?} {width} {}", kind.label());
                let mut frames = Frames::new();
                let mut app = app(&frames.ctx, lang);
                app.open_page(Page::Eq);
                app.session.config.advanced_eq = true;
                let band = Band {
                    enabled: true,
                    kind,
                    freq: 20_000.0,
                    gain_db: -18.0,
                    q: 10.0,
                };
                app.session.config.dsp.eq.edit_bands([band; 10]);
                let sliders = frames.sliders(&mut app, size);
                let fader = |n| sliders.iter().find(|s| s.0 == gain_label(n)).unwrap().1;
                let faders: Vec<Rect> = (1..=10).map(fader).collect();
                let mut drawn = texts(&frames.settle(&mut app, size));
                check_controls(&frames.ctx, size, &what);
                // Cả mười điểm trên biểu đồ nằm chồng ở 20 kHz; chỉ xét phần cột.
                drawn.retain(|t| t.rect.top() > faders[0].top() - 40.0);
                check_texts(&drawn, size, &what);
                let all = |text: &str| -> Vec<Rect> {
                    let same = drawn.iter().filter(|t| t.text == text);
                    same.map(|t| t.rect).collect()
                };
                let (kinds, gains) = (all(kind.label()), all("-18.0"));
                assert_eq!((kinds.len(), gains.len()), (10, 10), "{what}");
                let line = kinds.iter().map(|r| r.height()).fold(0.0, f32::max);
                assert!(line < 20.0, "{what}: loại bị xuống dòng");
                let per_row = 10 / rows;
                for (i, fader) in faders.iter().enumerate() {
                    assert!(fader.height() > 100.0 && fader.width() > 60.0, "{what}");
                    let first = faders[i - i % per_row];
                    assert_eq!(fader.top(), first.top(), "{what}: cột {}", i + 1);
                    if i % per_row > 0 {
                        assert!(fader.left() > faders[i - 1].right(), "{what}");
                        assert_eq!(kinds[i].top(), kinds[i - 1].top(), "{what}");
                    } else if i > 0 {
                        assert!(fader.top() > gains[i - 1].bottom(), "{what}");
                    }
                }
            }
        }
    }
}

fn gain_label(n: usize) -> String {
    match i18n::lang() {
        Lang::Vi => format!("Band {n}: cần Gain"),
        Lang::En => format!("Band {n}: gain fader"),
    }
}

/// Cần Gain của từng cột chỉnh đúng band của nó theo bước 0,1 dB và dừng ở ±18 dB. Bàn, cột và biểu đồ cùng một số; mỗi lần
/// kéo là một bước hoàn tác, và tự lưu vào profile đang dùng như mọi chỉnh sửa khác.
#[test]
fn gain_columns_move_one_band_and_stay_in_sync() {
    let size = [WINDOW_SIZE[0], 1700.0];
    let dir = TempDir::new("eq-columns");
    let mut frames = Frames::new();
    let mut app = live_app(&mut frames, Lang::En, &dir);
    app.session.config.advanced_eq = true;
    app.session.config.dsp.eq.select(EqPreset::Warm);
    app.session.poll(false);
    app.open_page(Page::Eq);
    let start = app.session.config.dsp.clone();
    let bands = |app: &NineVoxApp| app.session.config.dsp.eq.bands();

    // Chạm nhẹ vào mọi cần: preset và gain lẻ của nó còn nguyên.
    for n in 1..=10 {
        let (area, shown) = frames.slider(&mut app, size, &gain_label(n));
        assert!((shown - bands(&app)[n - 1].gain_db).abs() < 0.001, "{n}");
        frames.click(&mut app, size, area.center());
        frames.settle(&mut app, size);
    }
    assert!(app.session.config.dsp == start);

    for n in 1..=10 {
        for (move_by, limit) in [(-25.0, None), (400.0, Some(-18.0)), (-400.0, Some(18.0))] {
            let before = bands(&app);
            let (area, _) = frames.slider(&mut app, size, &gain_label(n));
            let at = area.center();
            // Kéo lệch sang cột bên cạnh vẫn là band này.
            let path = [at, at + vec2(40.0, move_by / 2.0), at + vec2(90.0, move_by)];
            frames.drag(&mut app, size, &path);
            let after = bands(&app);
            let band = after[n - 1];
            assert_eq!(app.session.config.dsp.eq.preset, EqPreset::Custom);
            assert!(band.enabled, "{n}: kéo thì band được bật");
            match limit {
                Some(limit) => assert_eq!(band.gain_db, limit, "{n}"),
                None => assert!(band.gain_db > before[n - 1].gain_db + 3.0, "{n}"),
            }
            assert_eq!(band.gain_db, controls::tenths(band.gain_db));
            let same = Band {
                enabled: before[n - 1].enabled,
                gain_db: before[n - 1].gain_db,
                ..band
            };
            assert_eq!(same, before[n - 1], "{n}: loại, tần số và Q không đổi");
            for other in (0..10).filter(|i| *i != n - 1) {
                assert_eq!(after[other], before[other], "{n} -> {}", other + 1);
            }
            app.session.undo();
            assert_eq!(bands(&app), before, "{n}: một lần kéo là một bước");
        }
    }
    assert!(app.session.config.dsp == start);

    // Cột -> bàn.
    app.session.config.dsp.eq.edit_bands(FLAT_BANDS);
    let (area, _) = frames.slider(&mut app, size, &gain_label(7));
    let at = area.center();
    frames.drag(&mut app, size, &[at, at - vec2(0.0, 30.0)]);
    let gain = bands(&app)[6].gain_db;
    assert!(gain > 3.0);
    app.open_page(Page::Desk);
    assert_eq!(frames.slider(&mut app, WINDOW_SIZE, "EQ 4000 Hz").1, gain);
    // Bàn -> cột.
    let (area, _) = frames.slider(&mut app, WINDOW_SIZE, "EQ 4000 Hz");
    let at = area.center();
    frames.drag(&mut app, WINDOW_SIZE, &[at, at + vec2(0.0, 30.0)]);
    let gain = bands(&app)[6].gain_db;
    app.open_page(Page::Eq);
    assert_eq!(frames.slider(&mut app, size, &gain_label(7)).1, gain);
    // Biểu đồ -> cột: điểm số 7 nằm đúng mức của cột, kéo nó thì cột đi theo.
    let drawn = texts(&frames.settle(&mut app, size));
    let point = drawn.iter().find(|t| t.text == "7").unwrap().rect.center();
    frames.drag(&mut app, size, &[point, point - vec2(0.0, 45.0)]);
    let dragged = bands(&app)[6].gain_db;
    assert!(dragged > gain + 4.0, "{gain} -> {dragged}");
    assert_eq!(frames.slider(&mut app, size, &gain_label(7)).1, dragged);

    // Bấm đúp về 0 dB, mũi tên đổi 0,1 dB, bánh xe chỉ cuộn trang.
    let (area, _) = frames.slider(&mut app, size, &gain_label(7));
    frames.click(&mut app, size, area.center());
    frames.click(&mut app, size, area.center());
    assert_eq!(bands(&app)[6].gain_db, 0.0);
    for key in [Key::ArrowUp, Key::ArrowUp, Key::ArrowUp, Key::ArrowDown] {
        frames.tap(&mut app, size, key, Modifiers::NONE);
    }
    assert_eq!(bands(&app)[6].gain_db, 0.2);
    frames.wheel(&mut app, size, area.center(), 3.0);
    assert_eq!(bands(&app)[6].gain_db, 0.2);
}

/// Công tắc, nút đưa về mặc định và loại không có Gain vẫn như ở bảng cũ.
#[test]
fn band_columns_keep_the_switch_the_reset_and_the_gainless_kinds() {
    let size = [WINDOW_SIZE[0], 1700.0];
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::En);
    app.session.config.advanced_eq = true;
    app.open_page(Page::Eq);
    let mut wanted = FLAT_BANDS;
    wanted[3] = Band {
        enabled: true,
        kind: BandKind::HighPass,
        freq: 120.0,
        gain_db: 4.0,
        q: 2.0,
    };
    app.session.config.dsp.eq.edit_bands(wanted);
    let bands = |app: &NineVoxApp| app.session.config.dsp.eq.bands();

    let (area, shown) = frames.slider(&mut app, size, &gain_label(4));
    assert_eq!(shown, 0.0, "loại này không có Gain");
    let at = area.center();
    frames.drag(&mut app, size, &[at, at - vec2(0.0, 40.0)]);
    assert_eq!(bands(&app), wanted, "cần bị khóa");

    // Công tắc nằm ngay trên cần, sát mép phải của cột.
    let switch = area.right_top() + vec2(-19.0, -18.0);
    frames.click(&mut app, size, switch);
    wanted[3].enabled = false;
    assert_eq!(bands(&app), wanted);
    frames.click(&mut app, size, switch);
    wanted[3].enabled = true;
    assert_eq!(bands(&app), wanted);

    // Nút đưa về mặc định ở cuối cột, dưới ô Q.
    let drawn = texts(&frames.settle(&mut app, size));
    let q = drawn.iter().find(|t| t.text == "2.00").unwrap().rect;
    assert!(area.x_range().contains(q.center().x), "đúng cột");
    frames.click(
        &mut app,
        size,
        Pos2::new(area.center().x, q.bottom() + 24.0),
    );
    assert_eq!(bands(&app), FLAT_BANDS);

    // Danh sách loại của cột 6 chỉ đổi band 6.
    let (area, _) = frames.slider(&mut app, size, &gain_label(6));
    let drawn = texts(&frames.settle(&mut app, size));
    let here = |t: &&Drawn| t.text == "Peaking" && area.x_range().contains(t.rect.center().x);
    let at = drawn.iter().find(here).unwrap().rect.center();
    frames.click(&mut app, size, at);
    let drawn = texts(&frames.settle(&mut app, size));
    let item = drawn.iter().find(|t| t.text == "Low-pass").unwrap().rect;
    frames.click(&mut app, size, item.center());
    let mut wanted = FLAT_BANDS;
    wanted[5].kind = BandKind::LowPass;
    assert_eq!(bands(&app), wanted);
}

/// Lăn chuột và phím mũi tên đổi từng bước nhỏ; cả loạt là một bước hoàn tác. Ctrl+Z vẫn chạy khi núm đang giữ focus, và tự lưu
/// chỉ sau khi đã ngừng tay.
#[test]
fn wheel_and_arrow_keys_fine_tune_in_one_undo_step() {
    let size = WINDOW_SIZE;
    let dir = TempDir::new("desk-nudge");
    let mut frames = Frames::new();
    let mut app = live_app(&mut frames, Lang::En, &dir);
    app.session.config.dsp.denoise.amount = 60.0;
    app.session.poll(false);
    let start = app.session.config.dsp.clone();
    let (dial, _) = frames.slider(&mut app, size, "RNNoise amount");
    let (fader, _) = frames.slider(&mut app, size, "EQ 250 Hz");
    let pause = || std::thread::sleep(Duration::from_millis(520));

    for lines in [1.0, 1.0, -4.0, 0.5, 0.25, 0.25] {
        frames.wheel(&mut app, size, dial.center(), lines);
    }
    assert_eq!(app.session.config.dsp.denoise.amount, 58.0);
    // Chưa ngừng tay mà đã Ctrl+Z: quay về trước cả loạt.
    frames.tap(&mut app, size, Key::Z, Modifiers::CTRL);
    assert!(app.session.config.dsp == start);

    frames.wheel(&mut app, size, fader.center(), 3.0);
    frames.wheel(&mut app, size, fader.center(), -1.0);
    let band = |app: &NineVoxApp| app.session.config.dsp.eq.bands()[1].gain_db;
    assert_eq!(band(&app), 1.0);
    // Bấm vào cần để nó giữ focus, rồi tinh chỉnh bằng phím. Lên xuống chỉnh cần này, trái phải sang cần bên cạnh.
    frames.click(&mut app, size, fader.center());
    for key in [Key::ArrowUp, Key::ArrowUp, Key::ArrowDown, Key::ArrowUp] {
        frames.tap(&mut app, size, key, Modifiers::NONE);
    }
    assert!((band(&app) - 1.2).abs() < 0.01, "{}", band(&app));
    pause();
    frames.frame(&mut app, size, Vec::new());
    assert!(app.session.config.dsp != start);
    frames.tap(&mut app, size, Key::Z, Modifiers::CTRL);
    assert_eq!(
        band(&app),
        1.0,
        "phím mũi tên là một bước, sau khi lăn chuột"
    );
    frames.tap(&mut app, size, Key::Z, Modifiers::CTRL);
    assert!(app.session.config.dsp == start);

    let (area, amount) = frames.slider(&mut app, size, "RNNoise amount");
    frames.click(&mut app, size, area.center());
    for key in [Key::ArrowRight, Key::ArrowUp, Key::ArrowLeft, Key::ArrowUp] {
        frames.tap(&mut app, size, key, Modifiers::NONE);
    }
    assert_eq!(app.session.config.dsp.denoise.amount, amount + 2.0);
    let saved = || std::fs::read_to_string(dir.0.join("config.json")).unwrap_or_default();
    assert!(!saved().contains("\"amount\": 62.0"), "chưa ngừng tay");
    for _ in 0..2 {
        pause();
        frames.frame(&mut app, size, Vec::new());
    }
    assert!(saved().contains("\"amount\": 62.0"), "{}", saved());
}

/// Cỡ cửa sổ người dùng hay gặp: nhỏ nhất, mặc định, phóng to.
const DESK_SIZES: [[f32; 2]; 5] = [
    NARROW,
    [899.0, 700.0],
    [1500.0, 520.0],
    WINDOW_SIZE,
    [1920.0, 1080.0],
];

/// App mở ra ở bàn. Bấm món nào thì tới đúng trang của món đó, rồi "Về bàn" đưa trở lại, ở mọi cỡ cửa sổ.
#[test]
fn every_item_opens_its_page_and_the_way_back_is_there() {
    for lang in LANGS {
        for size in DESK_SIZES {
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            assert_eq!(app.page, Page::Desk, "bàn là màn hình chính");
            let before = app.session.config.clone();
            let back = if lang == Lang::Vi {
                "Về bàn"
            } else {
                "Back to desk"
            };
            let others = Page::IN_HEADER.into_iter().chain([Page::Diagnostics]);
            for page in Page::ON_DESK.into_iter().chain(others) {
                frames.settle(&mut app, size);
                let title = page.title();
                // Trên bàn chỉ nhãn của món là chắc chắn mở trang; giữa món có thể là nút, núm hay cần gạt.
                if Page::ON_DESK.contains(&page) {
                    frames.press_title(&mut app, size, title);
                } else {
                    frames.press_item(&mut app, size, title);
                }
                assert_eq!(app.page, page, "{lang:?} {size:?} {title}");
                frames.press_item(&mut app, size, back);
                assert_eq!(app.page, Page::Desk, "{lang:?} {size:?} {title}");
            }
            // Từ trang này sang thẳng món khác, không phải về bàn trước.
            app.open_page(Page::Voice);
            frames.press_item(&mut app, size, Page::Noise.title());
            assert_eq!(app.page, Page::Noise);
            assert!(app.session.config == before && !app.session.can_undo());
        }
    }
}

/// Nghe thử ở trên, dưới nó A/B và Mute liền nhau ở đúng giữa; Profile ở góc trái, Chẩn đoán ở góc phải: trang nào, cỡ nào
/// cũng vậy, và không nút nào chạm nút nào.
#[test]
fn the_front_keys_stay_where_the_hand_expects_them() {
    for lang in LANGS {
        for size in [
            &DESK_SIZES[..],
            &[[700.0, 600.0], [760.0, 640.0], [761.0, 700.0]],
        ]
        .concat()
        {
            for page in Page::ALL {
                let mut frames = Frames::new();
                let mut app = app(&frames.ctx, lang);
                app.open_page(page);
                let what = format!("{lang:?} {size:?} {page:?}");
                let items = frames.items(&mut app, size);
                let at = |label: &str| {
                    let found = items.iter().rfind(|i| i.label.starts_with(label));
                    found.unwrap_or_else(|| panic!("{what}: {label}")).rect
                };
                let listen = at(if lang == Lang::Vi {
                    "Nghe thử: "
                } else {
                    "Listen: "
                });
                let (mute, profile) = (at("Mute: "), at("Profile. "));
                // Trang Cài đặt cũng có nút mang tên này, nên lấy nút ở mép bàn.
                let diagnostics = items
                    .iter()
                    .filter(|i| i.label == Page::Diagnostics.title())
                    .map(|i| i.rect)
                    .find(|r| (r.center().y - mute.center().y).abs() < 1.0)
                    .expect(&what);
                let (a, b) = (at("A · "), at("B · "));
                let middle = size[0] / 2.0;
                let group = a.union(mute);
                assert!((group.center().x - middle).abs() < 2.6, "{what}: {group:?}");
                assert!((listen.center().x - middle).abs() < 0.6, "{what}");
                assert!(listen.bottom() < mute.top(), "{what}: Nghe thử ở trên Mute");
                assert!(mute.top() - listen.bottom() < 10.0, "{what}");
                for side in [a.union(b), profile, diagnostics, listen] {
                    assert!(side.area() < mute.area(), "{what}: Mute phải lớn nhất");
                }
                for side in [a.union(b), profile, diagnostics] {
                    assert!((side.center().y - mute.center().y).abs() < 1.0, "{what}");
                }
                assert!(a.right() < b.left(), "{what}: A rồi tới B");
                assert!((5.0..14.0).contains(&(mute.left() - b.right())), "{what}");
                assert!((8.0..20.0).contains(&profile.left()), "{what}");
                let right = size[0] - diagnostics.right();
                assert!((8.0..20.0).contains(&right), "{what}");
                assert!(
                    (profile.width() - diagnostics.width()).abs() < 0.6,
                    "{what}"
                );
                assert!(profile.width() > 110.0, "{what}");
                assert!(profile.right() + 5.0 < a.left(), "{what}");
                assert!(mute.right() + 5.0 < diagnostics.left(), "{what}");
                assert!(mute.bottom() <= size[1] - 4.0, "{what}");
            }
        }
    }
}

/// Start/Stop nằm ở đáy màn hình của bàn, có hàng riêng nên không chạm hay che chữ nào, và bấm nó không mở trang Tổng
/// quan. Trang con che mất bàn nên có nút riêng; lúc nào cũng chỉ có một nút.
#[test]
fn start_sits_at_the_bottom_of_the_monitor() {
    for lang in LANGS {
        for size in DESK_SIZES {
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, lang);
            for (fake, missing, name) in [
                (None, false, "Start"),
                (None, true, "Start"),
                (Some(running("Mic")), false, "Stop"),
                (Some((Status::Starting, Stats::default())), false, "Stop"),
            ] {
                let what = format!("{lang:?} {size:?} {name} thiếu={missing}");
                app.session.fake = fake;
                app.session.config.input = device("mic", LONG).filter(|_| !missing);
                app.open_page(Page::Desk);
                let monitor = frames.item(&mut app, size, Page::Overview.title()).rect;
                let button = frames.item(&mut app, size, name).rect;
                assert!(monitor.shrink(8.0).contains_rect(button), "{what}");
                assert!(
                    (button.center().x - monitor.center().x).abs() < 0.6,
                    "{what}"
                );
                assert!(button.width() >= 104.0 && button.height() >= 26.0, "{what}");
                let output = frames.settle(&mut app, size);
                check_fit(&output, size, &what);
                for t in texts(&output).iter().filter(|t| t.text != name) {
                    assert!(!t.rect.intersects(button), "{what}: đè lên {:?}", t.text);
                    // Tooltip hiện ngay dưới nút, nên ở đó không được có gì khác của màn hình.
                    let below = monitor.contains_rect(t.rect) && t.rect.top() >= button.bottom();
                    assert!(!below, "{what}: {:?} nằm dưới nút", t.text);
                }
                // Cả khung của từng khâu trên sơ đồ và hai thanh mức cũng không bị chạm.
                for s in &output.shapes {
                    if let Shape::Rect(r) = &s.shape
                        && monitor.contains_rect(r.rect)
                        && r.rect.height() < 32.0
                        && !button.contains_rect(r.rect)
                    {
                        assert!(!r.rect.intersects(button), "{what}: {:?}", r.rect);
                    }
                }
                if missing {
                    frames.press_item(&mut app, size, name);
                    assert!(!app.session.is_active(), "{what}");
                }
                if name == "Stop" {
                    frames.press_item(&mut app, size, name);
                }
                assert_eq!(app.page, Page::Desk, "{what}: không mở Tổng quan");
                for page in Page::ALL {
                    app.open_page(page);
                    let items = frames.items(&mut app, size);
                    let count = items.iter().filter(|i| i.label == name).count();
                    assert_eq!(count, 1, "{what} {page:?}");
                }
            }
        }
    }
}

/// Bấm thật từng nút ở mép bàn và trên header, ở bàn và ở một trang con: trạng thái trong phiên đổi đúng, chữ và trạng
/// thái "đang bấm" đổi theo.
#[test]
fn the_front_keys_do_what_they_say() {
    for page in [Page::Desk, Page::Eq] {
        for size in [NARROW, WINDOW_SIZE] {
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, Lang::En);
            app.session.config.monitor.device = device("headphones", "Headphones");
            app.session.fake = Some(running("Mic"));
            app.open_page(page);

            frames.press_item(&mut app, size, "Listen");
            assert!(app.session.monitor().is_on());
            assert!(frames.item(&mut app, size, "Stop listening").pressed);
            frames.press_item(&mut app, size, "Mute");
            assert!(app.session.config.muted);
            let muted = frames.item(&mut app, size, "Muted");
            assert!(muted.pressed && muted.label.contains("click to unmute"));
            let drawn = texts(&frames.settle(&mut app, size));
            let warned = |t: &Drawn| t.text == "Discord is muted, only you hear this";
            assert!(drawn.iter().any(warned));
            frames.press_item(&mut app, size, "Stop listening");
            assert!(!app.session.monitor().is_on() && app.session.config.muted);
            frames.press_item(&mut app, size, "Muted");
            assert!(!app.session.config.muted);
            assert!(!frames.item(&mut app, size, "Mute").pressed);

            for (press, other, bypass) in [("A · ", "B · ", true), ("B · ", "A · ", false)] {
                frames.press_item(&mut app, size, press);
                assert_eq!(app.session.config.bypass, bypass);
                assert!(frames.item(&mut app, size, press).pressed);
                assert!(!frames.item(&mut app, size, other).pressed);
            }

            // Nút Profile mở danh sách; chọn tên thì áp dụng, dòng cuối mở trang Profile.
            let names: Vec<String> = app
                .session
                .config
                .profiles
                .iter()
                .map(|p| p.name.clone())
                .collect();
            for (i, name) in names.iter().enumerate() {
                frames.press_item(&mut app, size, "Profile. ");
                frames.press_item(&mut app, size, name);
                let id = app.session.config.profiles[i].id;
                assert_eq!(app.session.config.active_profile, Some(id), "{name}");
                let shown = frames.item(&mut app, size, "Profile. ").label;
                assert!(shown.contains(name.as_str()), "{shown}");
            }
            // Vòng lặp chính ghi nhận thay đổi thành một bước hoàn tác, rồi nút Undo đưa về như trước.
            app.session.poll(false);
            let before = app.session.config.dsp.clone();
            app.session.config.dsp.input_gain_db = 7.0;
            app.session.poll(false);
            assert!(app.session.can_undo());
            assert!(app.toast.is_some(), "còn thông báo của lần đổi profile");
            frames.press_item(&mut app, size, "Undo the last");
            assert!(app.session.config.dsp == before && app.toast.is_none());
            frames.press_item(&mut app, size, "Profile. ");
            frames.press_item(&mut app, size, "Manage profiles");
            assert_eq!(app.page, Page::Profiles);

            // Stop trên đường tiếng giả: phiên giả vẫn báo đang chạy, nên chỉ xem nút có ở đó và còn bấm được.
            assert!(frames.item(&mut app, size, "Stop").rect.width() > 80.0);
            app.session.fake = None;
            assert!(frames.item(&mut app, size, "Start").rect.width() > 80.0);
        }
    }
}

/// Tab đi hết mọi món và mọi nút trên bàn; Enter hoặc Space bấm được món đang giữ focus.
#[test]
fn the_desk_works_from_the_keyboard() {
    let tap = |key: Key| {
        [true, false].map(|pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        })
    };
    let mut frames = Frames::new();
    let mut app = app(&frames.ctx, Lang::En);
    app.session.fake = Some(running("Mic"));
    let wanted = [
        "Overview",
        "Turn voice changer",
        "Voice changer",
        "EQ",
        "Noise reduction",
        "Listen",
        "A · ",
        "B · ",
        "Mute",
        "Profile. ",
        "Devices",
        "Profiles",
        "Settings",
        "Diagnostics",
        "Stop",
    ];
    let mut reached = Vec::new();
    for _ in 0..wanted.len() + 14 {
        frames.frame(&mut app, WINDOW_SIZE, tap(Key::Tab).to_vec());
        let items = frames.items(&mut app, WINDOW_SIZE);
        reached.extend(items.into_iter().filter(|i| i.focused).map(|i| i.label));
    }
    for label in wanted {
        assert!(
            reached.iter().any(|r| r.starts_with(label)),
            "{label}: {reached:?}"
        );
    }
    for (label, key) in [("Mute", Key::Space), ("EQ", Key::Enter)] {
        for _ in 0..wanted.len() + 14 {
            if frames.item(&mut app, WINDOW_SIZE, label).focused {
                break;
            }
            frames.frame(&mut app, WINDOW_SIZE, tap(Key::Tab).to_vec());
        }
        frames.frame(&mut app, WINDOW_SIZE, tap(key).to_vec());
    }
    assert!(app.session.config.muted, "Space trên Mute");
    assert_eq!(app.page, Page::Eq, "Enter trên mixer");
}

/// Tên profile dài bị rút gọn, còn dấu `*` thì không, và tooltip cùng trình đọc màn hình có tên đủ.
#[test]
fn an_edited_profile_always_shows_its_star() {
    for size in DESK_SIZES {
        let mut frames = Frames::new();
        let mut app = app(&frames.ctx, Lang::Vi);
        let profile = &mut app.session.config.profiles[1];
        profile.name = "Phòng khách buổi tối, micro để xa".into();
        let (id, name) = (profile.id, profile.name.clone());
        app.session.apply_profile(id).unwrap();
        for edited in [false, true] {
            if edited {
                app.session.config.dsp.input_gain_db += 3.0;
            }
            let key = frames.item(&mut app, size, "Profile. ");
            assert!(key.label.contains(&name), "{}", key.label);
            assert_eq!(key.label.contains("đã sửa"), edited);
            let drawn = texts(&frames.settle(&mut app, size));
            let star = drawn.iter().find(|t| t.text == "*");
            assert_eq!(star.is_some(), edited, "{size:?}");
            assert!(
                star.is_none_or(|s| key.rect.contains_rect(s.rect)),
                "{size:?}"
            );
        }
    }
}

/// Mic chỉ nói "đang chạy" khi chính giọng đó đang được gửi đi. Mọi chữ của một món nằm gọn trong món đó.
#[test]
fn the_microphone_never_claims_an_ai_voice_that_is_not_there() {
    use crate::ai::{engine::Info, host::*, model::PluginFile};
    let survey = |ok: bool| {
        std::sync::Arc::new(Survey {
            plugin: if ok {
                Ok(PluginFile {
                    path: "Beatrice.vst3".into(),
                    bytes: 1,
                })
            } else {
                Err(Problem::EngineNotChosen)
            },
            model: Ok(ModelInfo {
                path: "model.toml".into(),
                name: "JVS".into(),
                version: "2.0.0-rc.0".into(),
                voices: Vec::new(),
                bytes: 1,
            }),
            sidecar: Some(1),
        })
    };
    let info = |real| {
        Some(Info {
            name: "engine".into(),
            real,
            latency: 0,
            latency_reported: false,
        })
    };
    // Trạng thái, có đủ file, engine, tiếng AI có đang ra không, và câu phải hiện ở B.
    let cases = [
        (AiState::Ready, true, info(true), true, "running"),
        (AiState::Ready, true, info(true), false, "ready"),
        (
            AiState::Ready,
            true,
            info(false),
            true,
            "AI engine not connected",
        ),
        (AiState::Loading, true, None, false, "loading"),
        (
            AiState::Fallback(Problem::Crashed),
            true,
            info(true),
            false,
            "fallback: ",
        ),
        (
            AiState::Failed(Problem::NoSound),
            true,
            info(true),
            false,
            "error, stopped trying",
        ),
        (AiState::Off, false, None, false, "not set up"),
        (
            AiState::NotConfigured(Problem::ModelFolderMissing),
            true,
            None,
            false,
            "files missing or broken",
        ),
    ];
    for size in DESK_SIZES {
        for (state, ok, info, heard, expected) in cases.clone() {
            for bypass in [false, true] {
                let mut frames = Frames::new();
                let mut app = app(&frames.ctx, Lang::En);
                app.session.fake = Some(running(LONG));
                app.session.config.bypass = bypass;
                let voice = &mut app.session.config.dsp.voice;
                voice.choose(VoiceKind::Ai);
                voice.set_on(true);
                let controls = app.session.controls();
                controls.ai.open().unwrap();
                controls.ai.heard.store(heard, Relaxed);
                app.session.fake_ai = Some(AiView {
                    state,
                    survey: survey(ok),
                    info: info.clone(),
                    usage: Usage::default(),
                    pid: None,
                    failures: 0,
                });
                let what = format!("{size:?} {state:?} heard={heard} A={bypass}");
                let mic = frames.item(&mut app, size, "Voice changer").label;
                assert!(mic.contains("Female voice · AI"), "{what}: {mic}");
                let sounding = expected == "running" && !bypass;
                assert_eq!(mic.contains("running"), sounding, "{what}: {mic}");
                if bypass && matches!(expected, "running" | "ready") {
                    assert!(mic.contains("sending your voice (A)"), "{what}: {mic}");
                } else {
                    assert!(mic.contains(expected), "{what}: {mic}");
                }
                check_desk(&mut frames, &mut app, size, &what);
            }
        }
    }
}

/// Mọi chữ thuộc về món nào thì nằm gọn trong món đó.
fn check_desk(frames: &mut Frames, app: &mut NineVoxApp, size: [f32; 2], what: &str) {
    let items = frames.items(app, size);
    let output = frames.settle(app, size);
    check_fit(&output, size, what);
    let drawn = texts(&output);
    for page in Page::ON_DESK {
        let item = items
            .iter()
            .find(|i| i.label.starts_with(&format!("{}. ", page.title())))
            .unwrap();
        let inside = drawn.iter().filter(|t| item.rect.contains(t.rect.center()));
        let inside: Vec<&Drawn> = inside.collect();
        assert!(inside.len() >= 2, "{what}: {page:?} trống");
        for t in inside {
            let room = item.rect.shrink(2.0);
            assert!(
                room.contains_rect(t.rect),
                "{what}: {:?} tràn khỏi {page:?}",
                t.text
            );
        }
    }
}

/// Màn hình nói đúng trạng thái: dừng thì không có số đo, chạy thì có, Mute và A đều thấy ngay.
#[test]
fn the_monitor_shows_only_what_is_real() {
    for size in DESK_SIZES {
        let mut frames = Frames::new();
        let mut app = app(&frames.ctx, Lang::En);
        let mut shown = |app: &mut NineVoxApp, what: &str| {
            check_desk(&mut frames, app, size, what);
            let drawn = texts(&frames.settle(app, size));
            move |text: &str| drawn.iter().any(|t| t.text.contains(text))
        };
        let has = shown(&mut app, "dừng");
        // Bàn nhỏ nhất không có chỗ cho dòng nhắc; nút Start ngay đó đã nói đủ.
        assert!(has("Start") && has("not running"));
        assert_eq!(has("Press Start to run the audio"), size != NARROW);
        assert!(!has("DSP load") && !has(" ms"));
        for step in ["Mic", "Noise", "Voice", "EQ", "CABLE Output"] {
            assert!(has(step), "{size:?}: {step}");
        }
        app.session.config.input = None;
        assert!(shown(&mut app, "thiếu micro")("Open Devices to choose"));
        app.session.config.input = device("mic", LONG);
        app.session.config.output = device("loa", "Speakers");
        assert!(!shown(&mut app, "ra loa")("CABLE Output"));
        app.session.config.output = device("cable", LONG);

        app.session.fake = Some(running("Mic"));
        app.session.meters.input_db = -23.0;
        app.session.meters.output_db = -17.0;
        let has = shown(&mut app, "đang chạy");
        assert!(has("Stop") && has("mic is live") && has("running"));
        assert!(has("Latency ~") && has("DSP load"), "{size:?}");
        app.session.config.muted = true;
        assert!(shown(&mut app, "mute")("mic muted"));
        app.session.config.muted = false;
        app.session.config.bypass = true;
        assert!(shown(&mut app, "gốc")("sending original (A)") || size == NARROW);
    }
}

const ZIP: &str = "NineVox-9.8.7-windows-x64.zip";
const ZIP_AT: &str =
    "https://github.com/Nanichoke/NineVox/releases/download/v9.8.7/NineVox-9.8.7-windows-x64.zip";

/// GitHub giả đang có bản 9.8.7 kèm file .sha256 đúng.
fn newer_online() -> std::sync::Arc<Fake> {
    let sums = format!("{ZIP}.sha256");
    let list = update_tests::answer("v9.8.7", &[(ZIP, 3), (&sums, 99)]);
    // SHA-256 của "abc".
    let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    Fake::with(&[
        (update_tests::LATEST, Ok(list)),
        (ZIP_AT, Ok(b"abc".to_vec())),
        (
            &format!("{ZIP_AT}.sha256"),
            Ok(format!("{sum}  {ZIP}").into_bytes()),
        ),
    ])
}

/// Những chữ đang hiện bằng màu lỗi.
fn in_red(output: &egui::FullOutput, ctx: &Context) -> Vec<String> {
    let error = pal(ctx).error;
    let red = |s: &egui::epaint::ClippedShape| {
        let Shape::Text(t) = &s.shape else {
            return None;
        };
        let colors = t.galley.job.sections.iter().map(|s| s.format.color);
        let mut colors = colors
            .chain([t.fallback_color])
            .chain(t.override_text_color);
        colors
            .any(|c| c == error)
            .then(|| t.galley.text().to_owned())
    };
    output.shapes.iter().filter_map(red).collect()
}

/// Không có thông báo nổi, lỗi hay cảnh báo nào của app.
fn stays_gentle(app: &NineVoxApp, what: &str) {
    assert!(
        app.toast.is_none() && app.session.last_error.is_none(),
        "{what}"
    );
    assert!(app.session.alerts().is_empty(), "{what}");
}

/// Mọi câu trả lời của GitHub đều hiện bằng một dòng nhẹ nhàng; chỉ bản mới mới có chấm ở nút Cài đặt.
#[test]
fn every_answer_about_updates_stays_gentle() {
    let current = update_tests::answer(&format!("v{}", env!("CARGO_PKG_VERSION")), &[]);
    let newer = update_tests::answer("v9.8.7", &[]);
    let lost = || Failure::Unreachable("mất mạng".into());
    for lang in LANGS {
        for (page, vi, en) in [
            (
                Ok(current.clone()),
                "Đã là bản mới nhất",
                "You have the latest version",
            ),
            (
                Ok(newer.clone()),
                "Có bản mới 9.8.7",
                "Version 9.8.7 is available",
            ),
            (
                Err(Failure::Status(404)),
                "Chưa có bản phát hành nào trên mạng",
                "No release has been published yet",
            ),
            (
                Err(Failure::Status(403)),
                "Chưa hỏi được GitHub",
                "Could not reach GitHub",
            ),
            (
                Err(lost()),
                "Chưa hỏi được GitHub",
                "Could not reach GitHub",
            ),
        ] {
            for size in [[NARROW[0], 2800.0], TALL] {
                let (expected, check) = if lang == Lang::Vi {
                    (vi, "Kiểm tra cập nhật")
                } else {
                    (en, "Check for update")
                };
                let what = format!("{lang:?} {size:?} {expected}");
                let dir = TempDir::new("cap-nhat-ui");
                let web = Fake::with(&[(update_tests::LATEST, page.clone())]);
                let mut frames = Frames::new();
                let mut app = app(&frames.ctx, lang);
                app.updates = update_tests::open(&dir, &web);
                app.open_page(Page::Settings);
                let output = frames.settle(&mut app, size);
                let has = |output: &egui::FullOutput, text: &str| {
                    texts(output).iter().any(|t| t.text.contains(text))
                };
                // Bản test không có tray nên trang này có sẵn một dòng đỏ nói về phím tắt.
                let red = in_red(&output, &frames.ctx);
                let version = format!("NineVox {}", env!("CARGO_PKG_VERSION"));
                assert!(has(&output, &version) && !has(&output, expected), "{what}");
                assert!(web.asked.lock().unwrap().is_empty(), "{what}: tự hỏi mạng");

                frames.press_item(&mut app, size, check);
                update_tests::settle(&mut app.updates);
                assert_eq!(web.asked.lock().unwrap().len(), 1, "{what}");
                let output = frames.settle(&mut app, size);
                assert!(has(&output, expected), "{what}");
                check_fit(&output, size, &what);
                check_controls(&frames.ctx, size, &what);
                stays_gentle(&app, &what);
                assert_eq!(in_red(&output, &frames.ctx), red, "{what}");

                let settings = frames.item(&mut app, size, Page::Settings.title());
                let news = page.as_ref().is_ok_and(|p| *p == newer);
                assert_eq!(settings.label.contains("9.8.7"), news, "{what}");
                // Chấm cũng phải thấy được trên bàn, ở góc nút Cài đặt và nằm trọn trong cửa sổ.
                app.open_page(Page::Desk);
                let settings = frames.item(&mut app, size, Page::Settings.title()).rect;
                let accent = pal(&frames.ctx).accent;
                let output = frames.settle(&mut app, size);
                let dots = output.shapes.iter().filter(|s| {
                    matches!(&s.shape, Shape::Circle(c) if c.fill == accent
                        && c.center.distance(settings.right_top()) < 12.0
                        && c.center.x + c.radius < size[0] && c.center.y - c.radius > 0.0)
                });
                assert_eq!(dots.count(), usize::from(news), "{what}");
            }
        }
    }
}

/// Bấm "Tải về…" chỉ mở hộp hỏi; chưa xác nhận thì không có yêu cầu nào đi ra. Xác nhận rồi mới tải và kiểm tra SHA-256.
#[test]
fn nothing_is_downloaded_before_the_confirmation() {
    for size in [[NARROW[0], 2800.0], TALL] {
        let (dir, web) = (TempDir::new("cap-nhat-tai"), newer_online());
        let mut frames = Frames::new();
        let mut app = app(&frames.ctx, Lang::En);
        app.updates = update_tests::open(&dir, &web);
        app.open_page(Page::Settings);
        frames.press_item(&mut app, size, "Check for update");
        update_tests::settle(&mut app.updates);
        let asked = || web.asked.lock().unwrap().len();
        for (answer, requests) in [("Cancel", 1), ("Download", 3)] {
            frames.press_item(&mut app, size, "Download…");
            assert!(matches!(app.dialog, Some(Dialog::DownloadUpdate)));
            assert_eq!(asked(), 1, "mới hỏi mà đã tải");
            let drawn = texts(&frames.settle(&mut app, size));
            for text in [
                "Download NineVox 9.8.7?",
                ZIP,
                "github.com/Nanichoke/NineVox",
            ] {
                assert!(drawn.iter().any(|t| t.text == text), "{text}");
            }
            let items = frames.items(&mut app, size);
            let button = items.iter().rfind(|i| i.label == answer).unwrap().rect;
            frames.click(&mut app, size, button.center());
            update_tests::settle(&mut app.updates);
            assert!(app.dialog.is_none());
            assert_eq!(asked(), requests, "{answer}");
        }
        let output = frames.settle(&mut app, size);
        let red = in_red(&output, &frames.ctx);
        check_fit(&output, size, "tải xong");
        check_controls(&frames.ctx, size, "tải xong");
        let done = format!("Downloaded {ZIP}; its SHA-256 matches");
        assert!(texts(&output).iter().any(|t| t.text == done));
        assert_eq!(
            std::fs::read(dir.0.join("updates").join(ZIP)).unwrap(),
            b"abc"
        );

        // File trên mạng bị đổi: báo bằng màu nhắc, không giữ lại gì.
        web.set(ZIP_AT, Ok(b"abd".to_vec()));
        app.updates.start_download();
        update_tests::settle(&mut app.updates);
        let output = frames.settle(&mut app, size);
        check_fit(&output, size, "sai mã");
        let wrong = "did not match its SHA-256";
        assert!(texts(&output).iter().any(|t| t.text.contains(wrong)));
        stays_gentle(&app, "sai mã");
        assert_eq!(in_red(&output, &frames.ctx), red, "sai mã");
    }
}

/// Thông báo nổi không được che Mute hay các nút cạnh nó: người dùng có thể cần tắt mic ngay lúc đó.
#[test]
fn a_toast_never_covers_the_front_keys() {
    for size in DESK_SIZES {
        for page in [Page::Desk, Page::Eq] {
            let mut frames = Frames::new();
            let mut app = app(&frames.ctx, Lang::En);
            app.open_page(page);
            let long = text!("Đã lưu {LONG} {LONG}", "Saved {LONG} {LONG}");
            app.toast(long, true);
            let items = frames.items(&mut app, size);
            let drawn = texts(&frames.settle(&mut app, size));
            let toast = drawn.iter().find(|t| t.text.starts_with("Saved")).unwrap();
            let toast = toast.rect.expand(14.0);
            for label in [
                "Listen: ",
                "A · ",
                "B · ",
                "Mute",
                "Profile. ",
                "Diagnostics",
            ] {
                let key = items.iter().find(|i| i.label.starts_with(label)).unwrap();
                assert!(
                    !toast.intersects(key.rect),
                    "{size:?} {page:?}: che {label:?}"
                );
            }
            frames.press_item(&mut app, size, "Mute");
            assert!(app.session.config.muted, "{size:?} {page:?}");
        }
    }
}
