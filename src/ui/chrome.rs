//! Khung quanh mọi màn hình: header trạng thái ở trên, mép bàn (`super::console`) ở dưới, và ở giữa là bàn phòng thu
//! hoặc trang của món đang mở.

use eframe::egui::{
    self, Align, CentralPanel, CursorIcon, Frame, Layout, Margin, Panel, Rect, Role, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, emath::TSTransform, pos2, vec2,
};

use super::console;
use super::icons::{self, Icon};
use super::theme::{opaque, pal, semibold};
use super::widgets::{Look, button, button_sized, icon_button, small, strong};
use super::{NineVoxApp, Page};
use crate::audio::engine::Status;
use crate::i18n::{t, tf};
use crate::logo::{BARS, LogoState};
use crate::meters::METER_FLOOR_DB;

/// Nội dung không giãn rộng hơn mức này, để dòng chữ và thanh trượt không quá dài.
const CONTENT_WIDTH: f32 = 1080.0;
/// Bàn đủ rộng và cao từ mức này thì cụm nút ở mép bàn dùng cỡ lớn.
const ROOMY: Vec2 = vec2(760.0, 640.0);
/// Trang vừa mở trượt lên từ mặt bàn trong bấy lâu, giây, và từ bấy xa.
const SLIDE_TIME: f64 = 0.16;
const SLIDE: f32 = 26.0;

impl NineVoxApp {
    pub(super) fn chrome(&mut self, ui: &mut Ui) {
        let p = pal(ui.ctx());
        let window = ui.available_size();
        let at_desk = self.page == Page::Desk;
        let bar = Frame::new().fill(p.panel);
        Panel::top("header")
            .show_separator_line(false)
            .frame(bar.inner_margin(Margin::symmetric(16, 10)))
            .show(ui, |ui| self.header(ui));
        let large = self.large_console(window);
        Panel::bottom("console")
            .show_separator_line(false)
            .exact_size(console::height(large))
            .frame(Frame::new())
            .show(ui, |ui| self.console(ui, large));
        if at_desk {
            CentralPanel::default()
                .frame(Frame::new().fill(p.content))
                .show(ui, |ui| self.page_content(ui));
            return;
        }
        Panel::top("page-bar")
            .show_separator_line(false)
            .frame(bar.inner_margin(Margin {
                left: 16,
                right: 16,
                top: 0,
                bottom: 8,
            }))
            .show(ui, |ui| self.page_bar(ui));
        let away = 1.0 - self.arrival(ui);
        CentralPanel::default()
            .frame(Frame::new().fill(p.content))
            .show(ui, |ui| {
                ui.multiply_opacity(1.0 - away);
                let shift = TSTransform::from_translation(vec2(0.0, away * SLIDE));
                ui.with_visual_transform(shift, |ui| self.page_body(ui));
            });
    }

    /// Bàn đủ rộng thì cụm nút dùng cỡ lớn; trang con cần chỗ cho nội dung nên luôn dùng cỡ gọn.
    fn large_console(&self, window: Vec2) -> bool {
        self.page == Page::Desk && window.x >= ROOMY.x && window.y >= ROOMY.y
    }

    pub(super) fn console_height(&self, window: Vec2) -> f32 {
        console::height(self.large_console(window))
    }

    /// 0 lúc trang vừa mở, 1 khi đã nằm yên. Windows tắt hiệu ứng thì trang hiện ngay.
    fn arrival(&mut self, ui: &Ui) -> f32 {
        let now = ui.input(|i| i.time);
        if self.arrived.is_none_or(|(page, _)| page != self.page) {
            self.arrived = Some((self.page, now));
        }
        let since = self.arrived.map_or(0.0, |(_, at)| now - at);
        if !self.look.animations || since >= SLIDE_TIME {
            return 1.0;
        }
        ui.ctx().request_repaint();
        let left = 1.0 - (since / SLIDE_TIME) as f32;
        1.0 - left * left
    }

