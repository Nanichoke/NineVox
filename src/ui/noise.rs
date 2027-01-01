//! Trang Giảm tiếng ồn: RNNoise, giảm ù, gate.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, Ui};

use super::NineVoxApp;
use super::icons::Icon;
use super::theme::pal;
use super::widgets::{
    badge, card, card_with, columns, gauge, hint, reduction, reset_button, segmented, slider,
    toggle,
};
use crate::audio::engine::Status;
use crate::dsp::settings::{Denoise, range};
use crate::i18n::{t, text};
use crate::session::ResetScope;

impl NineVoxApp {
    pub(super) fn noise(&mut self, ui: &mut Ui) {
        columns(ui, 2, 380.0, |cols| {
            let last = cols.len() - 1;
            self.denoise_card(&mut cols[0]);
            self.rumble_card(&mut cols[0]);
            self.gate_card(&mut cols[last]);
        });
    }

    fn denoise_card(&mut self, ui: &mut Ui) {
        let running = matches!(self.session.status(), Status::Running { .. });
        let mut reset = false;
        card_with(
            ui,
            Icon::Noise,
            t!("Khử noise (RNNoise)", "Noise reduction (RNNoise)"),
            &mut self.session,
            |ui, _| reset = reset_button(ui),
            |ui, session| {
                let p = pal(ui.ctx());
                let denoise = &mut session.config.dsp.denoise;
                toggle(
                    ui,
                    &mut denoise.enabled,
                    t!("Bật khử noise", "Reduce noise"),
                );
                ui.add_enabled_ui(denoise.enabled, |ui| {
                    let presets = Denoise::presets().map(|(name, amount)| (amount, name));
                    segmented(ui, &mut denoise.amount, &presets);
                    let tip = t!(
                        "Phần còn lại là tiếng gốc đã căn trễ, nên giọng vẫn tự nhiên",
                        "The rest is the time-aligned original, which keeps your voice natural"
                    );
                    slider(
                        ui,
                        t!("Mức khử", "Amount"),
                        tip,
                        &mut denoise.amount,
                        range::PERCENT,
                        " %",
                        0,
                    );
                });
                let vad = session.meters.vad;
                let vad = running.then(|| (vad, format!("{:.0} %", vad * 100.0)));
                let label = t!(
                    "Khả năng đang có giọng nói (VAD)",
                    "Voice probability (VAD)"
                );
                gauge(ui, label, vad, p.good);
                hint(
                    ui,
                    t!(
                        "RNNoise giảm tốt tiếng nền đều như quạt, điều hòa. Tiếng người khác, TV và \
                     tiếng phím cơ trong lúc bạn nói chỉ giảm được một phần.",
                        "RNNoise works well on steady noise such as fans and air conditioning. Other \
                     people, TV, and keyboard clicks while you talk are only partly reduced."
                    ),
                );
            },
        );
        if reset {
            self.session.reset(ResetScope::Noise);
            self.toast(
                text!(
                    "Đã khôi phục mặc định cả trang Giảm tiếng ồn. Ctrl+Z để quay lại.",
                    "The whole Noise reduction page was reset to defaults. Ctrl+Z to undo."
                ),
                false,
            );
        }
    }

    fn rumble_card(&mut self, ui: &mut Ui) {
        card(ui, Icon::Rumble, t!("Giảm ù", "Rumble reduction"), |ui| {
            let high_pass = &mut self.session.config.dsp.high_pass;
            let label = t!(
                "Lọc tiếng trầm dưới giọng nói",
                "Filter out lows below the voice"
            );
            toggle(ui, &mut high_pass.enabled, label);
            ui.add_enabled_ui(high_pass.enabled, |ui| {
                let tip = t!(
                    "Cắt mọi tiếng thấp hơn tần số này",
                    "High-pass filter: cuts everything below this frequency"
                );
                slider(
                    ui,
                    t!("Tần số cắt", "Cutoff"),
                    tip,
                    &mut high_pass.freq,
                    range::HIGH_PASS,
                    " Hz",
                    0,
                );
            });
        });
    }

