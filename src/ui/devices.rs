//! Trang Thiết bị.

use eframe::egui::{self, Ui};

use super::NineVoxApp;
use super::icons::Icon;
use super::theme::pal;
use super::widgets::{
    Look, alert_row, button, card, card_with, columns, fact, hint, icon, segmented, strong,
};
use crate::audio::devices::DeviceInfo;
use crate::audio::engine::{Status, StreamInfo, StreamPath};
use crate::audio::latency::LatencyMode;
use crate::audio::stats::SAMPLE_RATE;
use crate::config::DeviceRef;
use crate::i18n::{Text, t, tf};
use crate::session::{MonitorView, to_ref};
use crate::setup::{CheckState, Fix, checks};

impl NineVoxApp {
    pub(super) fn device_page(&mut self, ui: &mut Ui) {
        for alert in self.session.alerts() {
            // Trang này đã là nơi sửa thiết bị; chỉ giữ cảnh báo dẫn đi chỗ khác.
            if matches!(alert.fix, Fix::CablePage | Fix::Restart) && alert_row(ui, &alert) {
                self.run_fix(alert.fix);
            }
        }
        columns(ui, 2, 380.0, |cols| {
            let last = cols.len() - 1;
            self.choose_card(&mut cols[0]);
            self.monitor_device_card(&mut cols[0]);
            self.latency_card(&mut cols[0]);
            self.check_card(&mut cols[last]);
            self.stream_card(&mut cols[last]);
        });
    }

    fn choose_card(&mut self, ui: &mut Ui) {
        let active = self.session.is_active();
        let mut refresh = false;
        card_with(
            ui,
            Icon::Mic,
            t!("Micro và đầu ra", "Microphone and output"),
            &mut (),
            |ui, ()| {
                refresh = button(ui, Look::Quiet, Icon::Refresh, t!("Làm mới", "Refresh"))
                    .on_hover_text(t!(
                        "Refresh devices: đọc lại danh sách thiết bị",
                        "Read the device list again"
                    ))
                    .clicked();
            },
            |ui, ()| {
                let list = self.session.devices().clone();
                let config = &mut self.session.config;
                ui.add_enabled_ui(!active, |ui| {
                    device_combo(
                        ui,
                        t!("Micro thật", "Real microphone"),
                        &list.inputs,
                        &mut config.input,
                        |_| DeviceChoice::Allowed,
                    );
                    device_combo(
                        ui,
                        t!("Đầu ra (CABLE Input)", "Output (CABLE Input)"),
                        &list.outputs,
                        &mut config.output,
                        |_| DeviceChoice::Allowed,
                    );
                });
                if active {
                    hint(
                        ui,
                        t!("Bấm Stop để đổi thiết bị.", "Press Stop to change devices."),
                    );
                }
                ui.separator();
                hint(
                    ui,
                    t!(
                        "NineVox xuất tới CABLE Input. Trong Discord/OBS, chọn CABLE Output làm \
                         microphone. Hãy tắt khử noise của Discord (Krisp) khi đánh giá NineVox: hai \
                         bộ khử noise chồng nhau dễ làm méo giọng.",
                        "NineVox sends audio to CABLE Input. In Discord/OBS, select CABLE Output as \
                         the microphone. Turn off Discord's own noise suppression (Krisp) when judging \
                         NineVox: two noise reducers in a row can distort your voice."
                    ),
                );
            },
        );
        if refresh {
            self.session.refresh_devices();
        }
    }

