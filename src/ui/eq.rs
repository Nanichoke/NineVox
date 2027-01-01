//! Bảng EQ: lớp đơn giản, PEQ kéo thả, và phổ trực tiếp.

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Frame, Layout, Pos2, Rect, Sense, Shape,
    Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use super::NineVoxApp;
use super::controls::{self, FADERS, Hands, fader_y, tenths};
use super::desk::{draw_fader, focus};
use super::icons::Icon;
use super::theme::{Palette, on, pal, semibold};
use super::widgets::{
    Look, button, card_with, hint, icon_button, reset_button, segmented, slider_with_effect, toggle,
};
use crate::audio::stats::{SAMPLE_RATE, Scope, Stats};
use crate::dsp::filter::total_response_db;
use crate::dsp::settings::{
    BANDS, Band, BandKind, Eq, EqPreset, FLAT_BANDS, Tone, export_bands, import_bands, range,
};
use crate::i18n::{Text, t, text, tf};
use crate::platform::clipboard;
use crate::session::ResetScope;

const RANGE_DB: f32 = 18.0;
const SPECTRUM_FLOOR_DB: f32 = -100.0;
/// Bấm cách điểm band tối đa bấy nhiêu thì tính là chọn nó.
const GRAB: f32 = 24.0;
/// Cột hẹp nhất mà "High shelf" và "20000 Hz" vẫn hiện đủ.
const COLUMN: f32 = 90.0;
const COLUMN_FONT: f32 = 12.5;
const COLUMN_GAP: f32 = 5.0;
const COLUMN_MARGIN: f32 = 6.0;
/// Bề ngang nhỏ nhất để cả mười cột nằm trên một hàng.
pub(super) const ONE_ROW: f32 = BANDS as f32 * (COLUMN + COLUMN_GAP) - COLUMN_GAP;
const FADER_HEIGHT: f32 = 150.0;

pub struct EqPanel {
    selected: usize,
    /// Band đang kéo và khoảng lệch giữa con trỏ với tâm điểm lúc nhấn xuống, để điểm không nhảy.
    dragging: Option<(usize, Vec2)>,
    /// Ô dán JSON khi đang mở.
    import: Option<String>,
    message: Option<Result<Text, Text>>,
    spectrum: Vec<f32>,
}

impl Default for EqPanel {
    fn default() -> Self {
        Self {
            selected: 0,
            dragging: None,
            import: None,
            message: None,
            spectrum: vec![SPECTRUM_FLOOR_DB; Scope::LEN / 2],
        }
    }
}

impl NineVoxApp {
    pub(super) fn eq_page(&mut self, ui: &mut Ui) {
        let mut reset = false;
        let (panel, hands) = (&mut self.eq, &mut self.hands);
        card_with(
            ui,
            Icon::Eq,
            "EQ",
            &mut self.session,
            |ui, _| reset = reset_button(ui),
            |ui, session| {
                let eq = &mut session.config.dsp.eq;
                ui.horizontal_wrapped(|ui| {
                    ui.set_row_height(38.0);
                    toggle(ui, &mut eq.enabled, t!("Bật EQ", "Enable EQ"));
                    let layers = [
                        (false, t!("Đơn giản", "Simple")),
                        (true, t!("Nâng cao (PEQ)", "Advanced (PEQ)")),
                    ];
                    segmented(ui, &mut session.config.advanced_eq, &layers);
                });
                let advanced = session.config.advanced_eq;
                let mut eq = session.config.dsp.eq;
                panel.show(ui, &mut eq, advanced, session.stats(), hands);
                session.config.dsp.eq = eq;
            },
        );
        if reset {
            self.session.reset(ResetScope::Eq);
            self.toast(
                text!(
                    "Đã khôi phục mặc định EQ, kể cả PEQ chỉnh tay. Ctrl+Z để quay lại.",
                    "EQ reset to defaults, including the manual PEQ. Ctrl+Z to undo."
                ),
                false,
            );
        }
        self.dynamics(ui);
    }
}

