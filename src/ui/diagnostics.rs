//! Trang Chẩn đoán và báo cáo dạng text.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::Ui;

use super::icons::Icon;
use super::monitor::{latency_text, state_label};
use super::widgets::{Look, button, card, columns, fact, hint};
use super::{NineVoxApp, ai};
use crate::audio::engine::{Status, StreamPath};
use crate::audio::stats::{FrameTime, SAMPLE_RATE, Stats, signed_whole};
use crate::config::{config_path, logs_dir, recordings_dir};
use crate::i18n::{t, text, tf};
use crate::platform::system;
use crate::session::{MonitorView, Session};

type Rows = Vec<(&'static str, String)>;

fn stream_rows(status: &Status) -> Rows {
    let mut rows = Rows::new();
    let state = t!("Trạng thái", "Status");
    match status {
        Status::Stopped => rows.push((state, t!("đã dừng", "stopped").into())),
        Status::Starting => {
            rows.push((state, t!("đang mở thiết bị", "opening devices").into()));
        }
        Status::Error(e) => rows.push((state, tf!("lỗi: {e}", "error: {e}"))),
        Status::Running {
            input,
            output,
            since,
            mode,
            stepped_back,
        } => {
            let s = since.elapsed().as_secs();
            let time = format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
            rows.push((state, tf!("đang chạy {time}", "running {time}")));
            let note = if *stepped_back {
                t!(", đã tự lùi", ", stepped back automatically")
            } else {
                ""
            };
            let mode = format!("{}{note}", mode.label());
            rows.push((t!("Mức độ trễ", "Latency mode"), mode));
            rows.push((t!("Stream vào", "Input stream"), input.describe()));
            rows.push((t!("Chi tiết vào", "Input details"), input.describe_timing()));
            rows.push((t!("Stream ra", "Output stream"), output.describe()));
            rows.push((
                t!("Chi tiết ra", "Output details"),
                output.describe_timing(),
            ));
            if let StreamPath::Default(Some(reason)) = &output.path {
                let why = t!("Dùng chu kỳ mặc định vì", "Default period because");
                rows.push((why, reason.to_string()));
            }
        }
    }
    rows
}

fn latency_rows(stats: &Stats) -> Rows {
    let ms = 1000.0 / SAMPLE_RATE as f32;
    let (fill, target) = (stats.fill.load(), stats.target.load(Relaxed) as f32);
    let (l, t) = (stats.latency(), stats.dsp_time.get());
    vec![
        (
            t!("Tổng ước tính", "Estimated total"),
            tf!(
                "{:.1} ms, chưa gồm VB-CABLE và ứng dụng nhận",
                "{:.1} ms, excluding VB-CABLE and the receiving app",
                l.total()
            ),
        ),
        (
            "NineVox/WASAPI",
            tf!(
                "{:.1} ms = micro {:.1} + buffer {:.1} + resampler {:.1} + hàng đợi ra {:.1}",
                "{:.1} ms = mic {:.1} + buffer {:.1} + resampler {:.1} + output queue {:.1}",
                l.transport(),
                l.capture_age,
                l.fill,
                l.resampler,
                l.render_queue
            ),
        ),
        (
            "DSP",
            tf!(
                "{:.1} ms = ghép khung {:.1} + RNNoise {:.1} + đổi giọng {:.1} + giọng AI {:.1} + limiter {:.1}",
                "{:.1} ms = framing {:.1} + RNNoise {:.1} + voice changer {:.1} + AI voice {:.1} + limiter {:.1}",
                l.dsp(),
                l.framing,
                l.rnnoise,
                l.voice,
                l.ai,
                l.limiter
            ),
        ),
        (
            t!("Thời gian DSP mỗi khung 10 ms", "DSP time per 10 ms frame"),
            tf!(
                "TB {:.0} µs, p50 {:.0}, p95 {:.0}, p99 {:.0}, lớn nhất {:.0}",
                "mean {:.0} µs, p50 {:.0}, p95 {:.0}, p99 {:.0}, max {:.0}",
                t.mean,
                t.p50,
                t.p95,
                t.p99,
                t.max
            ),
        ),
        (
            t!("Riêng phần đổi giọng", "Voice changer alone"),
            match stats.voice_time.get() {
                v if v == FrameTime::default() => t!("chưa chạy", "not used yet").into(),
                v => tf!(
                    "TB {:.0} µs, p99 {:.0} µs, lớn nhất {:.0} µs",
                    "mean {:.0} µs, p99 {:.0} µs, max {:.0} µs",
                    v.mean,
                    v.p99,
                    v.max
                ),
            },
        ),
        (
            "Buffer",
            tf!(
                "{fill:.0} mẫu ({:.1} ms), mục tiêu {:.0} ms",
                "{fill:.0} samples ({:.1} ms), target {:.0} ms",
                fill * ms,
                target * ms
            ),
        ),
        (
            t!("Bù drift", "Drift correction"),
            tf!(
                "{:+.0} ppm (lệch clock ~{:+.0} ppm)",
                "{:+.0} ppm (clock offset ~{:+.0} ppm)",
                stats.correction_ppm.load(),
                stats.drift_ppm.load()
            ),
        ),
    ]
}

fn counter_rows(stats: &Stats) -> Rows {
    let count = |v: &std::sync::atomic::AtomicU64| v.load(Relaxed).to_string();
    let ms = 1000.0 / SAMPLE_RATE as f32;
    let headroom = stats.min_headroom.get();
    vec![
        ("Underrun", count(&stats.underruns)),
        (t!("Đầu ra cạn", "Output starved"), count(&stats.device_dry)),
        ("Overrun", count(&stats.overruns)),
        (
            t!("Mẫu đã bỏ", "Dropped samples"),
            count(&stats.dropped_samples),
        ),
        (
            t!("Micro mất gói", "Mic packets lost"),
            count(&stats.capture_glitches),
        ),
        (
            t!("Mẫu bị chặn đỉnh", "Clipped samples"),
            count(&stats.clipped_samples),
        ),
        (
            t!("Biên an toàn nhỏ nhất", "Smallest safety margin"),
            headroom.map_or_else(
                || t!("chưa đo", "not measured").into(),
                |v| {
                    tf!(
                        "{v} mẫu ({:.1} ms)",
                        "{v} samples ({:.1} ms)",
                        v as f32 * ms
                    )
                },
            ),
        ),
        (
            t!("Lần ghi một phần", "Partial writes"),
            count(&stats.partial_writes),
        ),
        (
            t!("Padding đầu ra", "Output padding"),
            tf!("{:.0} mẫu", "{:.0} samples", stats.render_padding.load()),
        ),
        (
            t!("Gói micro", "Mic packets"),
            tf!(
                "{} mẫu, cách {:.1} ms, lớn nhất {:.1} ms",
                "{} samples, every {:.1} ms, max {:.1} ms",
                stats.packet_frames.load(Relaxed),
                stats.packet_gap_ms.load(),
                stats.max_packet_gap_ms.load()
            ),
        ),
    ]
}

/// Nhánh nghe thử, tách hẳn khỏi số liệu của đường gửi Discord.
fn monitor_rows(session: &Session) -> Rows {
    let monitor = &session.config.monitor;
    let device = monitor.device.as_ref();
    let mut rows = vec![
        (t!("Trạng thái", "Status"), state_label(session).to_owned()),
        (
            t!("Thiết bị", "Device"),
            device.map_or_else(
                || t!("chưa chọn", "not selected").into(),
                |d| d.name.clone(),
            ),
        ),
        (
            t!("Âm lượng", "Volume"),
            format!("{} dB", signed_whole(monitor.volume_db.into())),
        ),
    ];
    if let MonitorView::Listening(stream) = session.monitor() {
        rows.push(("Stream", stream.describe()));
        rows.push((t!("Chi tiết", "Details"), stream.describe_timing()));
    }
    if let Some(text) = latency_text(session)
        && let Some((main, monitor)) = session.stats().zip(session.monitor_stats())
    {
        rows.push((t!("Độ trễ tai nghe", "Headphone latency"), text));
        let l = main.monitor_latency(monitor);
        rows.push((
            t!("Gồm có", "Made up of"),
            tf!(
                "micro {:.1} + DSP {:.1} + buffer {:.1} + resampler {:.1} + hàng đợi tai nghe {:.1} ms",
                "microphone {:.1} + DSP {:.1} + buffer {:.1} + resampler {:.1} + headphone queue {:.1} ms",
                l.capture_age,
                l.dsp(),
                l.fill,
                l.resampler,
                l.render_queue
            ),
        ));
    }
    if let Some(stats) = session.monitor_stats() {
        rows.push((
            t!("Ngắt tiếng từ lúc Start", "Dropouts since Start"),
            tf!(
                "underrun {}, thiết bị cạn {}, overrun {}, bỏ {} mẫu",
                "underrun {}, device starved {}, overrun {}, dropped {} samples",
                stats.underruns.load(Relaxed),
                stats.device_dry.load(Relaxed),
                stats.overruns.load(Relaxed),
                stats.dropped_samples.load(Relaxed)
            ),
        ));
    }
    let error = session.last_monitor_error.as_ref();
    rows.push((
        t!("Lỗi gần nhất", "Latest error"),
        error.map_or_else(|| t!("không có", "none").into(), ToString::to_string),
    ));
    rows
}

fn path_rows() -> Rows {
    vec![
        (
            t!("Cấu hình", "Configuration"),
            config_path().display().to_string(),
        ),
        ("Log", logs_dir().display().to_string()),
        (
            t!("Ghi thử", "Recordings"),
            recordings_dir().display().to_string(),
        ),
    ]
}

/// Che thư mục người dùng, vì tên tài khoản Windows thường là tên thật.
fn hide_home(text: &str, home: Option<&str>) -> String {
    match home.filter(|h| !h.is_empty()) {
        Some(home) => text.replace(home, "%USERPROFILE%"),
        None => text.to_owned(),
    }
}

/// Báo cáo để dán vào chỗ nhờ hỗ trợ. Không có id thiết bị, tên profile hay âm thanh.
fn report(session: &Session, windows_build: u32) -> String {
    let mut out = format!(
        "NineVox {} · Windows build {windows_build}\n",
        env!("CARGO_PKG_VERSION")
    );
    let config = &session.config;
    let name = |d: &Option<crate::config::DeviceRef>| {
        d.as_ref().map_or_else(
            || t!("chưa chọn", "not selected").to_owned(),
            |d| d.name.clone(),
        )
    };
    let dsp = serde_json::to_string(&config.dsp).unwrap_or_default();
    let setup = vec![
        (t!("Micro", "Microphone"), name(&config.input)),
        (t!("Đầu ra", "Output"), name(&config.output)),
        (
            t!("Độ trễ đã chọn", "Selected latency"),
            format!(
                "{}, buffer {}",
                config.latency_mode.label(),
                config
                    .buffer_ms
                    .map_or_else(|| t!("tự động", "auto").into(), |b| format!("{b} ms"))
            ),
        ),
        (
            t!("Mute / A (gốc)", "Mute / A (original)"),
            format!("{} / {}", config.muted, config.bypass),
        ),
        ("DSP", dsp),
    ];
    let mut sections = vec![
        (t!("Thiết lập", "Setup"), setup),
        (t!("Luồng", "Streams"), stream_rows(&session.status())),
    ];
    if let Some(stats) = session.stats() {
        sections.push((t!("Độ trễ", "Latency"), latency_rows(stats)));
        sections.push((t!("Bộ đếm", "Counters"), counter_rows(stats)));
    }
    sections.push((t!("Giọng nữ AI", "AI female voice"), ai::rows(session)));
    sections.push((t!("Nghe thử", "Listening"), monitor_rows(session)));
    sections.push((t!("Đường dẫn", "Paths"), path_rows()));
    if let Some(e) = &session.last_error {
        let row = (t!("Gần nhất", "Latest"), e.to_string());
        sections.push((t!("Lỗi", "Error"), vec![row]));
    }
    for (title, rows) in sections {
        out += &format!("\n[{title}]\n");
        for (name, value) in rows {
            out += &format!("{name}: {value}\n");
        }
    }
    hide_home(&out, std::env::var("USERPROFILE").ok().as_deref())
}

impl NineVoxApp {
    pub(super) fn diagnostics(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if button(
                ui,
                Look::Primary,
                Icon::Copy,
                t!("Chép báo cáo", "Copy report"),
            )
            .clicked()
            {
                ui.ctx().copy_text(report(&self.session, self.look.build));
                let text = text!(
                    "Đã chép báo cáo. Không có âm thanh hay id thiết bị.",
                    "Report copied. It contains no audio or device IDs."
                );
                self.toast(text, false);
            }
            for (text, dir) in [
                (t!("Mở thư mục log", "Open log folder"), logs_dir()),
                (
                    t!("Mở thư mục ghi thử", "Open recordings folder"),
                    recordings_dir(),
                ),
            ] {
                if button(ui, Look::Normal, Icon::Folder, text).clicked()
                    && let Err(e) = system::open_folder(&dir)
                {
                    self.toast(e, true);
                }
            }
        });
        let show = |ui: &mut Ui, icon, title: &str, rows: Option<Rows>| {
            card(ui, icon, title, |ui| match rows {
                Some(rows) => {
                    for (name, value) in rows {
                        fact(ui, name, value);
                    }
                }
                None => hint(
                    ui,
                    t!(
                        "Bấm Start để xem số liệu.",
                        "Press Start to see the numbers."
                    ),
                ),
            });
        };
        let status = self.session.status();
        let stats = self.session.stats();
        let title = t!("Luồng", "Streams");
        show(ui, Icon::Cable, title, Some(stream_rows(&status)));
        columns(ui, 2, 400.0, |cols| {
            let last = cols.len() - 1;
            let title = t!("Độ trễ", "Latency");
            show(&mut cols[0], Icon::Clock, title, stats.map(latency_rows));
            show(
                &mut cols[last],
                Icon::Diagnostics,
                t!("Bộ đếm từ lúc Start", "Counters since Start"),
                stats.map(counter_rows),
            );
        });
        let title = t!(
            "Nghe thử (không tính vào độ trễ Discord)",
            "Listening (not part of the Discord latency)"
        );
        let rows = monitor_rows(&self.session);
        show(ui, Icon::Headphones, title, Some(rows));
        let title = t!("Giọng nữ AI (thử nghiệm)", "AI female voice (experimental)");
        show(ui, Icon::Voice, title, Some(ai::rows(&self.session)));
        let title = t!("Đường dẫn", "Paths");
        show(ui, Icon::Folder, title, Some(path_rows()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, DeviceRef};
    use crate::i18n::{Lang, Text, looks_vietnamese, set_lang};

    #[test]
    fn report_has_no_device_id_or_home_path() {
        let mut config = Config::fresh();
        config.input = Some(DeviceRef {
            id: "{0.0.1}.{ma-rieng}".into(),
            name: "Micro USB".into(),
        });
        let mut session = Session::new(config, "config.json".into());
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        session.last_error = Some(Text::raw(format!(r"hỏng {home}\a.json")));
        let text = report(&session, 22_631);
        assert!(text.contains("Micro USB") && text.contains("22631"));
        assert!(!text.contains("ma-rieng"));
        if !home.is_empty() {
            assert!(!text.contains(&home), "{text}");
            assert!(text.contains(r"%USERPROFILE%\a.json"));
        }
    }

    #[test]
    fn report_follows_the_chosen_language() {
        let mut session = Session::new(Config::fresh_for(Lang::En), "config.json".into());
        session.fake = Some(crate::ui::tests::running("USB Mic"));
        session.last_error = Some(text!(
            "Không mở được micro",
            "Could not open the microphone"
        ));
        session.last_monitor_error = Some(text!("Tai nghe bị rút", "Headphones unplugged"));
        session.config.monitor.device = Some(DeviceRef {
            id: "{0.0.0}.{ma-tai-nghe}".into(),
            name: "USB DAC".into(),
        });
        let report = |lang| {
            set_lang(lang);
            report(&session, 22_631)
        };
        let (vi, en) = (report(Lang::Vi), report(Lang::En));
        for part in [
            "[Thiết lập]",
            "Trạng thái: đang chạy",
            "[Bộ đếm]",
            "Không mở được micro",
            "[Nghe thử]\nTrạng thái: Đang tắt\nThiết bị: USB DAC\nÂm lượng: -12 dB",
            "Lỗi gần nhất: Tai nghe bị rút",
        ] {
            assert!(vi.contains(part), "{part}: {vi}");
        }
        for part in [
            "[Setup]",
            "Status: running",
            "[Counters]",
            "Could not open the microphone",
            "[Listening]\nStatus: Off\nDevice: USB DAC\nVolume: -12 dB",
            "Latest error: Headphones unplugged",
        ] {
            assert!(!en.contains("ma-tai-nghe"));
            assert!(en.contains(part), "{part}: {en}");
        }
        // Đường dẫn là dữ liệu của máy, có thể có dấu.
        for line in en.lines().take_while(|l| *l != "[Paths]") {
            assert!(!looks_vietnamese(line), "{line}");
        }
        assert_eq!(vi.lines().count(), en.lines().count());
    }
}
