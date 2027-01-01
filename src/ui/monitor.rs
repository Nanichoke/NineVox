//! Nghe thử trực tiếp: một thẻ đầy đủ ở Tổng quan, một thẻ chọn thiết bị ở trang Thiết bị. Nút ở mép bàn
//! (`super::console`) có ở mọi trang. Tất cả đọc và đổi cùng một trạng thái trong `Session`.

use eframe::egui::{Color32, Response, Ui};

use super::NineVoxApp;
use super::devices::{DeviceChoice, device_combo};
use super::icons::Icon;
use super::theme::{Palette, pal};
use super::widgets::{Look, badge, boost_slider, button, card_with, fact, hint, icon, small};
use crate::audio::devices::monitor_block;
use crate::audio::stats::MONITOR_DB_RANGE;
use crate::i18n::{t, tf};
use crate::session::{MonitorView, Session};

pub fn state_label(session: &Session) -> &'static str {
    match session.monitor() {
        MonitorView::Off => t!("Đang tắt", "Off"),
        MonitorView::Opening => t!("Đang mở…", "Opening…"),
        MonitorView::Listening(_) if session.config.bypass => {
            t!("Đang nghe A · Gốc", "Hearing A · Original")
        }
        MonitorView::Listening(_) => t!("Đang nghe B · Đã xử lý", "Hearing B · Processed"),
        MonitorView::Failed(_) => t!("Lỗi, đã tắt", "Error, turned off"),
    }
}

/// `None` khi chưa nghe nên chưa đo được.
pub fn latency_text(session: &Session) -> Option<String> {
    let MonitorView::Listening(_) = session.monitor() else {
        return None;
    };
    let (main, monitor) = (session.stats()?, session.monitor_stats()?);
    Some(tf!(
        "~{:.0} ms từ micro (riêng nhánh này {:.0})",
        "~{:.0} ms from the mic ({:.0} in this branch)",
        main.monitor_latency(monitor).total(),
        monitor.monitor_branch_ms()
    ))
}

pub fn state_color(session: &Session, p: &Palette) -> Color32 {
    match session.monitor() {
        MonitorView::Off => p.weak,
        MonitorView::Opening => p.warn,
        MonitorView::Listening(_) => p.good,
        MonitorView::Failed(_) => p.error,
    }
}

fn state_badge(ui: &mut Ui, session: &Session) -> Response {
    let color = state_color(session, &pal(ui.ctx()));
    badge(ui, state_label(session), color)
}

/// Chỉ có khi dễ hiểu nhầm nhất: đang nghe thấy mình trong khi Discord không nhận gì.
pub fn mute_note(session: &Session) -> Option<&'static str> {
    (session.monitor().is_on() && session.config.muted).then(|| {
        t!(
            "Discord đang Mute, chỉ bạn nghe",
            "Discord is muted, only you hear this"
        )
    })
}

/// Chữ trên nút nghe thử và lời giải thích của nó, theo việc nút sẽ làm lúc này.
pub fn button_words(session: &Session) -> (&'static str, &'static str) {
    if session.monitor().is_on() {
        (
            t!("Dừng nghe", "Stop listening"),
            t!(
                "Tắt tiếng trong tai nghe. Tiếng gửi Discord không đổi",
                "Stops the sound in your headphones. Discord is not affected"
            ),
        )
    } else if session.is_active() {
        (
            t!("Nghe thử", "Listen"),
            t!(
                "Nghe tiếng sau NineVox trong tai nghe",
                "Hear the processed sound in your headphones"
            ),
        )
    } else {
        (
            t!("Nghe thử", "Listen"),
            t!(
                "Start đường tiếng rồi nghe trong tai nghe. Discord cũng sẽ nhận tiếng, trừ khi đang Mute",
                "Starts the audio, then plays it in your headphones. Discord receives it too, unless muted"
            ),
        )
    }
}

fn mute_hint(ui: &mut Ui, session: &Session) {
    let text = match (session.monitor().is_on(), session.config.muted) {
        (true, true) => t!(
            "Mic gửi Discord đang Mute: người khác không nghe thấy bạn. Tai nghe vẫn có tiếng để bạn chỉnh.",
            "Your mic to Discord is muted: nobody else hears you. You still hear yourself here to adjust the sound."
        ),
        (true, false) => t!(
            "Discord cũng đang nhận tiếng này. Bấm Mute nếu chỉ muốn tự nghe; Mute không tắt nghe thử.",
            "Discord is receiving this too. Press Mute to hear it alone; Mute does not stop listening."
        ),
        (false, _) => t!(
            "Nghe đúng tiếng sẽ gửi đi, sau A/B, Output gain và limiter. Mute chỉ tắt tiếng gửi Discord, không tắt nghe thử.",
            "Hear exactly what is sent, after A/B, output gain, and limiter. Mute only silences Discord, not this."
        ),
    };
    hint(ui, text);
}