impl EqPanel {
    fn show(
        &mut self,
        ui: &mut Ui,
        eq: &mut Eq,
        advanced: bool,
        stats: Option<&Stats>,
        hands: &mut Hands,
    ) {
        let mut preset = eq.preset;
        if segmented(ui, &mut preset, &EqPreset::ALL.map(|p| (p, p.label()))) {
            eq.select(preset);
        }
        if eq.preset != EqPreset::Custom && eq.tone != eq.preset.tone() {
            hint(
                ui,
                t!(
                    "Các thanh đã được chỉnh khác preset. Bấm lại tên preset để về giá trị gốc.",
                    "The sliders differ from the preset. Click the preset again to restore its values."
                ),
            );
        }
        self.update_spectrum(stats);
        self.graph(ui, eq, advanced);
        if advanced {
            self.band_columns(ui, eq, hands);
            self.json_tools(ui, eq);
        } else {
            simple(ui, eq);
        }
    }

    fn graph(&mut self, ui: &mut Ui, eq: &mut Eq, editable: bool) {
        let size = vec2(ui.available_width(), if editable { 270.0 } else { 160.0 });
        let sense = if editable {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        };
        let (response, painter) = ui.allocate_painter(size, sense);
        let rect = response.rect;
        let p = pal(ui.ctx());
        painter.rect_filled(rect, 10.0, p.sunken);
        let faint = Stroke::new(1.0, p.line);
        let font = FontId::proportional(11.0);
        for (freq, text) in [
            (50.0, "50"),
            (100.0, "100"),
            (200.0, "200"),
            (500.0, "500"),
            (1000.0, "1k"),
            (2000.0, "2k"),
            (5000.0, "5k"),
            (10_000.0, "10k"),
        ] {
            let x = x_of(rect, freq);
            painter.vline(x, rect.y_range(), faint);
            let at = pos2(x + 2.0, rect.bottom() - 2.0);
            painter.text(at, Align2::LEFT_BOTTOM, text, font.clone(), p.weak);
        }
        for db in [-12.0, -6.0, 0.0, 6.0, 12.0] {
            let y = y_of(rect, db);
            painter.hline(rect.x_range(), y, faint);
            let at = pos2(rect.left() + 2.0, y);
            let text = if db == 0.0 {
                "0".into()
            } else {
                format!("{db:+.0}")
            };
            painter.text(at, Align2::LEFT_BOTTOM, text, font.clone(), p.weak);
        }
        let painter = painter.with_clip_rect(rect);
        self.draw_spectrum(&painter, rect, &p);

        let mut bands = eq.bands();
        if editable {
            self.handle_drag(&response, rect, &mut bands, eq);
        }
        let points: Vec<Pos2> = (0..=240)
            .map(|i| {
                let x = egui::lerp(rect.x_range(), i as f32 / 240.0);
                let db = total_response_db(&bands, f64::from(freq_of(rect, x)));
                pos2(x, y_of(rect, db as f32))
            })
            .collect();
        let color = if eq.enabled { p.accent_text } else { p.weak };
        painter.add(Shape::line(points, Stroke::new(2.5, color)));
        if !editable {
            return;
        }
        if self.dragging.is_some() || response.hovered() {
            crosshair(
                ui,
                &painter,
                rect,
                &bands[self.selected],
                self.dragging.is_some(),
                &p,
            );
        }
        // Band đang bật nằm trên band đang tắt, band đang chọn nằm trên cùng.
        let mut order: Vec<usize> = (0..bands.len()).collect();
        order.sort_by_key(|&i| (i == self.selected, bands[i].enabled));
        for i in order {
            let band = &bands[i];
            let at = point_of(rect, band);
            let chosen = i == self.selected;
            let fill = match (band.enabled, chosen) {
                (_, true) => p.accent_text,
                (true, false) => p.button_hover,
                (false, false) => p.sunken,
            };
            let edge = if band.enabled { p.text } else { p.control_line };
            painter.circle(
                at,
                if chosen { 11.0 } else { 9.0 },
                fill,
                Stroke::new(1.5, edge),
            );
            let color = if chosen { on(fill) } else { edge };
            painter.text(at, Align2::CENTER_CENTER, i + 1, semibold(11.0), color);
        }
    }

