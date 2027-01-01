//! Thẻ Compressor và Limiter trên trang EQ.

use eframe::egui::Ui;

use super::NineVoxApp;
use super::icons::Icon;
use super::theme::pal;
use super::widgets::{card_with, columns, hint, reduction, reset_button, slider, toggle};
use crate::audio::engine::Status;
use crate::dsp::settings::range;
use crate::i18n::{t, text};
use crate::session::ResetScope;

impl NineVoxApp {
    pub(super) fn dynamics(&mut self, ui: &mut Ui) {
        columns(ui, 2, 380.0, |cols| {
            let last = cols.len() - 1;
            self.compressor_card(&mut cols[0]);
            self.limiter_card(&mut cols[last]);
        });
    }

    fn compressor_card(&mut self, ui: &mut Ui) {
        let running = matches!(self.session.status(), Status::Running { .. });
        let mut reset = false;
        card_with(
            ui,
            Icon::Compress,
            "Compressor",
            &mut self.session,
            |ui, _| {
                reset = reset_button(ui);
            },
            |ui, session| {
                let reading = running.then_some(session.meters.compressor);
                let c = &mut session.config.dsp.compressor;
                toggle(
                    ui,
                    &mut c.enabled,
                    t!("Làm đều giọng to nhỏ", "Even out loud and quiet speech"),
                );
                reduction(ui, t!("Mức giảm", "Reduction"), reading, 24.0);
                ui.add_enabled_ui(c.enabled, |ui| {
                    let tip = t!(
                        "Tiếng lớn hơn mức này bắt đầu bị nén",
                        "Sound louder than this starts to be compressed"
                    );
                    slider(
                        ui,
                        t!("Ngưỡng", "Threshold"),
                        tip,
                        &mut c.threshold_db,
                        range::COMP_THRESHOLD,
                        " dB",
                        0,
                    );
                    let tip = t!(
                        "Vượt ngưỡng bấy nhiêu dB thì chỉ còn tăng 1 dB",
                        "This many dB over the threshold comes out as only 1 dB"
                    );
                    slider(ui, "Ratio", tip, &mut c.ratio, range::COMP_RATIO, " : 1", 1);
                    let tip = t!("Tốc độ bắt đầu nén", "How fast compression starts");
                    slider(
                        ui,
                        "Attack",
                        tip,
                        &mut c.attack_ms,
                        range::COMP_ATTACK,
                        " ms",
                        1,
                    );
                    let tip = t!(
                        "Tốc độ nhả nén; quá nhanh sẽ nghe phập phồng",
                        "How fast compression lets go; too fast sounds like pumping"
                    );
                    slider(
                        ui,
                        "Release",
                        tip,
                        &mut c.release_ms,
                        range::COMP_RELEASE,
                        " ms",
                        0,
                    );
                    let tip = t!("Độ mềm quanh ngưỡng", "Softness around the threshold");
                    slider(ui, "Knee", tip, &mut c.knee_db, range::COMP_KNEE, " dB", 0);
                    let tip = t!(
                        "Bù lại âm lượng sau khi nén; cũng nâng cả tiếng nền",
                        "Restores volume after compression; also raises background noise"
                    );
                    slider(
                        ui,
                        "Makeup gain",
                        tip,
                        &mut c.makeup_db,
                        range::COMP_MAKEUP,
                        " dB",
                        1,
                    );
                });
            },
        );
        if reset {
            self.session.reset(ResetScope::Dynamics);
            self.toast(
                text!(
                    "Đã khôi phục mặc định compressor và limiter. Ctrl+Z để quay lại.",
                    "Compressor and limiter reset to defaults. Ctrl+Z to undo."
                ),
                false,
            );
        }
    }

    fn limiter_card(&mut self, ui: &mut Ui) {
        let running = matches!(self.session.status(), Status::Running { .. });
        card_with(
            ui,
            Icon::Limit,
            "Limiter",
            &mut self.session,
            |_, _| {},
            |ui, session| {
                let reading = session.meters.limiter;
                let l = &mut session.config.dsp.limiter;
                hint(
                    ui,
                    t!(
                        "Luôn bật, đứng sau Output gain để tiếng không bị vỡ.",
                        "Always on, placed after the output gain to prevent clipping."
                    ),
                );
                let label = t!("Mức giảm", "Reduction");
                reduction(ui, label, running.then_some(reading), 24.0);
                let tip = t!(
                    "Đầu ra không vượt quá mức này",
                    "The output never goes above this"
                );
                slider(
                    ui,
                    t!("Trần", "Ceiling"),
                    tip,
                    &mut l.ceiling_db,
                    range::CEILING,
                    " dBFS",
                    1,
                );
                let tip = t!(
                    "Tốc độ trả lại âm lượng sau khi ghìm",
                    "How fast the volume recovers after limiting"
                );
                slider(
                    ui,
                    "Release",
                    tip,
                    &mut l.release_ms,
                    range::LIMIT_RELEASE,
                    " ms",
                    0,
                );
                if reading > 6.0 {
                    let color = pal(ui.ctx()).warn;
                    ui.colored_label(
                        color,
                        t!(
                            "Đang ghìm nhiều: giảm Output gain để tiếng tự nhiên hơn.",
                            "Limiting heavily: lower the output gain for a more natural sound."
                        ),
                    );
                }
            },
        );
    }
}