fn error_text(ui: &mut Ui, session: &Session) {
    if let MonitorView::Failed(e) = session.monitor() {
        let color = pal(ui.ctx()).error;
        ui.add(eframe::egui::Label::new(small(format!("{e}.")).color(color)).wrap());
    }
}

fn warning(ui: &mut Ui, text: impl Into<String>) {
    let color = pal(ui.ctx()).warn;
    ui.horizontal_top(|ui| {
        icon(ui, Icon::Warning, 16.0, color);
        hint(ui, text);
    });
}

impl NineVoxApp {
    fn monitor_button(&mut self, ui: &mut Ui) {
        let on = self.session.monitor().is_on();
        let (look, symbol) = if on {
            (Look::Filled(pal(ui.ctx()).good), Icon::Stop)
        } else {
            (Look::Primary, Icon::Headphones)
        };
        let (text, tip) = button_words(&self.session);
        if button(ui, look, symbol, text).on_hover_text(tip).clicked() {
            self.session.set_monitor(!on);
        }
    }

    fn monitor_controls(&mut self, ui: &mut Ui) {
        let list = self.session.devices().outputs.clone();
        let output = self.session.config.output.as_ref().map(|d| d.id.clone());
        let monitor = &mut self.session.config.monitor;
        device_combo(
            ui,
            t!("Tai nghe để nghe thử", "Headphones to listen with"),
            &list,
            &mut monitor.device,
            |device| match monitor_block(device, output.as_deref(), &list) {
                Some(block) => DeviceChoice::Blocked(block.reason()),
                None if device.is_software() == Some(true) => DeviceChoice::Virtual,
                None => DeviceChoice::Allowed,
            },
        );
        let tip = t!(
            "Chỉ đổi tiếng bạn tự nghe. Tiếng gửi Discord/OBS và file ghi giữ nguyên. Vạch nhỏ là 0 dB, đúng mức gửi đi; bên phải vạch là phần tăng thêm",
            "Only changes what you hear. Discord, OBS, and recordings stay the same. The small mark is 0 dB, the level being sent; anything to its right is extra boost"
        );
        let label = t!("Âm lượng nghe", "Listening volume");
        boost_slider(ui, label, tip, &mut monitor.volume_db, MONITOR_DB_RANGE);
        // So theo số đang hiện, để không có câu "tăng thêm 0 dB".
        let shown = monitor.volume_db.round();
        if shown > 0.0 {
            warning(
                ui,
                tf!(
                    "Đang tăng thêm {shown:.0} dB, chỉ ở tai nghe. Tiếng có thể rất lớn, và loa ngoài càng dễ hú.",
                    "Boosted by {shown:.0} dB, in your headphones only. It can get very loud, and speakers howl more easily."
                ),
            );
        }
    }

    fn feedback_warning(ui: &mut Ui) {
        warning(
            ui,
            t!(
                "Hãy đeo tai nghe. Loa ngoài có thể gây hú hoặc vang vì micro thu lại tiếng.",
                "Wear headphones. Speakers can cause howling or echo because the mic picks them up."
            ),
        );
    }

    /// Thẻ đầy đủ ở Tổng quan.
    pub(super) fn monitor_card(&mut self, ui: &mut Ui) {
        let title = t!("Nghe thử trực tiếp", "Listen live");
        card_with(
            ui,
            Icon::Headphones,
            title,
            self,
            |ui, app| _ = state_badge(ui, &app.session),
            |ui, app| {
                app.monitor_button(ui);
                if let Some(text) = mute_note(&app.session) {
                    badge(ui, text, pal(ui.ctx()).error);
                }
                error_text(ui, &app.session);
                app.monitor_controls(ui);
                if let Some(text) = latency_text(&app.session) {
                    fact(ui, t!("Độ trễ tai nghe", "Headphone latency"), text);
                }
                mute_hint(ui, &app.session);
                Self::feedback_warning(ui);
            },
        );
    }

    /// Thẻ ở trang Thiết bị. Đổi được cả khi đang chạy.
    pub(super) fn monitor_device_card(&mut self, ui: &mut Ui) {
        card_with(
            ui,
            Icon::Headphones,
            t!("Tai nghe nghe thử", "Listening device"),
            self,
            |ui, app| _ = state_badge(ui, &app.session),
            |ui, app| {
                app.monitor_controls(ui);
                error_text(ui, &app.session);
                hint(
                    ui,
                    t!(
                        "Đổi được khi đang chạy, đường gửi Discord không bị ngắt. Nút Nghe thử ở cạnh dưới cửa sổ, trang nào cũng có.",
                        "Can be changed while running without interrupting Discord. The Listen button is at the bottom of the window on every page."
                    ),
                );
                Self::feedback_warning(ui);
            },
        );
    }
}