    fn handle_drag(
        &mut self,
        response: &egui::Response,
        rect: Rect,
        bands: &mut [Band; BANDS],
        eq: &mut Eq,
    ) {
        if let Some(at) = response.interact_pointer_pos() {
            if response.drag_started() || response.clicked() {
                // Vị trí lúc nhấn xuống, trước khi chuột đi đủ xa để tính là kéo.
                let pressed = response
                    .ctx
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(at);
                let near = (0..BANDS)
                    .map(|i| (i, point_of(rect, &bands[i]).distance(pressed)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .filter(|(_, d)| *d < GRAB);
                if let Some((i, _)) = near {
                    self.selected = i;
                }
                self.dragging = near
                    .filter(|_| response.drag_started())
                    .map(|(i, _)| (i, point_of(rect, &bands[i]) - pressed));
            }
            if response.dragged()
                && let Some((i, offset)) = self.dragging
            {
                let at = at + offset;
                let band = &mut bands[i];
                band.enabled = true;
                band.freq = freq_of(rect, at.x).clamp(*range::FREQ.start(), *range::FREQ.end());
                // Số tròn vừa phải cho dễ đọc và dễ nhập lại.
                band.freq = if band.freq < 1000.0 {
                    band.freq.round()
                } else {
                    (band.freq / 10.0).round() * 10.0
                };
                if band.kind.has_gain() {
                    band.gain_db = (db_of(rect, at.y) * 10.0).round() / 10.0;
                }
                eq.edit_bands(*bands);
            }
        }
        if response.drag_stopped() {
            self.dragging = None;
        }
    }

    /// Mười band như mười cột của mixer. Hẹp quá thì thành hai dãy năm cột, nên không cột nào bị cắt hay phải cuộn ngang.
    fn band_columns(&mut self, ui: &mut Ui, eq: &mut Eq, hands: &mut Hands) {
        let before = eq.bands();
        let mut bands = before;
        let room = ui.available_width();
        let count = columns_per_row(room);
        let width = ((room + COLUMN_GAP) / count as f32 - COLUMN_GAP).floor();
        for (row, bank) in bands.chunks_mut(count).enumerate() {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = COLUMN_GAP;
                for (i, band) in (row * count..).zip(bank) {
                    ui.push_id(i, |ui| {
                        self.band_column(ui, i, band, width, eq.enabled, hands);
                    });
                }
            });
        }
        hint(
            ui,
            t!(
                "Kéo điểm trên biểu đồ hoặc cần Gain, hoặc bấm vào ô số để gõ. Sửa ở đây chuyển preset sang Custom.",
                "Drag points on the graph or the Gain faders, or click a number to type. Editing here switches the preset to Custom."
            ),
        );
        if bands != before {
            eq.edit_bands(bands);
        }
    }

