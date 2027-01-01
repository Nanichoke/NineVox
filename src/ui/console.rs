//! Mép trước của bàn phòng thu: ở giữa là Nghe thử, dưới nó A/B và Mute liền nhau; Profile ở góc trái, Chẩn đoán ở góc
//! phải. Trang nào cũng có, cùng một chỗ, nên mở phần chỉnh của món nào thì các nút này vẫn trong tầm tay.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Painter, Popup, Rect, Response, Role, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, text::LayoutJob, text::TextWrapping,
    vec2,
};

use super::icons::{self, Icon};
use super::monitor::{button_words, mute_note, state_color, state_label};
use super::theme::{desk_edge, desk_top, on, pal, semibold};
use super::widgets::focus_ring;
use super::{NineVoxApp, Page};
use crate::audio::engine::Status;
use crate::i18n::{t, tf};
use crate::session::{MonitorView, ProfileState};

/// Cỡ của các nút. Cụm A/B và Mute luôn đủ rộng; hai nút ở góc nhường chỗ cho cụm đó khi cửa sổ hẹp.
#[derive(Clone, Copy)]
struct Size {
    ab: Vec2,
    /// Rộng nhất của nút ở góc.
    corner: Vec2,
    mute: Vec2,
    listen: Vec2,
    font: f32,
    pad: f32,
}

const COMPACT: Size = Size {
    ab: vec2(164.0, 42.0),
    corner: vec2(200.0, 42.0),
    mute: vec2(172.0, 50.0),
    listen: vec2(150.0, 30.0),
    font: 14.0,
    pad: 8.0,
};

const LARGE: Size = Size {
    ab: vec2(206.0, 52.0),
    corner: vec2(206.0, 52.0),
    mute: vec2(232.0, 66.0),
    listen: vec2(178.0, 36.0),
    font: 15.5,
    pad: 11.0,
};

const GAP: f32 = 8.0;
/// Từ nút ở góc tới mép cửa sổ; bằng lề của header.
const EDGE: f32 = 16.0;

fn size(large: bool) -> Size {
    if large { LARGE } else { COMPACT }
}

pub fn height(large: bool) -> f32 {
    let s = size(large);
    s.listen.y + s.mute.y + GAP + 2.0 * s.pad
}

/// Chữ một dòng, rút gọn bằng "…" khi dài hơn `width`. Trả về vùng chữ chiếm.
pub fn line(
    painter: &Painter,
    at: egui::Pos2,
    anchor: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> Rect {
    let mut job = LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width);
    let galley = painter.layout_job(job);
    let rect = anchor.anchor_size(at, galley.size());
    painter.galley(rect.min, galley, color);
    rect
}

pub fn text_width(painter: &Painter, text: &str, font: FontId) -> f32 {
    let galley = painter.layout_no_wrap(text.into(), font, Color32::PLACEHOLDER);
    galley.size().x
}

/// Nền của một phím: đang bật thì tô `lit`, không thì như nút thường. Trả về màu chữ trên nó.
fn key(ui: &Ui, rect: Rect, response: &Response, lit: Option<Color32>, radius: f32) -> Color32 {
    let p = pal(ui.ctx());
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let (fill, over, ink) = match lit {
        Some(c) => (c, c.lerp_to_gamma(on(c), 0.14), on(c)),
        None => (p.button, p.button_hover, p.text),
    };
    let mut fill = fill.lerp_to_gamma(over, hover);
    if response.is_pointer_button_down_on() {
        fill = fill.lerp_to_gamma(p.text, 0.1);
    }
    let painter = ui.painter();
    painter.rect_filled(rect, radius, fill);
    let edge = Stroke::new(1.0, if lit.is_some() { fill } else { p.control_line });
    painter.rect_stroke(rect, radius, edge, StrokeKind::Inside);
    focus_ring(ui, response, radius as u8);
    ink
}

fn press(ui: &Ui, rect: Rect, id: &str, label: &str, on: Option<bool>) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    response.widget_info(|| match on {
        Some(on) => WidgetInfo::selected(Role::Button, true, on, label),
        None => WidgetInfo::labeled(Role::Button, true, label),
    });
    response.on_hover_cursor(CursorIcon::PointingHand)
}

