//! Trang Tổng quan.

use eframe::egui::{self, Align2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

use super::icons::{self, Icon};
use super::theme::{pal, semibold};
use super::widgets::{
    Look, alert_row, badge, button, card, card_with, columns, fact, gauge, hint, icon_button,
    level_meter, reduction, slider, small,
};
use super::{NineVoxApp, Page, voice};
use crate::audio::engine::Status;
use crate::audio::stats::linear_to_db;
use crate::config::recordings_dir;
use crate::dsp::settings::{Eq, EqPreset, range};
use crate::i18n::{t, tf};
use crate::meters::METER_FLOOR_DB;
use crate::platform::system;
use crate::recording::{RECORD_SECONDS, RecordKind, RecordStatus};
use crate::setup::{CheckState, checks};

/// Tên preset, có ghi rõ khi các thanh đã được chỉnh khác preset.
pub fn eq_summary(eq: &Eq) -> String {
    match eq.preset {
        _ if !eq.enabled => t!("tắt", "off").into(),
        EqPreset::Custom => t!("PEQ chỉnh tay", "manual PEQ").into(),
        preset if eq.tone != preset.tone() => {
            tf!("{} (đã chỉnh)", "{} (edited)", preset.label())
        }
        preset => preset.label().into(),
    }
}

impl NineVoxApp {
    pub(super) fn overview(&mut self, ui: &mut Ui) {
        for alert in self.session.alerts() {
            if alert_row(ui, &alert) {
                self.run_fix(alert.fix);
            }
        }
        if let Some(notice) = self.session.notice.clone() {
            card_with(
                ui,
                Icon::Window,
                t!("Thông báo", "Notice"),
                &mut self.session.notice,
                |ui, notice| {
                    if icon_button(ui, Look::Quiet, Icon::Cross, t!("Ẩn thông báo", "Dismiss"))
                        .clicked()
                    {
                        *notice = None;
                    }
                },
                |ui, _| ui.label(notice.as_str()),
            );
        }
        card(
            ui,
            Icon::Cable,
            t!("Đường tiếng", "Signal path"),
            |ui| self.route(ui),
        );
        columns(ui, 2, 380.0, |cols| {
            let last = cols.len() - 1;
            self.levels(&mut cols[0]);
            self.soundtest_card(&mut cols[last]);
            self.monitor_card(&mut cols[last]);
            self.record_card(&mut cols[last]);
            self.summary(&mut cols[last]);
        });
    }

    fn route(&mut self, ui: &mut Ui) {
        let p = pal(ui.ctx());
        let states: Vec<CheckState> = checks(&self.session.facts())
            .iter()
            .map(|c| c.state)
            .collect();
        let color = |state: CheckState| match state {
            CheckState::Pass => p.good,
            CheckState::Fail => p.error,
            CheckState::Waiting | CheckState::Manual => p.weak,
        };
        let running = matches!(self.session.status(), Status::Running { .. });
        let name = |d: &Option<crate::config::DeviceRef>| {
            d.as_ref().map_or_else(
                || t!("chưa chọn", "not selected").to_owned(),
                |d| d.name.clone(),
            )
        };
        let config = &self.session.config;
        let own = match (running, config.muted, config.bypass) {
            (false, ..) => t!("đã dừng", "stopped"),
            (_, true, _) => t!("đang tắt mic", "mic muted"),
            (_, _, true) => t!("tiếng gốc (A)", "original (A)"),
            _ => t!("đã xử lý (B)", "processed (B)"),
        };
        let nodes = [
            (
                Icon::Mic,
                t!("Mic thật", "Real mic"),
                name(&config.input),
                color(states[0]),
            ),
            (
                Icon::Overview,
                "NineVox",
                own.into(),
                if running { p.good } else { p.weak },
            ),
            (
                Icon::Cable,
                "CABLE Input",
                name(&config.output),
                color(states[2]),
            ),
            (
                Icon::Cable,
                "CABLE Output",
                t!("chọn làm mic", "use as mic").into(),
                p.weak,
            ),
            (
                Icon::Chat,
                "Discord / OBS",
                t!("tự kiểm tra", "check there").into(),
                p.weak,
            ),
        ];
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 88.0), Sense::hover());
        let step = rect.width() / nodes.len() as f32;
        let y = rect.top() + 22.0;
        for (i, (icon, title, detail, color)) in nodes.iter().enumerate() {
            let x = rect.left() + step * (i as f32 + 0.5);
            let painter = ui.painter();
            if i + 1 < nodes.len() {
                let line = [pos2(x + 26.0, y), pos2(x + step - 26.0, y)];
                // Đoạn sau CABLE Input nằm ngoài tầm nhìn của NineVox nên luôn là nét đứt.
                if running && i < 2 {
                    painter.line_segment(line, Stroke::new(2.0, p.flow));
                } else {
                    let dash = Stroke::new(1.5, p.control_line);
                    painter.extend(egui::Shape::dashed_line(&line, dash, 5.0, 4.0));
                }
            }
            painter.circle(pos2(x, y), 20.0, p.sunken, Stroke::new(2.0, *color));
            let area = Rect::from_center_size(pos2(x, y), Vec2::splat(20.0));
            icons::paint(painter, area, *icon, *color);
            let cell = |top: f32, height: f32| {
                Rect::from_min_size(pos2(x - step / 2.0 + 3.0, top), vec2(step - 6.0, height))
            };
            painter.text(
                cell(rect.top() + 46.0, 18.0).center(),
                Align2::CENTER_CENTER,
                title,
                semibold(13.0),
                p.text,
            );
            let label = egui::Label::new(small(detail).color(p.weak)).truncate();
            ui.put(cell(rect.top() + 66.0, 18.0), label)
                .on_hover_text(detail);
        }
        let list = self.session.devices();
        let format = |id: Option<&str>, all: &[crate::audio::devices::DeviceInfo]| {
            all.iter().find(|d| Some(d.id.as_str()) == id).map_or_else(
                || t!("không kết nối", "not connected").to_owned(),
                |d| d.format.to_string(),
            )
        };
        let id = |d: &Option<crate::config::DeviceRef>| d.as_ref().map(|d| d.id.clone());
        let vb = match states[1] {
            CheckState::Pass => t!("đã cài", "installed"),
            CheckState::Fail => t!("không thấy", "not found"),
            _ => t!("đang kiểm tra", "checking"),
        };
        let text = tf!(
            "Mic: {}  ·  Đầu ra: {}  ·  VB-CABLE: {vb}",
            "Mic: {}  ·  Output: {}  ·  VB-CABLE: {vb}",
            format(id(&config.input).as_deref(), &list.inputs),
            format(id(&config.output).as_deref(), &list.outputs),
        );
        hint(ui, text);
        hint(
            ui,
            t!(
                "Trong Discord/OBS, chọn CABLE Output làm microphone.",
                "In Discord/OBS, select CABLE Output as the microphone."
            ),
        );
    }

    fn levels(&mut self, ui: &mut Ui) {
        let running = matches!(self.session.status(), Status::Running { .. });
        let soundtest = self.soundtest_visible();
        card(ui, Icon::Overview, t!("Mức tiếng", "Levels"), |ui| {
            let p = pal(ui.ctx());
            let m = &self.session.meters;
            let stats = self.session.stats().filter(|_| running);
            let db = |v: f32| running.then_some(v);
            let rms = |v: Option<f32>| v.map(linear_to_db).filter(|v| *v > METER_FLOOR_DB);
            let (rms_in, rms_out) = (
                rms(stats.map(|s| s.input_rms.load())),
                rms(stats.map(|s| s.output_rms.load())),
            );
            level_meter(
                ui,
                t!("Đầu vào", "Input"),
                db(m.input_db),
                rms_in,
                m.input_too_loud(),
            );
            level_meter(
                ui,
                t!("Đầu ra", "Output"),
                db(m.output_db),
                rms_out,
                m.output_clipping(),
            );
            let dsp = &mut self.session.config.dsp;
            let (gain_in, gain_out) = (&mut dsp.input_gain_db, &mut dsp.output_gain_db);
            slider(
                ui,
                "Input gain",
                t!("Mức vào trước khi xử lý", "Level before processing"),
                gain_in,
                range::INPUT_GAIN,
                " dB",
                1,
            );
            slider(
                ui,
                "Output gain",
                t!("Mức gửi tới CABLE Input", "Level sent to CABLE Input"),
                gain_out,
                range::OUTPUT_GAIN,
                " dB",
                1,
            );
            let aim = if soundtest {
                t!(
                    "Khi ghi soundtest, chỉnh Input gain để đỉnh trong kết quả ghi khoảng -12 tới -6 dBFS.",
                    "For a sound test, adjust Input gain until the recorded peak is between -12 and -6 dBFS."
                )
            } else {
                t!(
                    "Khi nói bình thường, nên để đỉnh đầu vào khoảng -20 tới -6 dB.",
                    "At normal speaking volume, aim for input peaks between -20 and -6 dB."
                )
            };
            hint(ui, aim);
            ui.separator();
            let m = &self.session.meters;
            let vad = db(m.vad).map(|v| (v, format!("{:.0} %", v * 100.0)));
            gauge(ui, t!("Giọng nói (VAD)", "Voice (VAD)"), vad, p.good);
            reduction(ui, "Gate", db(m.gate), 40.0);
            reduction(ui, "Compressor", db(m.compressor), 24.0);
            reduction(ui, "Limiter", db(m.limiter), 24.0);
        });
    }

    fn record_card(&mut self, ui: &mut Ui) {
        let running = matches!(self.session.status(), Status::Running { .. });
        let record = self.session.record_status();
        let recording = matches!(record, RecordStatus::Recording { .. });
        let soundtest = self.soundtest_visible();
        let busy = recording || self.session.soundtest_status().is_busy();
        card(ui, Icon::Record, t!("Ghi thử", "Test recording"), |ui| {
            let p = pal(ui.ctx());
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(running && !busy, |ui| {
                    for (kind, look, text, tip) in [
                        (
                            RecordKind::Compare,
                            Look::Primary,
                            t!("Ghi A/B 10 giây", "Record A/B, 10 s"),
                            t!(
                                "Ghi cùng một đoạn thành hai file: tiếng gốc (-goc) và tiếng đã xử lý (-daxuly)",
                                "Records the same passage to two files: original (-goc) and processed (-daxuly)"
                            ),
                        ),
                        (
                            RecordKind::Output,
                            Look::Normal,
                            "Record 10 seconds",
                            t!(
                                "Ghi đúng tiếng đang gửi tới đầu ra",
                                "Records exactly what is sent to the output"
                            ),
                        ),
                    ] {
                        if button(ui, look, Icon::Record, text)
                            .on_hover_text(tip)
                            .on_disabled_hover_text(t!("Bấm Start trước", "Press Start first"))
                            .clicked()
                        {
                            self.session.record(kind);
                        }
                    }
                });
                let tip = t!("Mở thư mục ghi thử", "Open the recordings folder");
                if icon_button(ui, Look::Quiet, Icon::Folder, tip).clicked()
                    && let Err(e) = system::open_folder(&recordings_dir())
                {
                    self.toast(e, true);
                }
                if !soundtest {
                    let text = t!("Soundtest bàn phím", "Keyboard sound test");
                    let tip = t!(
                        "Mở phần ghi tiếng phím: WAV 24-bit, 10, 30 hoặc 60 giây",
                        "Open the key sound recorder: 24-bit WAV, 10, 30, or 60 seconds"
                    );
                    if button(ui, Look::Quiet, Icon::Keyboard, text)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        self.soundtest.open = true;
                    }
                }
            });
            match record {
                RecordStatus::Idle => {
                    hint(
                        ui,
                        t!(
                            "Chỉ ghi khi bạn bấm nút. File nằm trên máy này, không gửi đi đâu.",
                            "Records only when you press a button. Files stay on this PC."
                        ),
                    );
                }
                RecordStatus::Recording { seconds } => {
                    let fraction = seconds / RECORD_SECONDS as f32;
                    let text = tf!(
                        "{seconds:.1} / {RECORD_SECONDS} giây",
                        "{seconds:.1} / {RECORD_SECONDS} s"
                    );
                    let label = t!("● Đang ghi", "● Recording");
                    gauge(ui, label, Some((fraction, text)), p.error);
                }
                RecordStatus::Done(done) => {
                    let note = if done.partial {
                        t!(" (dừng sớm)", " (stopped early)")
                    } else {
                        ""
                    };
                    ui.label(tf!(
                        "Đã ghi {:.1} giây{note}:",
                        "Recorded {:.1} s{note}:",
                        done.seconds
                    ));
                    for path in &done.paths {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        let label = egui::Label::new(small(name).color(p.weak)).wrap();
                        ui.add(label).on_hover_text(path.display().to_string());
                    }
                }
                RecordStatus::Failed(e) => {
                    ui.colored_label(p.error, e.as_str());
                }
            }
        });
    }

    fn summary(&mut self, ui: &mut Ui) {
        let running = matches!(self.session.status(), Status::Running { .. });
        card(ui, Icon::Diagnostics, t!("Tóm tắt", "Summary"), |ui| {
            let p = pal(ui.ctx());
            let config = &self.session.config;
            let denoise = &config.dsp.denoise;
            let amount = if denoise.enabled {
                format!("{:.0} %", denoise.amount)
            } else {
                t!("tắt", "off").into()
            };
            fact(ui, t!("Khử noise", "Noise reduction"), amount);
            fact(
                ui,
                t!("Đổi giọng", "Voice changer"),
                voice::summary(&self.session),
            );
            fact(ui, "EQ", eq_summary(&config.dsp.eq));
            match self.session.stats().filter(|_| running) {
                None => fact(
                    ui,
                    t!("Độ trễ", "Latency"),
                    t!("bấm Start để đo", "press Start to measure"),
                ),
                Some(stats) => {
                    use std::sync::atomic::Ordering::Relaxed;
                    let l = stats.latency();
                    fact(
                        ui,
                        t!("Độ trễ", "Latency"),
                        tf!(
                            "~{:.0} ms (đường truyền {:.1} + DSP {:.1})",
                            "~{:.0} ms (transport {:.1} + DSP {:.1})",
                            l.total(),
                            l.transport(),
                            l.dsp()
                        ),
                    );
                    let counts = [
                        ("underrun", &stats.underruns),
                        (t!("đầu ra cạn", "output starved"), &stats.device_dry),
                        ("overrun", &stats.overruns),
                    ];
                    let counts = counts.map(|(name, count)| (name, count.load(Relaxed)));
                    if counts.iter().all(|(_, n)| *n == 0) {
                        fact(
                            ui,
                            t!("Ngắt tiếng", "Dropouts"),
                            t!("không có lần nào từ lúc Start", "none since Start"),
                        );
                    } else {
                        let tip = t!(
                            "Số lần kể từ lúc Start. Tăng liên tục thì chọn mức độ trễ An toàn.",
                            "Count since Start. If it keeps rising, choose the Safe latency mode."
                        );
                        ui.horizontal_wrapped(|ui| {
                            for (name, n) in counts.into_iter().filter(|(_, n)| *n > 0) {
                                badge(ui, &format!("{name}: {n}"), p.warn).on_hover_text(tip);
                            }
                        });
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                for page in [Page::Noise, Page::Eq, Page::Voice, Page::Diagnostics] {
                    if button(ui, Look::Normal, page.icon(), page.title()).clicked() {
                        self.open_page(page);
                    }
                }
            });
        });
    }
}