    fn page_body(&mut self, ui: &mut Ui) {
        ScrollArea::vertical()
            .id_salt(self.page)
            .auto_shrink(false)
            .show(ui, |ui| {
                let side = ((ui.available_width() - CONTENT_WIDTH) / 2.0).max(18.0);
                Frame::new()
                    .inner_margin(Margin::symmetric(side as i8, 12))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        self.page_content(ui);
                    });
            });
    }

    /// Đường quay lại bàn, tên trang, lối tắt sang các món trên bàn, và Start/Stop: nút này nằm trên màn hình của bàn, nên
    /// trang nào che mất bàn thì có nút ở đây.
    fn page_bar(&mut self, ui: &mut Ui) {
        let row = vec2(ui.available_width(), 34.0);
        ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
            let text = t!("Về bàn", "Back to desk");
            let tip = t!("Quay lại bàn phòng thu", "Return to the studio desk");
            if button(ui, Look::Normal, Icon::Back, text)
                .on_hover_text(tip)
                .clicked()
            {
                self.open_page(Page::Desk);
            }
            ui.add_space(6.0);
            ui.label(strong(self.page.title(), 20.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.stream_button(ui);
                self.nav(ui, &Page::ON_DESK);
            });
        });
    }

    fn header(&mut self, ui: &mut Ui) {
        // Hàng có chiều cao định trước thì mọi khối mới canh giữa theo cùng một đường.
        let row = vec2(ui.available_width(), 42.0);
        ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
            self.identity(ui);
            self.latency(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.undo_button(ui);
                ui.add_space(4.0);
                self.nav(ui, &Page::IN_HEADER);
            });
        });
    }

    /// Hàng nút mở trang, nằm sát bên phải. Đủ chỗ thì có chữ, không thì chỉ còn icon kèm tooltip.
    fn nav(&mut self, ui: &mut Ui, pages: &[Page]) {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let painter = ui.painter().clone();
            let width = |page: &Page| {
                let font = semibold(NAV_FONT);
                console::text_width(&painter, page.title(), font) + NAV_ICON + NAV_PAD
            };
            let needed: f32 = pages.iter().map(|page| width(page) + 4.0).sum();
            let named = needed <= ui.available_width();
            for page in pages.iter().rev() {
                let size = if named { width(page) } else { 34.0 };
                let news = self.news(*page);
                if nav_item(ui, *page, self.page == *page, size, named, news) {
                    self.open_page(*page);
                }
            }
        });
    }

    /// Điều mới cần xem ở một trang, hiện bằng chấm ở góc nút của nó.
    fn news(&self, page: Page) -> Option<String> {
        let release = self.updates.newer().filter(|_| page == Page::Settings)?;
        let version = release.version();
        Some(tf!(
            "Có bản mới {version}",
            "Version {version} is available"
        ))
    }

    /// Logo và trạng thái bằng chữ; màu không bao giờ là dấu hiệu duy nhất.
    fn identity(&mut self, ui: &mut Ui) {
        let p = pal(ui.ctx());
        let state = self.session.logo_state();
        let (colors, text_color) = match state {
            LogoState::Running if self.session.ai_needs_care() => (p.logo, p.warn),
            LogoState::Running => (p.logo, p.good),
            LogoState::Bypass => ([p.text; BARS], p.warn),
            LogoState::Muted | LogoState::Error => ([p.weak; BARS], p.error),
            LogoState::Stopped => (p.logo_idle, p.weak),
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
        let still = !self.look.animations || state != LogoState::Running;
        let level = if still {
            1.0
        } else {
            // Từ -60 tới -10 dB các thanh vươn dần ra.
            let db = self.session.meters.output_db.max(METER_FLOOR_DB);
            ((db + 60.0) / 50.0).clamp(0.0, 1.0)
        };
        icons::logo(ui.painter(), rect, state, level, colors, p.error);
        ui.allocate_ui_with_layout(vec2(150.0, 40.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(150.0);
            ui.label(strong("NineVox", 18.0));
            let text = match self.session.status() {
                Status::Starting => t!("đang mở thiết bị…", "opening devices…").to_owned(),
                _ => self.session.state_text(),
            };
            ui.label(small(text).color(text_color));
        });
    }

    fn latency(&self, ui: &mut Ui) {
        let p = pal(ui.ctx());
        let running = matches!(self.session.status(), Status::Running { .. });
        let latency = self
            .session
            .stats()
            .filter(|_| running)
            .map(|s| s.latency());
        ui.allocate_ui_with_layout(vec2(84.0, 40.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(84.0);
            ui.label(small(t!("Độ trễ", "Latency")).color(p.weak));
            let text = latency.map_or_else(
                || t!("chưa chạy", "not running").to_owned(),
                |l| format!("~{:.0} ms", l.total()),
            );
            ui.label(strong(text, 14.5));
        })
        .response
        .on_hover_text(
            t!(
"Ước tính từ micro tới CABLE Input, gồm DSP. Chưa gồm VB-CABLE và ứng dụng nhận.",
"Estimate from the microphone to CABLE Input, including DSP. VB-CABLE and the receiving app are not included."
),
        );
    }

    fn stream_button(&mut self, ui: &mut Ui) {
        let active = self.session.is_active();
        let (look, icon, text) = if active {
            (Look::Normal, Icon::Stop, "Stop")
        } else {
            (Look::Primary, Icon::Play, "Start")
        };
        ui.add_enabled_ui(active || self.session.can_start(), |ui| {
            let size = vec2(92.0, 34.0);
            if button_sized(ui, look, Some(icon), text, size)
                .on_disabled_hover_text(t!(
                    "Chọn micro và đầu ra ở trang Thiết bị trước",
                    "Select a microphone and output on the Devices page first"
                ))
                .clicked()
            {
                self.session.toggle_stream();
            }
        });
    }

    fn undo_button(&mut self, ui: &mut Ui) {
        ui.add_enabled_ui(self.session.can_undo(), |ui| {
            let tip = t!(
                "Hoàn tác thay đổi thông số hoặc profile gần nhất (Ctrl+Z)",
                "Undo the last settings or profile change (Ctrl+Z)"
            );
            if icon_button(ui, Look::Quiet, Icon::Undo, tip).clicked() {
                self.undo();
            }
        });
    }
}