impl NineVoxApp {
    pub(super) fn console(&mut self, ui: &mut Ui, large: bool) {
        let s = size(large);
        let p = pal(ui.ctx());
        let area = ui.max_rect();
        let painter = ui.painter();
        // Cạnh bàn: một nét sáng trên cùng, để thấy mặt bàn gập xuống ở đây.
        painter.rect_filled(area, 0.0, desk_edge(&p));
        let lip = Rect::from_min_size(area.min, vec2(area.width(), 3.0));
        painter.rect_filled(lip, 0.0, desk_top(&p));
        painter.hline(area.x_range(), area.top(), Stroke::new(1.0, p.line));

        let x = area.center().x;
        let listen = Rect::from_center_size(
            pos2(x, area.top() + s.pad + 2.0 + s.listen.y / 2.0),
            s.listen,
        );
        self.listen_key(ui, listen, s, area);
        let y = listen.bottom() + GAP - 2.0 + s.mute.y / 2.0;
        let middle = vec2(s.ab.x + GAP + s.mute.x, s.mute.y);
        let middle = Rect::from_center_size(pos2(x, y), middle);
        let ab = Rect::from_center_size(pos2(middle.left() + s.ab.x / 2.0, y), s.ab);
        let mute = Rect::from_center_size(pos2(middle.right() - s.mute.x / 2.0, y), s.mute);
        let room = middle.left() - area.left() - EDGE - GAP;
        let corner = vec2(s.corner.x.min(room), s.corner.y);
        let at = |x: f32| Rect::from_center_size(pos2(x, y), corner);
        let profile = at(area.left() + EDGE + corner.x / 2.0);
        let diagnostics = at(area.right() - EDGE - corner.x / 2.0);
        self.profile_key(ui, profile, s);
        self.ab_keys(ui, ab, s);
        self.mute_key(ui, mute, s);
        self.diagnostics_key(ui, diagnostics, s);
    }

    /// Bên trái nút là trạng thái nghe thử, bên phải là điều dễ hiểu nhầm hoặc lỗi.
    fn listen_key(&mut self, ui: &mut Ui, rect: Rect, s: Size, area: Rect) {
        let p = pal(ui.ctx());
        let listening = self.session.monitor().is_on();
        let (text, tip) = button_words(&self.session);
        let state = state_label(&self.session);
        let label = format!("{text}: {state}");
        let response = press(ui, rect, "listen", &label, Some(listening));
        let ink = key(
            ui,
            rect,
            &response,
            listening.then_some(p.good),
            rect.height() / 2.0,
        );
        let painter = ui.painter();
        let icon = if listening {
            Icon::Stop
        } else {
            Icon::Headphones
        };
        icon_and_text(painter, rect, icon, text, s.font, ink);

        let font = FontId::proportional(12.5);
        let y = rect.center().y;
        let color = state_color(&self.session, &p);
        let lamp = pos2(rect.left() - 14.0, y);
        painter.circle(
            lamp,
            4.5,
            if listening { color } else { p.sunken },
            Stroke::new(1.5, color),
        );
        let room = rect.left() - 26.0 - (area.left() + 12.0);
        let at = pos2(lamp.x - 10.0, y);
        line(
            painter,
            at,
            Align2::RIGHT_CENTER,
            state,
            font.clone(),
            color,
            room,
        );
        let error = match self.session.monitor() {
            MonitorView::Failed(e) => Some(e.to_string()),
            _ => mute_note(&self.session).map(String::from),
        };
        if let Some(error) = error {
            let at = pos2(rect.right() + 10.0, y);
            let room = area.right() - 12.0 - at.x;
            let shown = line(
                painter,
                at,
                Align2::LEFT_CENTER,
                &error,
                font,
                p.error,
                room,
            );
            let id = ui.scope_id().with("listen-note");
            ui.interact(shown, id, Sense::hover()).on_hover_text(&error);
        }
        if response.on_hover_text(tip).clicked() {
            self.session.set_monitor(!listening);
        }
    }

