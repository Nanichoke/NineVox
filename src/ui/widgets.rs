//! Các mẩu giao diện dùng chung. Mọi control bấm được đều nhận focus bàn phím và vẽ viền focus.

use std::ops::RangeInclusive;

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Painter, Rect, Response,
    RichText, Role, Sense, Stroke, StrokeKind, TextStyle, TextWrapMode, Ui, Vec2, WidgetInfo,
    WidgetText, pos2, style::HandleShape, vec2,
};

use super::icons::{self, Icon};
use super::theme::{Palette, on, pal, semibold};
use crate::audio::stats::signed_whole;
use crate::i18n::{t, tf};
use crate::meters::METER_FLOOR_DB;
use crate::setup::{Alert, Fix, Level};

pub fn strong(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(semibold(size))
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.5)
}

/// Dòng giải thích phụ, tự xuống dòng.
pub fn hint(ui: &mut Ui, text: impl Into<String>) {
    let color = pal(ui.ctx()).weak;
    ui.add(egui::Label::new(small(text).color(color)).wrap());
}

pub fn icon(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    icons::paint(ui.painter(), rect, icon, color);
    response
}

/// Thẻ nội dung: icon, tiêu đề, phần bên phải tiêu đề, rồi thân.
pub fn card_with<S, R>(
    ui: &mut Ui,
    symbol: Icon,
    title: &str,
    state: &mut S,
    aside: impl FnOnce(&mut Ui, &mut S),
    body: impl FnOnce(&mut Ui, &mut S) -> R,
) -> R {
    let p = pal(ui.ctx());
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(14)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon(ui, symbol, 18.0, p.accent_text);
                ui.label(strong(title, 15.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| aside(ui, state));
            });
            ui.add_space(2.0);
            // Cột của egui giãn chữ đều hai bên, để lại khoảng trống giữa các từ; `vertical` thì không.
            ui.vertical(|ui| body(ui, state)).inner
        })
        .inner
}

pub fn card<R>(ui: &mut Ui, symbol: Icon, title: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    card_with(ui, symbol, title, &mut (), |_, ()| {}, |ui, ()| body(ui))
}

/// Chia cột khi đủ rộng, xếp dọc khi hẹp. `cols[i % cols.len()]` là chỗ cho mục thứ `i`.
pub fn columns(ui: &mut Ui, count: usize, min_width: f32, add: impl FnOnce(&mut [Ui])) {
    let fits = (ui.available_width() / min_width) as usize;
    ui.columns(count.min(fits.max(1)), add);
}

pub fn focus_ring(ui: &Ui, response: &Response, radius: u8) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(radius + 2),
            Stroke::new(2.0, pal(ui.ctx()).mark),
            StrokeKind::Outside,
        );
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Normal,
    /// Hành động chính của trang.
    Primary,
    /// Không nền cho tới khi rê chuột vào.
    Quiet,
    /// Đang bật, tô bằng màu trạng thái.
    Filled(Color32),
}