const NAV_FONT: f32 = 13.5;
/// Icon và khoảng cách từ nó tới chữ.
const NAV_ICON: f32 = 24.0;
/// Lề hai bên của một mục có chữ.
const NAV_PAD: f32 = 20.0;

fn nav_item(
    ui: &mut Ui,
    page: Page,
    selected: bool,
    width: f32,
    named: bool,
    news: Option<String>,
) -> bool {
    let p = pal(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
    let label = match &news {
        Some(news) => format!("{}. {news}", page.title()),
        None => page.title().into(),
    };
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &label));
    let t = ui
        .ctx()
        .animate_bool_responsive(response.id, selected || response.hovered());
    let painter = ui.painter();
    painter.rect_filled(rect, 9.0, p.button.gamma_multiply(t));
    if selected {
        let at = pos2(rect.center().x, rect.bottom() - 1.5);
        let mark = Rect::from_center_size(at, vec2(rect.width() - 18.0, 3.0));
        painter.rect_filled(mark, 1.5, p.mark);
    }
    let color = if selected { p.text } else { p.weak };
    let icon_x = if named {
        rect.left() + NAV_PAD / 2.0 + 8.0
    } else {
        rect.center().x
    };
    let area = Rect::from_center_size(pos2(icon_x, rect.center().y), Vec2::splat(17.0));
    let ink = if selected { p.accent_text } else { color };
    icons::paint(painter, area, page.icon(), ink);
    if named {
        painter.text(
            pos2(rect.left() + NAV_PAD / 2.0 + NAV_ICON, rect.center().y),
            egui::Align2::LEFT_CENTER,
            page.title(),
            if selected {
                semibold(NAV_FONT)
            } else {
                egui::FontId::proportional(NAV_FONT)
            },
            color,
        );
    }
    if news.is_some() {
        // Viền cùng màu nền tách chấm khỏi chữ và khỏi nút đang chọn.
        let at = rect.right_top() + vec2(-5.0, 5.0);
        painter.circle(at, 5.0, p.accent, Stroke::new(2.0, opaque(p.panel)));
    }
    if response.has_focus() {
        let ring = Stroke::new(2.0, p.mark);
        painter.rect_stroke(rect, 9.0, ring, StrokeKind::Inside);
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let response = if named && news.is_none() {
        response
    } else {
        response.on_hover_text(label)
    };
    response.clicked()
}