    /// Một cột: số band và công tắc, cần Gain, rồi loại, tần số, gain, Q và nút đưa band về mặc định.
    fn band_column(
        &mut self,
        ui: &mut Ui,
        i: usize,
        band: &mut Band,
        width: f32,
        eq_on: bool,
        hands: &mut Hands,
    ) {
        let p = pal(ui.ctx());
        let n = i + 1;
        let chosen = self.selected == i;
        let frame = Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .stroke(Stroke::new(1.0, if chosen { p.mark } else { p.line }))
            .corner_radius(10)
            .inner_margin(COLUMN_MARGIN);
        let inner = width - frame.total_margin().sum().x;
        frame.show(ui, |ui| {
            ui.set_width(inner);
            let style = ui.style_mut();
            style.override_font_id = Some(FontId::proportional(COLUMN_FONT));
            let spacing = &mut style.spacing;
            spacing.item_spacing = vec2(4.0, 5.0);
            spacing.button_padding = vec2(5.0, 4.0);
            spacing.icon_width = 9.0;
            spacing.icon_spacing = 2.0;
            let field = vec2(inner, 27.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(chosen, n.to_string()).clicked() {
                        self.selected = i;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        toggle(ui, &mut band.enabled, "")
                            .on_hover_text(tf!("Bật/tắt band {n}", "Turn band {n} on/off"));
                    });
                });
                if gain_fader(ui, i, band, inner, eq_on, hands) {
                    self.selected = i;
                }
                egui::ComboBox::from_id_salt("kind")
                    .width(inner)
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .selected_text(band.kind.label())
                    .show_ui(ui, |ui| {
                        for kind in BandKind::ALL {
                            ui.selectable_value(&mut band.kind, kind, kind.label());
                        }
                    })
                    .response
                    .on_hover_text(tf!("Loại của band {n}", "Type of band {n}"));
                let speed = f64::from(band.freq) * 0.005;
                ui.add(
                    egui::DragValue::new(&mut band.freq)
                        .range(range::FREQ)
                        .speed(speed)
                        .max_decimals(0)
                        .suffix(" Hz")
                        .min_size(field),
                )
                .on_hover_text(tf!("Tần số của band {n}", "Frequency of band {n}"));
                ui.add_enabled(
                    band.kind.has_gain(),
                    egui::DragValue::new(&mut band.gain_db)
                        .range(range::GAIN)
                        .speed(0.05)
                        .custom_formatter(|v, _| tidy(v))
                        .suffix(" dB")
                        .min_size(field),
                )
                .on_hover_text(tf!("Gain của band {n}", "Gain of band {n}"));
                ui.add(
                    egui::DragValue::new(&mut band.q)
                        .range(range::Q)
                        .speed(0.01)
                        .fixed_decimals(2)
                        .prefix("Q ")
                        .min_size(field),
                )
                .on_hover_text(tf!("Q của band {n}", "Q of band {n}"));
                ui.vertical_centered(|ui| {
                    let tip = tf!("Đưa band {n} về mặc định", "Reset band {n}");
                    if icon_button(ui, Look::Quiet, Icon::Reset, &tip).clicked() {
                        *band = FLAT_BANDS[i];
                    }
                });
            });
        });
    }

    fn json_tools(&mut self, ui: &mut Ui, eq: &mut Eq) {
        ui.horizontal_wrapped(|ui| {
            let flatten = t!("Làm phẳng 10 band", "Flatten all 10 bands");
            if button(ui, Look::Normal, Icon::Reset, flatten).clicked() {
                eq.edit_bands(FLAT_BANDS);
            }
            if button(ui, Look::Normal, Icon::Copy, t!("Chép JSON", "Copy JSON")).clicked() {
                ui.ctx().copy_text(export_bands(&eq.bands()));
                self.message = Some(Ok(text!(
                    "Đã chép EQ vào clipboard.",
                    "EQ copied to the clipboard."
                )));
            }
            if button(
                ui,
                Look::Normal,
                Icon::Import,
                t!("Nhập JSON…", "Import JSON…"),
            )
            .clicked()
            {
                self.import = Some(String::new());
                self.message = None;
            }
        });
        if let Some(text) = &mut self.import {
            ui.add(
                egui::TextEdit::multiline(text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text(t!("Dán JSON EQ vào đây", "Paste EQ JSON here")),
            );
            let (mut apply, mut close) = (false, false);
            ui.horizontal_wrapped(|ui| {
                if button(ui, Look::Normal, Icon::Paste, t!("Dán", "Paste")).clicked() {
                    *text = clipboard::read().unwrap_or_default();
                }
                apply = button(ui, Look::Primary, None, t!("Áp dụng", "Apply")).clicked();
                close = button(ui, Look::Quiet, None, t!("Đóng", "Close")).clicked();
            });
            if apply {
                match import_bands(text) {
                    Ok(bands) => {
                        eq.edit_bands(bands);
                        self.message = Some(Ok(text!(
                            "Đã nhập EQ. Ctrl+Z để quay lại.",
                            "EQ imported. Ctrl+Z to undo."
                        )));
                        close = true;
                    }
                    Err(e) => self.message = Some(Err(e)),
                }
            }
            if close {
                self.import = None;
            }
        }
        match &self.message {
            Some(Ok(text)) => hint(ui, text.as_str()),
            Some(Err(text)) => _ = ui.colored_label(pal(ui.ctx()).error, text.as_str()),
            None => {}
        }
    }

    /// Tính phổ trên luồng UI; audio thread chỉ chép mẫu vào `Scope`.
    fn update_spectrum(&mut self, stats: Option<&Stats>) {
        let mut samples = [0.0; Scope::LEN];
        if let Some(stats) = stats {
            stats.scope.read(&mut samples);
        }
        for (shown, power) in self.spectrum.iter_mut().zip(power_spectrum(&samples)) {
            let db = (10.0 * power.max(1e-12).log10()).max(SPECTRUM_FLOOR_DB);
            // Lên nhanh, xuống từ từ cho dễ nhìn.
            *shown = db.max(*shown + (db - *shown) * 0.25);
        }
    }

    fn draw_spectrum(&self, painter: &egui::Painter, rect: Rect, p: &Palette) {
        let bin_hz = SAMPLE_RATE as f32 / Scope::LEN as f32;
        let color: Color32 = p.spectrum.gamma_multiply(0.55);
        let points: Vec<Pos2> = (0..160)
            .map(|i| {
                let x = egui::lerp(rect.x_range(), i as f32 / 159.0);
                let next = egui::lerp(rect.x_range(), (i + 1) as f32 / 159.0);
                let last = self.spectrum.len() - 1;
                let from = ((freq_of(rect, x) / bin_hz) as usize).min(last);
                let to = ((freq_of(rect, next) / bin_hz) as usize).clamp(from, last);
                let db = self.spectrum[from..=to]
                    .iter()
                    .fold(SPECTRUM_FLOOR_DB, |m, v| m.max(*v));
                let t = (db - SPECTRUM_FLOOR_DB) / -SPECTRUM_FLOOR_DB;
                pos2(x, egui::lerp(rect.bottom()..=rect.top(), t.min(1.0)))
            })
            .collect();
        painter.add(Shape::line(points, Stroke::new(1.5, color)));
    }
}