/// Nút có icon và/hoặc chữ. Nút chỉ có icon phải đi kèm `on_hover_text`; xem `icon_button`.
pub fn button_sized(
    ui: &mut Ui,
    look: Look,
    symbol: Option<Icon>,
    text: &str,
    min: Vec2,
) -> Response {
    let p = pal(ui.ctx());
    let pad = if text.is_empty() { 7.0 } else { 11.0 };
    let icon_side = if symbol.is_some() { 16.0 } else { 0.0 };
    let gap = if symbol.is_some() && !text.is_empty() {
        7.0
    } else {
        0.0
    };
    let galley = WidgetText::from(text).into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Button,
    );
    let inner = vec2(
        icon_side + gap + galley.size().x,
        galley.size().y.max(icon_side),
    );
    let size = (inner + vec2(pad * 2.0, 12.0))
        .max(min)
        .max(vec2(0.0, 30.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    if ui.is_rect_visible(rect) {
        let hover = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered());
        let (fill, over) = match look {
            Look::Normal => (p.button, p.button_hover),
            Look::Primary => (p.accent, p.accent.lerp_to_gamma(on(p.accent), 0.14)),
            Look::Quiet => (Color32::TRANSPARENT, p.button),
            Look::Filled(c) => (c, c.lerp_to_gamma(on(c), 0.14)),
        };
        let mut fill = fill.lerp_to_gamma(over, hover);
        if response.is_pointer_button_down_on() {
            fill = fill.lerp_to_gamma(p.text, 0.1);
        }
        let color = match look {
            Look::Normal | Look::Quiet => p.text,
            Look::Primary => p.on_accent,
            Look::Filled(c) => on(c),
        };
        let painter = ui.painter();
        painter.rect_filled(rect, 9.0, fill);
        if look == Look::Normal {
            painter.rect_stroke(rect, 9.0, Stroke::new(1.0, p.line), StrokeKind::Inside);
        }
        let mut x = rect.center().x - inner.x / 2.0;
        if let Some(symbol) = symbol {
            let area = Rect::from_center_size(
                pos2(x + icon_side / 2.0, rect.center().y),
                Vec2::splat(icon_side),
            );
            icons::paint(painter, area, symbol, color);
            x += icon_side + gap;
        }
        painter.galley(
            pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        focus_ring(ui, &response, 9);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn button(ui: &mut Ui, look: Look, symbol: impl Into<Option<Icon>>, text: &str) -> Response {
    button_sized(ui, look, symbol.into(), text, Vec2::ZERO)
}

/// Nút chỉ có icon, luôn có tooltip nói rõ nó làm gì.
pub fn icon_button(ui: &mut Ui, look: Look, symbol: Icon, tooltip: &str) -> Response {
    button_sized(ui, look, Some(symbol), "", Vec2::ZERO).on_hover_text(tooltip)
}

pub fn reset_button(ui: &mut Ui) -> bool {
    button(ui, Look::Quiet, Icon::Reset, t!("Mặc định", "Defaults"))
        .on_hover_text(t!(
            "Khôi phục mặc định cho phần này. Bấm Hoàn tác để quay lại.",
            "Reset this section to defaults. Press Undo to go back."
        ))
        .clicked()
}

/// Nhóm nút chọn một. Trả về `true` khi người dùng bấm một mục (kể cả mục đang chọn).
pub fn segmented<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) -> bool {
    let p = pal(ui.ctx());
    let mut clicked = false;
    // Trong hàng xếp từ phải sang, phần tử thêm trước nằm bên phải; đảo lại để giữ thứ tự đọc.
    let mut order: Vec<_> = items.iter().collect();
    if ui.layout().prefer_right_to_left() {
        order.reverse();
    }
    Frame::new()
        .fill(p.sunken)
        .corner_radius(11)
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
            ui.horizontal_wrapped(|ui| {
                for (item, text) in order {
                    let look = if value == item {
                        Look::Primary
                    } else {
                        Look::Quiet
                    };
                    if button(ui, look, None, text).clicked() {
                        *value = *item;
                        clicked = true;
                    }
                }
            });
        });
    clicked
}

/// Công tắc gạt kèm nhãn; bấm vào nhãn cũng được.
pub fn toggle(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let p = pal(ui.ctx());
    let track = vec2(38.0, 21.0);
    let gap = if label.is_empty() { 0.0 } else { 10.0 };
    let room = (ui.available_width() - track.x - gap).max(60.0);
    let galley =
        WidgetText::from(label).into_galley(ui, Some(TextWrapMode::Wrap), room, TextStyle::Body);
    let size = vec2(track.x + gap + galley.size().x, galley.size().y.max(28.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let checked = *value;
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), checked, label));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(response.id, checked);
        let area = Rect::from_min_size(pos2(rect.left(), rect.center().y - track.y / 2.0), track);
        let painter = ui.painter();
        painter.rect_filled(area, 11.0, p.sunken.lerp_to_gamma(p.accent, t));
        let edge = p.control_line.lerp_to_gamma(p.accent, t);
        painter.rect_stroke(area, 11.0, Stroke::new(1.5, edge), StrokeKind::Inside);
        let x = egui::lerp(area.left() + 10.5..=area.right() - 10.5, t);
        let knob = p.control_line.lerp_to_gamma(p.on_accent, t);
        painter.circle_filled(pos2(x, area.center().y), 6.5, knob);
        let at = pos2(area.right() + gap, rect.center().y - galley.size().y / 2.0);
        painter.galley(at, galley, p.text);
        focus_ring(ui, &response, 8);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Nhãn, thanh trượt và ô số trên một hàng; hàng hẹp thì nhãn nằm trên. Bấm vào ô số để gõ.