    fn ab_keys(&mut self, ui: &mut Ui, rect: Rect, s: Size) {
        let p = pal(ui.ctx());
        ui.painter().rect_filled(rect, 12.0, p.sunken);
        ui.painter().rect_stroke(
            rect,
            12.0,
            Stroke::new(1.0, p.control_line),
            StrokeKind::Inside,
        );
        let bypass = self.session.config.bypass;
        let inner = rect.shrink(4.0);
        let half = vec2((inner.width() - 4.0) / 2.0, inner.height());
        let mut chosen = None;
        for (side, letter, word, center) in [
            (
                true,
                "A",
                t!("Gốc", "Original"),
                inner.left() + half.x / 2.0,
            ),
            (
                false,
                "B",
                t!("Đã xử lý", "Processed"),
                inner.right() - half.x / 2.0,
            ),
        ] {
            let area = Rect::from_center_size(pos2(center, inner.center().y), half);
            let active = bypass == side;
            let label = format!("{letter} · {word}");
            let response = press(ui, area, letter, &label, Some(active));
            let hover = ui
                .ctx()
                .animate_bool_responsive(response.id, response.hovered());
            let (fill, ink) = if active {
                (p.accent, p.on_accent)
            } else {
                (p.sunken.lerp_to_gamma(p.button_hover, hover), p.weak)
            };
            let painter = ui.painter();
            painter.rect_filled(area, 9.0, fill);
            focus_ring(ui, &response, 9);
            let letter_at = pos2(center, area.top() + area.height() * 0.32);
            let font = semibold(s.font + 1.5);
            painter.text(letter_at, Align2::CENTER_CENTER, letter, font, ink);
            let word_at = pos2(center, area.bottom() - area.height() * 0.26);
            let font = FontId::proportional(12.0);
            painter.text(word_at, Align2::CENTER_CENTER, word, font, ink);
            let tip = t!(
                "So tiếng gốc với tiếng đã xử lý, cùng độ trễ và Output gain. Người nghe cũng nghe thấy thay đổi.",
                "Compare original and processed audio at the same latency and output gain. Listeners hear the change too."
            );
            if response.on_hover_text(tip).clicked() {
                chosen = Some(side);
            }
        }
        if let Some(side) = chosen.filter(|side| *side != bypass) {
            self.session.set_bypass(side);
        }
    }

    fn mute_key(&mut self, ui: &mut Ui, rect: Rect, s: Size) {
        let p = pal(ui.ctx());
        let muted = self.session.config.muted;
        let running = matches!(self.session.status(), Status::Running { .. });
        let (icon, text) = if muted {
            (Icon::MicOff, t!("Đang tắt mic", "Muted"))
        } else {
            (Icon::Mic, "Mute")
        };
        // Chưa chạy thì không nói mic đang mở: lúc đó không có tiếng nào được gửi.
        let state = match (muted, running) {
            (true, _) => t!("bấm để mở mic lại", "click to unmute"),
            (false, true) => t!("mic đang mở", "mic is live"),
            (false, false) => t!("mic không bị tắt", "mic is not muted"),
        };
        let tip = if muted {
            t!("Bấm để mở mic lại", "Click to unmute")
        } else {
            t!("Tắt mic", "Mute the microphone")
        };
        let label = format!("{text}: {state}");
        let response = press(ui, rect, "mute", &label, Some(muted));
        let ink = key(ui, rect, &response, muted.then_some(p.error), 14.0);
        let painter = ui.painter();
        let upper = Rect::from_center_size(
            pos2(rect.center().x, rect.top() + rect.height() * 0.38),
            vec2(rect.width(), 22.0),
        );
        icon_and_text(painter, upper, icon, text, s.font + 3.5, ink);
        let at = pos2(rect.center().x, rect.bottom() - rect.height() * 0.24);
        let color = if muted { ink } else { p.weak };
        let font = FontId::proportional(12.0);
        painter.text(at, Align2::CENTER_CENTER, state, font, color);
        if response.on_hover_text(tip).clicked() {
            self.session.set_muted(!muted);
        }
    }

    fn diagnostics_key(&mut self, ui: &mut Ui, rect: Rect, s: Size) {
        let page = Page::Diagnostics;
        let here = self.page == page;
        let response = press(ui, rect, "diagnostics", page.title(), Some(here));
        let ink = key(ui, rect, &response, None, 12.0);
        let painter = ui.painter();
        icon_and_text(painter, rect, page.icon(), page.title(), s.font, ink);
        if here {
            // Cùng dấu với trang đang mở trên header.
            let at = pos2(rect.center().x, rect.bottom() - 2.5);
            let mark = Rect::from_center_size(at, vec2(rect.width() - 28.0, 3.0));
            painter.rect_filled(mark, 1.5, pal(ui.ctx()).mark);
        }
        let tip = t!(
            "Mở số liệu đường tiếng và nút chép báo cáo",
            "Open the audio path figures and the Copy report button"
        );
        if response.on_hover_text(tip).clicked() {
            self.open_page(page);
        }
    }