    fn latency_card(&mut self, ui: &mut Ui) {
        let active = self.session.is_active();
        card(ui, Icon::Clock, t!("Độ trễ", "Latency"), |ui| {
            let config = &mut self.session.config;
            ui.add_enabled_ui(!active, |ui| {
                let modes = LatencyMode::ALL.map(|m| (m, m.label()));
                segmented(ui, &mut config.latency_mode, &modes);
                ui.horizontal(|ui| {
                    ui.label("Buffer");
                    let text = |ms: Option<u32>| {
                        ms.map_or_else(|| t!("Tự động", "Auto").to_owned(), |ms| format!("{ms} ms"))
                    };
                    egui::ComboBox::from_id_salt("buffer-ms")
                        .selected_text(text(config.buffer_ms))
                        .show_ui(ui, |ui| {
                            for ms in [
                                None,
                                Some(15),
                                Some(20),
                                Some(25),
                                Some(30),
                                Some(40),
                                Some(60),
                            ] {
                                ui.selectable_value(&mut config.buffer_ms, ms, text(ms));
                            }
                        });
                });
            });
            hint(
                ui,
                match config.latency_mode {
                    LatencyMode::Safe => t!(
                        "An toàn: ít bị ngắt tiếng nhất, trễ hơn khoảng 10 ms.",
                        "Safe: fewest dropouts, about 10 ms more latency."
                    ),
                    LatencyMode::Balanced => t!(
                        "Cân bằng: nên dùng hằng ngày.",
                        "Balanced: recommended for everyday use."
                    ),
                    LatencyMode::Low => t!(
                        "Thấp: trễ ít nhất, dễ ngắt tiếng khi máy bận.",
                        "Low: least latency, but dropouts are more likely when the PC is busy."
                    ),
                },
            );
            hint(
                ui,
                t!(
                    "Nên để Buffer ở Tự động. Nếu tiếng bị ngắt nhiều lần, NineVox tự lùi một mức cho \
                     phiên đang chạy.",
                    "Leave Buffer on Auto. If the audio keeps dropping out, NineVox moves to a safer \
                     mode for the current session."
                ),
            );
            if active {
                hint(
                    ui,
                    t!("Bấm Stop để đổi độ trễ.", "Press Stop to change latency."),
                );
            }
        });
    }

    fn check_card(&mut self, ui: &mut Ui) {
        card(
            ui,
            Icon::Check,
            t!("Kiểm tra thiết lập", "Setup check"),
            |ui| {
                let p = pal(ui.ctx());
                for check in checks(&self.session.facts()) {
                    let (symbol, color, state) = match check.state {
                        CheckState::Pass => (Icon::Check, p.good, t!("Đạt", "OK")),
                        CheckState::Fail => (Icon::Cross, p.error, t!("Cần sửa", "Needs fixing")),
                        CheckState::Waiting => (Icon::Clock, p.weak, t!("Đang chờ", "Waiting")),
                        CheckState::Manual => {
                            let text = t!("Bạn tự kiểm tra", "Check it yourself");
                            (Icon::Eye, p.warn, text)
                        }
                    };
                    ui.horizontal_top(|ui| {
                        icon(ui, symbol, 18.0, color).on_hover_text(state);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(strong(check.title, 14.0));
                            hint(ui, format!("{state}. {}", check.detail));
                        });
                    });
                }
            },
        );
    }

    fn stream_card(&mut self, ui: &mut Ui) {
        card(
            ui,
            Icon::Cable,
            t!("Luồng WASAPI", "WASAPI streams"),
            |ui| {
                let status = self.session.status();
                let Status::Running {
                    input,
                    output,
                    mode,
                    ..
                } = &status
                else {
                    hint(
                        ui,
                        t!(
                            "Bấm Start để xem định dạng, chu kỳ và buffer thật của hai thiết bị.",
                            "Press Start to see the actual format, period, and buffer of both devices."
                        ),
                    );
                    return;
                };
                fact(ui, t!("Mức đang chạy", "Active mode"), mode.label());
                let monitor = match self.session.monitor() {
                    MonitorView::Listening(stream) => Some(stream),
                    _ => None,
                };
                for (label, stream) in [
                    (t!("Micro", "Microphone"), Some(input)),
                    (t!("Đầu ra", "Output"), Some(output)),
                    (
                        t!("Tai nghe nghe thử", "Listening device"),
                        monitor.as_ref(),
                    ),
                ] {
                    let Some(stream) = stream else {
                        continue;
                    };
                    ui.separator();
                    ui.label(strong(label, 14.0));
                    stream_facts(ui, stream);
                }
            },
        );
    }
}