pub fn slider(
    ui: &mut Ui,
    label: &str,
    tip: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
) {
    slider_with_effect(ui, label, tip, value, range, suffix, decimals, None);
}

/// Thanh dB đi qua 0: số dương có dấu cộng, và một vạch nhỏ ở 0 dB để thấy từ đâu là phần tăng thêm.
pub fn boost_slider(
    ui: &mut Ui,
    label: &str,
    tip: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
) {
    slider_row(ui, label, tip, value, range, " dB", 0, None, true);
}

/// Như `slider`, thêm ở cuối hàng tác động thật của giá trị, ví dụ "+4.0 dB".
#[allow(clippy::too_many_arguments)]
pub fn slider_with_effect(
    ui: &mut Ui,
    label: &str,
    tip: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
    effect: Option<&dyn Fn(f32) -> String>,
) {
    slider_row(
        ui, label, tip, value, range, suffix, decimals, effect, false,
    );
}

/// Tâm núm của thanh trượt ngang mà egui vẽ trong `rect`, khi giá trị là `at`. Núm không ra khỏi hai đầu nên khoảng
/// chạy hẹp hơn `rect`; egui không cho đọc số này nên phải tính lại theo cùng công thức.
fn slider_x(ui: &Ui, rect: Rect, range: &RangeInclusive<f32>, at: f32) -> f32 {
    let half_height = rect.height() / 2.5;
    let half_width = match ui.visuals().handle_shape {
        HandleShape::Circle => half_height,
        HandleShape::Rect { aspect_ratio } => half_height * aspect_ratio,
    };
    let t = (at - range.start()) / (range.end() - range.start());
    egui::lerp(rect.x_range().shrink(half_width), t)
}

#[allow(clippy::too_many_arguments)]
fn slider_row(
    ui: &mut Ui,
    label: &str,
    tip: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    suffix: &str,
    decimals: usize,
    effect: Option<&dyn Fn(f32) -> String>,
    boost: bool,
) {
    const VALUE_WIDTH: f32 = 84.0;
    const EFFECT_WIDTH: f32 = 62.0;
    // Các khoảng trải nhiều bậc độ lớn (ms) dễ chỉnh hơn theo thang log.
    let logarithmic = *range.start() > 0.0 && range.end() / range.start() > 20.0;
    let width = ui.available_width();
    let label_width = if width > 330.0 {
        (width * 0.34).min(150.0)
    } else {
        0.0
    };
    let title = |ui: &mut Ui| {
        let response = ui.add(egui::Label::new(label).truncate());
        if !tip.is_empty() {
            response.on_hover_text(tip);
        }
    };
    if label_width == 0.0 {
        title(ui);
    }
    ui.horizontal(|ui| {
        if label_width > 0.0 {
            let size = vec2(label_width, ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(label_width);
                title(ui);
            });
        }
        let gap = ui.spacing().item_spacing.x;
        let effect_width = effect.map_or(0.0, |_| EFFECT_WIDTH + gap);
        ui.spacing_mut().slider_width =
            (ui.available_width() - VALUE_WIDTH - effect_width).max(60.0);
        ui.spacing_mut().interact_size.x = VALUE_WIDTH - 12.0;
        let mut slider = egui::Slider::new(value, range.clone())
            .suffix(suffix)
            .fixed_decimals(decimals)
            .logarithmic(logarithmic)
            .trailing_fill(true);
        if boost {
            slider = slider.custom_formatter(|v, _| signed_whole(v));
        }
        let response = ui.add(slider);
        if boost {
            let height = ui
                .text_style_height(&TextStyle::Body)
                .max(ui.spacing().interact_size.y);
            let rail = Rect::from_min_size(
                pos2(
                    response.rect.left(),
                    response.rect.center().y - height / 2.0,
                ),
                vec2(ui.spacing().slider_width, height),
            );
            let mark = Stroke::new(1.5, pal(ui.ctx()).weak);
            let x = slider_x(ui, rail, &range, 0.0);
            for y in [
                rail.top() - 1.0..=rail.top() + 3.0,
                rail.bottom() - 3.0..=rail.bottom() + 1.0,
            ] {
                ui.painter().vline(x, y, mark);
            }
        }
        if let Some(effect) = effect {
            // Tính sau khi vẽ thanh nên luôn khớp với giá trị vừa kéo.
            let text = small(effect(*value)).color(pal(ui.ctx()).weak);
            let size = vec2(EFFECT_WIDTH, ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
                ui.set_min_width(EFFECT_WIDTH);
                ui.add(egui::Label::new(text).extend());
            });
        }
    });
}