/// Đủ chỗ thì cả mười cột nằm một hàng, không thì hai dãy năm cột.
fn columns_per_row(room: f32) -> usize {
    if room >= ONE_ROW { BANDS } else { BANDS / 2 }
}

/// Cần Gain của một band, cầm như cần gạt trên bàn. Kéo thì band được bật, như khi kéo điểm của nó trên biểu đồ. Bánh xe để
/// dành cho cuộn trang. Trả về `true` khi người dùng đang cầm hoặc vừa chỉnh nó.
fn gain_fader(
    ui: &mut Ui,
    i: usize,
    band: &mut Band,
    width: f32,
    eq_on: bool,
    hands: &mut Hands,
) -> bool {
    let p = pal(ui.ctx());
    let (n, usable) = (i + 1, band.kind.has_gain());
    let sense = if usable {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, FADER_HEIGHT), sense);
    let knob = vec2(34.0, 14.0);
    let rail = rect.y_range().shrink(knob.y / 2.0 + 2.0);
    let held = controls::held(ui, &response).filter(|_| usable);
    let mut touched = held.is_some();
    // Số của cần nối tiếp chín cần trên bàn, để không lần cầm nào bị nhận nhầm.
    let fader = FADERS.len() + i;
    if usable && let Some(db) = hands.gain(ui, &response, fader, rail, band.gain_db, 0.0) {
        let db = tenths(db.clamp(*range::GAIN.start(), *range::GAIN.end()));
        // Preset đơn giản có gain lẻ hơn 0,1 dB; chạm nhẹ mà làm tròn nó thì đã mất preset.
        if db != tenths(band.gain_db) {
            (band.gain_db, band.enabled) = (db, true);
        }
        touched = true;
    }
    let db = if usable { band.gain_db } else { 0.0 };
    response.widget_info(|| {
        let name = tf!("Band {n}: cần Gain", "Band {n}: gain fader");
        WidgetInfo::slider(usable, f64::from(db), name)
    });
    let lit = usable && (held.is_some() || response.hovered() || response.has_focus());
    let glow = ui.ctx().animate_bool_responsive(response.id, lit);
    let ink = if eq_on && band.enabled && usable {
        p.accent_text
    } else {
        p.weak
    };
    let painter = ui.painter();
    let line = Stroke::new(1.0, p.line);
    painter.hline(rect.x_range(), fader_y(rail, 0.0), line);
    draw_fader(painter, &p, rect.center().x, rail, db, knob, ink, glow);
    focus(ui, &response, rect.shrink(3.0), 4);
    if !usable {
        let kind = band.kind.label();
        response.on_hover_text(tf!("{kind} không có Gain", "{kind} has no gain"));
    } else {
        let response = response.on_hover_cursor(CursorIcon::ResizeVertical);
        if held.is_none() {
            response.on_hover_text(tf!(
                "Gain của band {n}: {}\nKéo lên xuống, hoặc bấm vào rồi dùng phím mũi tên để đổi 0,1 dB. Bấm đúp để về 0 dB.",
                "Gain of band {n}: {}\nDrag up or down, or click it and use the arrow keys for 0.1 dB steps. Double-click for 0 dB.",
                signed_db(db)
            ));
        }
    }
    touched
}