fn stream_facts(ui: &mut Ui, stream: &StreamInfo) {
    let rate = if stream.device_rate == SAMPLE_RATE {
        "48000 Hz".to_owned()
    } else {
        tf!(
            "48000 Hz (Windows đổi từ {} Hz)",
            "48000 Hz (converted by Windows from {} Hz)",
            stream.device_rate
        )
    };
    fact(
        ui,
        t!("Định dạng", "Format"),
        tf!(
            "{rate}, float32, {} kênh",
            "{rate}, float32, {} channels",
            stream.channels
        ),
    );
    let path = match &stream.path {
        StreamPath::LowLatency => "IAudioClient3",
        StreamPath::Default(_) => t!("shared mode mặc định", "default shared mode"),
    };
    fact(
        ui,
        t!("Chu kỳ", "Period"),
        format!("{:.2} ms, {path}", stream.period_ms),
    );
    fact(
        ui,
        t!("Buffer thiết bị", "Device buffer"),
        tf!("{} mẫu", "{} samples", stream.buffer_frames),
    );
    if let StreamPath::Default(Some(reason)) = &stream.path {
        fact(ui, t!("Lý do", "Reason"), reason.as_str());
    }
}

/// Một mục trong danh sách chọn thiết bị.
pub(super) enum DeviceChoice {
    Allowed,
    /// Chọn được, nhưng không có loa thật phía sau.
    Virtual,
    /// Không chọn được, kèm lý do.
    Blocked(Text),
}

pub(super) fn device_combo(
    ui: &mut Ui,
    label: &str,
    devices: &[DeviceInfo],
    selected: &mut Option<DeviceRef>,
    choice: impl Fn(&DeviceInfo) -> DeviceChoice,
) {
    let current = selected
        .as_ref()
        .and_then(|s| devices.iter().find(|d| d.id == s.id));
    let text = match (&selected, current) {
        (None, _) => t!("(chưa chọn)", "(not selected)").to_owned(),
        (Some(s), None) => tf!("{} (không kết nối)", "{} (not connected)", s.name),
        (Some(_), Some(d)) => d.name.clone(),
    };
    let detail = current.map_or(
        t!(
            "Không có thông tin định dạng",
            "No format information available"
        ),
        |d| d.format.as_str(),
    );
    ui.label(label);
    let width = ui.available_width();
    egui::ComboBox::from_id_salt(label)
        .width(width)
        .truncate()
        .selected_text(&text)
        .show_ui(ui, |ui| {
            for device in devices {
                let is_selected = selected.as_ref().is_some_and(|s| s.id == device.id);
                let suffix = if device.is_default {
                    t!("  (mặc định của Windows)", "  (Windows default)")
                } else {
                    ""
                };
                let (note, blocked) = match choice(device) {
                    DeviceChoice::Allowed => ("", None),
                    DeviceChoice::Virtual => (t!("  (thiết bị ảo)", "  (virtual device)"), None),
                    DeviceChoice::Blocked(reason) => (
                        t!("  (không dùng được)", "  (cannot be used)"),
                        Some(reason),
                    ),
                };
                ui.add_enabled_ui(blocked.is_none(), |ui| {
                    let text = format!("{}{suffix}{note}", device.name);
                    let item = ui.selectable_label(is_selected, text);
                    let item = match &blocked {
                        Some(reason) => {
                            item.on_disabled_hover_text(format!("\"{}\" {reason}.", device.name))
                        }
                        None => item,
                    };
                    if item.clicked() {
                        *selected = Some(to_ref(device));
                    }
                });
            }
        })
        .response
        .on_hover_text(text);
    hint(ui, detail);
}