/// Thanh đo mức tiếng có vùng màu, vạch RMS và đèn đỉnh giữ lại vài giây.
pub fn level_meter(ui: &mut Ui, label: &str, db: Option<f32>, rms_db: Option<f32>, alarm: bool) {
    let p = pal(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(strong(label, 14.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let lamp = if alarm { p.error } else { p.sunken };
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
            ui.painter()
                .circle(rect.center(), 5.0, lamp, Stroke::new(1.0, p.control_line));
            response.on_hover_text(t!(
                "Đèn đỏ: vừa chạm trần trong 3 giây qua",
                "Red light: hit the ceiling within the last 3 seconds"
            ));
            let text = match db {
                None => t!("chưa chạy", "not running").to_owned(),
                Some(db) if db <= METER_FLOOR_DB => {
                    tf!(
                        "dưới {METER_FLOOR_DB:.0} dB",
                        "below {METER_FLOOR_DB:.0} dB"
                    )
                }
                Some(db) => {
                    let rms = rms_db.map_or(String::new(), |v| format!(" · RMS {v:.0}"));
                    tf!("đỉnh {db:.0}{rms} dB", "peak {db:.0}{rms} dB")
                }
            };
            ui.label(small(text).color(p.weak));
        });
    });
    let size = vec2(ui.available_width(), 14.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    meter_bar(ui.painter(), rect, &p, p.sunken, db, rms_db);
}

/// Phần thanh của `level_meter`, cũng dùng cho màn hình trên bàn.
pub fn meter_bar(
    painter: &Painter,
    rect: Rect,
    p: &Palette,
    track: Color32,
    db: Option<f32>,
    rms_db: Option<f32>,
) {
    let radius = rect.height() / 2.0;
    painter.rect_filled(rect, radius, track);
    let x_of = |db: f32| {
        let t = ((db - METER_FLOOR_DB) / -METER_FLOOR_DB).clamp(0.0, 1.0);
        egui::lerp(rect.x_range(), t)
    };
    let shown = db.unwrap_or(METER_FLOOR_DB);
    // Mỗi vùng vẽ riêng nên phần xanh vẫn thấy khi đỉnh đã sang vùng đỏ.
    for (from, to, color) in [
        (METER_FLOOR_DB, -9.0, p.good),
        (-9.0, -1.0, p.warn),
        (-1.0, 0.0, p.error),
    ] {
        let end = shown.min(to);
        if end > from {
            let area = Rect::from_x_y_ranges(x_of(from)..=x_of(end), rect.y_range());
            let clip = painter.with_clip_rect(area.intersect(painter.clip_rect()));
            let whole = Rect::from_x_y_ranges(
                rect.left()..=x_of(shown).max(rect.left() + 8.0),
                rect.y_range(),
            );
            clip.rect_filled(whole, radius, color);
        }
    }
    if let Some(rms) = rms_db.filter(|_| db.is_some()) {
        painter.vline(x_of(rms), rect.y_range(), Stroke::new(2.0, p.text));
    }
    for tick in [-60.0, -40.0, -20.0, -9.0] {
        painter.vline(
            x_of(tick),
            rect.bottom() - 3.0..=rect.bottom(),
            Stroke::new(1.0, p.weak),
        );
    }
}