fn simple(ui: &mut Ui, eq: &mut Eq) {
    if eq.preset == EqPreset::Custom {
        ui.label(t!(
            "Đang dùng PEQ chỉnh tay (Custom), nên các thanh đơn giản tạm khóa.",
            "The manual PEQ (Custom) is active, so the simple sliders are locked."
        ));
        hint(
            ui,
            t!(
                "Chọn một preset để dùng lại các thanh. PEQ chỉnh tay vẫn được giữ ở Custom.",
                "Pick a preset to use the sliders again. Your manual PEQ stays under Custom."
            ),
        );
        return;
    }
    let tone = &mut eq.tone;
    let low = Tone::CLARITY_LOW_DB.abs();
    let clarity = Tone::CLARITY_DB;
    for (label, value, range, ceiling, tip) in [
        (
            t!("Độ ấm", "Warmth"),
            &mut tone.warmth,
            range::TONE,
            Tone::WARMTH_DB,
            format!("200 Hz, ±{} dB", Tone::WARMTH_DB),
        ),
        (
            t!("Độ rõ", "Clarity"),
            &mut tone.clarity,
            range::TONE,
            clarity,
            tf!(
                "2,5 kHz ±{clarity} dB, 350 Hz ngược chiều {low} dB",
                "2.5 kHz ±{clarity} dB, with 350 Hz moving {low} dB the other way"
            ),
        ),
        (
            t!("Độ hiện diện", "Presence"),
            &mut tone.presence,
            range::TONE,
            Tone::PRESENCE_DB,
            tf!("4,5 kHz, ±{} dB", "4.5 kHz, ±{} dB", Tone::PRESENCE_DB),
        ),
        (
            t!("Độ thoáng", "Air"),
            &mut tone.air,
            range::TONE,
            Tone::AIR_DB,
            tf!(
                "từ 10 kHz trở lên, ±{} dB",
                "10 kHz and above, ±{} dB",
                Tone::AIR_DB
            ),
        ),
        (
            t!("Giảm ù", "Reduce rumble"),
            &mut tone.rumble,
            range::PERCENT,
            Tone::RUMBLE_DB,
            tf!(
                "dưới 100 Hz, tới {} dB",
                "below 100 Hz, down to {} dB",
                Tone::RUMBLE_DB
            ),
        ),
        (
            t!("Giảm xì", "Reduce hiss"),
            &mut tone.hiss,
            range::PERCENT,
            Tone::HISS_DB,
            tf!(
                "quanh 7,2 kHz, tới {} dB",
                "around 7.2 kHz, down to {} dB",
                Tone::HISS_DB
            ),
        ),
    ] {
        let effect = |value| signed_db(Tone::gain_db(ceiling, value));
        slider_with_effect(ui, label, &tip, value, range, "", 0, Some(&effect));
    }
    hint(
        ui,
        t!(
            "Số dB là mức tăng hoặc giảm ở vùng chính của thanh; rê chuột lên tên thanh để xem vùng đó. Bấm Nghe thử ở cạnh dưới để so các preset bằng tai.",
            "The dB value is the boost or cut in the slider's main range; hover over its name to see which one. Press Listen below to compare presets by ear."
        ),
    );
}

/// "+4.0 dB", "-1.5 dB", và "0.0 dB" không mang dấu.
fn signed_db(db: f32) -> String {
    let text = tidy(db.into());
    let plus = if db > 0.0 && text != "0.0" { "+" } else { "" };
    format!("{plus}{text} dB")
}

/// Một chữ số thập phân, và không bao giờ hiện "-0.0".
fn tidy(value: f64) -> String {
    format!("{:.1}", (value * 10.0).round() / 10.0 + 0.0)
}