    fn gate_card(&mut self, ui: &mut Ui) {
        let running = matches!(self.session.status(), Status::Running { .. });
        let open = self
            .session
            .stats()
            .is_some_and(|s| s.gate_open.load(Relaxed));
        card_with(
            ui,
            Icon::Gate,
            "Gate",
            &mut self.session,
            |ui, session| {
                let p = pal(ui.ctx());
                if running && session.config.dsp.gate.enabled {
                    if open {
                        badge(ui, t!("Đang mở", "Open"), p.good);
                    } else {
                        badge(ui, t!("Đang đóng", "Closed"), p.weak);
                    }
                }
            },
            |ui, session| {
                let reading = running.then_some(session.meters.gate);
                let gate = &mut session.config.dsp.gate;
                let label = t!(
                    "Hạ tiếng nền khi bạn không nói",
                    "Lower the background when you are not talking"
                );
                toggle(ui, &mut gate.enabled, label);
                reduction(ui, t!("Mức giảm", "Reduction"), reading, 40.0);
                ui.add_enabled_ui(gate.enabled, |ui| {
                    let tip = t!(
                        "Tiếng nhỏ hơn mức này được coi là nền",
                        "Sound quieter than this counts as background"
                    );
                    slider(
                        ui,
                        t!("Ngưỡng", "Threshold"),
                        tip,
                        &mut gate.threshold_db,
                        range::GATE_THRESHOLD,
                        " dB",
                        0,
                    );
                    let tip = t!(
                        "Tiếng nền được hạ nhiều nhất bấy nhiêu, không cắt hẳn",
                        "The background is lowered by at most this much, never fully cut"
                    );
                    slider(
                        ui,
                        t!("Giảm tối đa", "Max reduction"),
                        tip,
                        &mut gate.range_db,
                        range::GATE_RANGE,
                        " dB",
                        0,
                    );
                    toggle(
                        ui,
                        &mut gate.use_vad,
                        t!(
                            "Luôn mở khi nhận ra giọng nói (giữ tiếng nói nhỏ)",
                            "Always open when a voice is detected (keeps quiet speech)"
                        ),
                    );
                    egui::CollapsingHeader::new(t!(
                        "Nâng cao: thời gian đóng mở",
                        "Advanced: timing"
                    ))
                    .id_salt("gate-timing")
                    .default_open(true)
                    .show(ui, |ui| {
                        let tip = t!(
                            "Thời gian mở ra khi bắt đầu có tiếng",
                            "How fast the gate opens when sound starts"
                        );
                        slider(
                            ui,
                            "Attack",
                            tip,
                            &mut gate.attack_ms,
                            range::GATE_ATTACK,
                            " ms",
                            1,
                        );
                        let tip = t!(
                            "Giữ mở thêm bấy lâu sau khi hết tiếng, để không cắt cuối chữ",
                            "Stays open this long after sound stops, so word endings are not cut"
                        );
                        slider(
                            ui,
                            "Hold",
                            tip,
                            &mut gate.hold_ms,
                            range::GATE_HOLD,
                            " ms",
                            0,
                        );
                        let tip = t!(
                            "Thời gian hạ xuống từ từ sau Hold",
                            "How long the fade-down takes after Hold"
                        );
                        slider(
                            ui,
                            "Release",
                            tip,
                            &mut gate.release_ms,
                            range::GATE_RELEASE,
                            " ms",
                            0,
                        );
                    });
                });
                hint(
                    ui,
                    t!(
                        "Nếu mất đầu hoặc cuối chữ: hạ Ngưỡng, hoặc giảm \"Giảm tối đa\".",
                        "If word starts or endings get cut: lower Threshold or Max reduction."
                    ),
                );
            },
        );
    }
}