/// Thanh ngang có nhãn và số, `fraction` 0..1. `None` khi chưa có dữ liệu.
pub fn gauge(ui: &mut Ui, label: &str, reading: Option<(f32, String)>, color: Color32) {
    let p = pal(ui.ctx());
    ui.horizontal(|ui| {
        ui.label(label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let empty = t!("chưa có dữ liệu", "no data yet");
            let text = reading.as_ref().map_or(empty, |(_, text)| text);
            ui.label(small(text).color(p.weak));
        });
    });
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.5, p.sunken);
    if let Some((fraction, _)) = reading
        && fraction > 0.005
    {
        let mut fill = rect;
        fill.set_width((rect.width() * fraction.min(1.0)).max(7.0));
        ui.painter().rect_filled(fill, 3.5, color);
    }
}

/// Mức giảm (dB dương) của gate, compressor hoặc limiter; đầy thanh ở `full` dB.
pub fn reduction(ui: &mut Ui, label: &str, db: Option<f32>, full: f32) {
    let color = pal(ui.ctx()).accent_text;
    let reading = db.map(|db| (db / full, tf!("giảm {db:.1} dB", "reducing {db:.1} dB")));
    gauge(ui, label, reading, color);
}

/// Nhãn trạng thái nhỏ, bo tròn.
pub fn badge(ui: &mut Ui, text: &str, color: Color32) -> Response {
    Frame::new()
        .stroke(Stroke::new(1.2, color))
        .corner_radius(9)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(egui::Label::new(small(text).color(color)).extend());
        })
        .response
}

/// Hàng tên/giá trị trong bảng số liệu; giá trị dài tự xuống dòng.
pub fn fact(ui: &mut Ui, name: &str, value: impl Into<String>) {
    let p = pal(ui.ctx());
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        let name_width = (width * 0.36).clamp(110.0, 210.0);
        ui.allocate_ui_with_layout(vec2(name_width, 18.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(name_width);
            ui.add(egui::Label::new(RichText::new(name).color(p.weak)).wrap());
        });
        ui.add(egui::Label::new(value.into()).wrap());
    });
}

/// Hàng cảnh báo kèm nút dẫn tới chỗ sửa. Trả về `true` khi bấm nút.
pub fn alert_row(ui: &mut Ui, alert: &Alert) -> bool {
    let p = pal(ui.ctx());
    let color = match alert.level {
        Level::Warning => p.warn,
        Level::Error => p.error,
    };
    let text = match alert.fix {
        Fix::OpenDevices => t!("Mở Thiết bị", "Open Devices"),
        Fix::OpenOverview => t!("Chỉnh gain", "Adjust gain"),
        Fix::OpenSettings => t!("Mở Cài đặt", "Open Settings"),
        Fix::OpenVoice => t!("Mở Đổi giọng", "Open Voice changer"),
        Fix::CablePage => t!("Trang VB-CABLE", "VB-CABLE website"),
        Fix::Restart => t!("Khởi động lại", "Restart audio"),
    };
    let mut clicked = false;
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.5, color))
        .corner_radius(11)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon(ui, Icon::Warning, 18.0, color);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    clicked = button(ui, Look::Normal, None, text).clicked();
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(&alert.text).wrap());
                    });
                });
            });
        });
    clicked
}