    /// Start/Stop trên màn hình của bàn. Chưa chọn thiết bị thì nút mờ và không làm gì.
    pub(super) fn stream_key(&mut self, ui: &Ui, rect: Rect, font: f32) {
        let active = self.session.is_active();
        let usable = active || self.session.can_start();
        let (icon, text) = if active {
            (Icon::Stop, "Stop")
        } else {
            (Icon::Play, "Start")
        };
        let response = ui.interact(rect, ui.scope_id().with("stream"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, usable, text));
        let p = pal(ui.ctx());
        if !usable {
            let painter = ui.painter();
            let radius = rect.height() / 2.0;
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, p.control_line),
                StrokeKind::Inside,
            );
            icon_and_text(painter, rect, icon, text, font, p.weak);
            response.on_hover_text(t!(
                "Chọn micro và đầu ra ở trang Thiết bị trước",
                "Select a microphone and output on the Devices page first"
            ));
            return;
        }
        let lit = (!active).then_some(p.accent);
        let ink = key(ui, rect, &response, lit, rect.height() / 2.0);
        icon_and_text(ui.painter(), rect, icon, text, font, ink);
        let tip = if active {
            t!("Dừng đường tiếng", "Stop the audio")
        } else {
            t!("Chạy đường tiếng", "Run the audio")
        };
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        if response.on_hover_text(tip).clicked() {
            self.session.toggle_stream();
        }
    }

    /// Tên profile đang dùng. Tên dài thì rút gọn, còn dấu `*` của profile đã sửa luôn thấy.
    fn profile_key(&mut self, ui: &mut Ui, rect: Rect, s: Size) {
        let p = pal(ui.ctx());
        let (name, state, modified) = match self.session.profile_state() {
            ProfileState::None => (
                t!("Chưa lưu", "Not saved").to_owned(),
                t!(
                    "thông số chưa lưu thành profile",
                    "these settings are not saved as a profile"
                ),
                false,
            ),
            ProfileState::Saved(p) => (
                p.name.clone(),
                t!("profile đang dùng", "current profile"),
                false,
            ),
            ProfileState::Modified(p) => (
                p.name.clone(),
                t!(
                    "đã sửa, chưa lưu vào profile",
                    "edited, not saved to the profile"
                ),
                true,
            ),
        };
        let tip = format!("{name}: {state}");
        let label = format!("Profile. {tip}");
        let response = press(ui, rect, "profile", &label, None);
        let ink = key(ui, rect, &response, None, 12.0);
        let painter = ui.painter();
        let left = rect.left() + 14.0;
        let more = Rect::from_center_size(
            pos2(rect.right() - 19.0, rect.center().y),
            Vec2::splat(16.0),
        );
        icons::paint(painter, more, Icon::More, p.weak);
        let at = pos2(left, rect.top() + rect.height() * 0.29);
        let font = FontId::proportional(12.0);
        painter.text(at, Align2::LEFT_CENTER, "Profile", font, p.weak);
        let star = if modified { 12.0 } else { 0.0 };
        let shown = line(
            painter,
            pos2(left, rect.bottom() - rect.height() * 0.31),
            Align2::LEFT_CENTER,
            &name,
            semibold(s.font),
            ink,
            more.left() - 6.0 - star - left,
        );
        if modified {
            let at = pos2(shown.right() + 3.0, shown.center().y);
            painter.text(at, Align2::LEFT_CENTER, "*", semibold(s.font + 1.0), p.warn);
        }

        let mut chosen = None;
        let mut manage = false;
        let active = self.session.config.active_profile;
        Popup::menu(&response)
            .width(rect.width())
            .gap(6.0)
            .show(|ui| {
                ui.set_max_width(280.0);
                ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for profile in &self.session.config.profiles {
                        let text = egui::RichText::new(&profile.name);
                        let row = ui.selectable_label(active == Some(profile.id), text);
                        if row.clicked() {
                            chosen = Some(profile.id);
                        }
                    }
                });
                ui.separator();
                let text = t!("Quản lý profile…", "Manage profiles…");
                manage = ui.selectable_label(false, text).clicked();
            });
        let hint = tf!(
            "{tip}. Bấm để chọn profile khác.",
            "{tip}. Click to choose another profile."
        );
        if !Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response)) {
            response.on_hover_text(hint);
        }
        if let Some(name) = chosen.and_then(|id| self.session.apply_profile(id)) {
            self.profile_applied(&name);
        }
        if manage {
            self.open_page(Page::Profiles);
        }
    }
}

/// Icon và chữ đứng giữa `rect`.
fn icon_and_text(painter: &Painter, rect: Rect, icon: Icon, text: &str, font: f32, color: Color32) {
    let side = font * 1.2;
    let galley = painter.layout_no_wrap(text.into(), semibold(font), color);
    let left = rect.center().x - (side + 7.0 + galley.size().x) / 2.0;
    let area = Rect::from_center_size(pos2(left + side / 2.0, rect.center().y), Vec2::splat(side));
    icons::paint(painter, area, icon, color);
    let at = pos2(left + side + 7.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(at, galley, color);
}