/// Đường gióng và giá trị của band đang chọn; đậm hơn trong lúc kéo.
fn crosshair(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    band: &Band,
    dragging: bool,
    p: &Palette,
) {
    let at = point_of(rect, band);
    if dragging {
        let line = Stroke::new(1.0, p.accent_text);
        painter.vline(at.x, rect.y_range(), line);
        painter.hline(rect.x_range(), at.y, line);
    }
    let mut text = format!("{:.0} Hz", band.freq);
    if band.kind.has_gain() {
        text += &format!("  {} dB", tidy(band.gain_db.into()));
    }
    text += &format!("  Q {:.2}", band.q);
    let galley = ui.painter().layout_no_wrap(text, semibold(12.5), p.text);
    let size = galley.size() + vec2(14.0, 8.0);
    // Ô giá trị đứng ở góc xa điểm đang kéo để không bao giờ che nó.
    let x = if at.x > rect.center().x {
        rect.left() + 34.0
    } else {
        rect.right() - size.x - 8.0
    };
    let area = Rect::from_min_size(pos2(x, rect.top() + 8.0), size);
    painter.rect(
        area,
        7.0,
        p.button,
        Stroke::new(1.0, p.control_line),
        egui::StrokeKind::Inside,
    );
    painter.galley(area.min + vec2(7.0, 4.0), galley, p.text);
}

fn x_of(rect: Rect, freq: f32) -> f32 {
    egui::lerp(rect.x_range(), (freq / 20.0).ln() / 1000f32.ln())
}

fn freq_of(rect: Rect, x: f32) -> f32 {
    20.0 * 1000f32.powf((x - rect.left()) / rect.width())
}

fn y_of(rect: Rect, db: f32) -> f32 {
    rect.center().y - db / RANGE_DB * rect.height() / 2.0
}

fn db_of(rect: Rect, y: f32) -> f32 {
    ((rect.center().y - y) / (rect.height() / 2.0) * RANGE_DB).clamp(-RANGE_DB, RANGE_DB)
}

fn point_of(rect: Rect, band: &Band) -> Pos2 {
    let gain = if band.kind.has_gain() {
        band.gain_db
    } else {
        0.0
    };
    pos2(x_of(rect, band.freq), y_of(rect, gain))
}

/// Phổ công suất cửa sổ Hann, chuẩn hóa để sine biên độ 1 cho 0 dB. FFT cơ số 2 tại chỗ.
fn power_spectrum(samples: &[f32; Scope::LEN]) -> Vec<f32> {
    use std::f32::consts::TAU;
    let n = Scope::LEN;
    let bits = n.trailing_zeros();
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for (i, s) in samples.iter().enumerate() {
        let window = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
        re[i.reverse_bits() >> (usize::BITS - bits)] = s * window;
    }
    let mut half = 1;
    while half < n {
        for k in 0..half {
            let (sin, cos) = (-TAU * k as f32 / (2 * half) as f32).sin_cos();
            for a in (k..n).step_by(2 * half) {
                let b = a + half;
                let (tr, ti) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - tr, im[a] - ti);
                (re[a], im[a]) = (re[a] + tr, im[a] + ti);
            }
        }
        half *= 2;
    }
    // Hann có gain trung bình 0,5 và phổ một phía nhân đôi biên độ.
    let scale = 4.0 / n as f32;
    re.iter()
        .zip(&im)
        .take(n / 2)
        .map(|(r, i)| (r * r + i * i) * scale * scale)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_puts_a_sine_in_the_right_bin_at_the_right_level() {
        let bin = 100;
        let mut x = [0.0; Scope::LEN];
        for (i, v) in x.iter_mut().enumerate() {
            let phase = std::f64::consts::TAU * (bin * i) as f64 / Scope::LEN as f64;
            *v = 0.5 * phase.sin() as f32;
        }
        let p = power_spectrum(&x);
        let best = (0..p.len()).max_by(|a, b| p[*a].total_cmp(&p[*b])).unwrap();
        assert_eq!(best, bin);
        assert!((10.0 * p[bin].log10() + 6.02).abs() < 0.1);
        assert!(10.0 * p[bin + 10].log10() < -90.0);
    }

    #[test]
    fn graph_coordinates_round_trip() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(500.0, 200.0));
        for freq in [20.0, 440.0, 20_000.0] {
            assert!((freq_of(rect, x_of(rect, freq)) / freq - 1.0).abs() < 1e-3);
        }
        for db in [-18.0, -3.0, 0.0, 12.5] {
            assert!((db_of(rect, y_of(rect, db)) - db).abs() < 1e-3);
        }
    }
}
