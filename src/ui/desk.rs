//! Bàn phòng thu 2D, màn hình chính của app: màn hình là Tổng quan, mic là Đổi giọng, mixer là EQ, bảng bên cạnh là
//! Giảm tiếng ồn. Mọi món vẽ bằng hình khối với màu của theme đang dùng, và chỉ hiện trạng thái thật của `Session`.
//! Nút trên mic, núm RNNoise và cần gạt EQ chỉnh được ngay tại chỗ; phép tính của chúng ở `super::controls`. Cụm nút ở
//! mép bàn nằm trong `super::console`.

use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FocusDirection, FontId, Galley, Painter,
    Pos2, Rangef, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    lerp, pos2, text::LayoutJob, text::TextWrapping, vec2,
};

use super::ai::Mood;
use super::console::{line, text_width};
use super::controls::{self, FADERS, Hands, Ring, Strip, fader_y, set_fader, strips};
use super::icons::{self, Icon};
use super::overview::eq_summary;
use super::theme::{self, Palette, desk_top, mix, opaque, pal, semibold};
use super::widgets::meter_bar;
use super::{NineVoxApp, Page, ai};
use crate::ai::host::AiState;
use crate::audio::devices::looks_like_virtual_cable;
use crate::audio::engine::Status;
use crate::audio::stats::linear_to_db;
use crate::dsp::filter::total_response_db;
use crate::dsp::settings::{Band, Denoise, Eq, EqPreset, VoiceKind, VoiceMode};
use crate::i18n::{t, text, tf};
use crate::logo::{BARS, LogoState};
use crate::meters::METER_FLOOR_DB;
use crate::session::Session;

/// Bàn không to hơn cỡ này, để các món không rời xa nhau trên màn hình lớn.
const WIDEST: Vec2 = vec2(1280.0, 780.0);
/// Cỡ vùng bàn mà ở đó chữ và nét có đúng kích thước thiết kế.
const DESIGN: Vec2 = vec2(1090.0, 540.0);
/// Chữ không bao giờ nhỏ hơn mức này, dù cửa sổ nhỏ nhất.
const SMALLEST: f32 = 12.0;

/// Chỗ của từng món. Chỉ phụ thuộc vùng trống, nên bàn vừa mọi cỡ cửa sổ mà không cần cuộn.
struct Places {
    monitor: Rect,
    mic: Rect,
    mixer: Rect,
    noise: Rect,
    /// Mép sau của mặt bàn, nơi bàn gặp tường.
    back: f32,
    scale: f32,
}

fn places(area: Rect) -> Places {
    let margin = (area.width() * 0.014).clamp(10.0, 18.0);
    let room = (area.size() - Vec2::splat(2.0 * margin)).min(WIDEST);
    let stage = Rect::from_center_size(area.center(), room);
    let scale = (room.x / DESIGN.x).min(room.y / DESIGN.y).clamp(0.6, 1.3);
    let gap = (14.0 * scale).max(8.0);
    let side = (room.x * 0.215).clamp(136.0, 268.0);
    let (left, right) = (stage.left() + side + gap, stage.right() - side - gap);
    let split = stage.top() + room.y * 0.57;
    Places {
        monitor: Rect::from_min_max(pos2(left, stage.top()), pos2(right, split - gap * 0.5)),
        mic: Rect::from_min_max(stage.min, pos2(stage.left() + side, stage.bottom())),
        mixer: Rect::from_min_max(pos2(left, split + gap * 0.5), pos2(right, stage.bottom())),
        // Bảng giảm tiếng ồn cao gần gấp đôi bề ngang là cùng; cao hơn nữa thì chỉ thêm khoảng trống.
        noise: Rect::from_min_max(
            pos2(
                right + gap,
                (stage.top() + room.y * 0.1).max(stage.bottom() - side * 1.95),
            ),
            stage.max,
        ),
        back: stage.top() + room.y * 0.46,
        scale,
    }
}

/// Chỗ vẽ, bảng màu và tỉ lệ chung của các món.
struct Brush<'a> {
    painter: &'a Painter,
    p: Palette,
    scale: f32,
}

impl Brush<'_> {
    fn px(&self, size: f32) -> f32 {
        size * self.scale
    }

    fn font(&self, size: f32) -> FontId {
        FontId::proportional(self.px(size).max(SMALLEST))
    }

    fn bold(&self, size: f32) -> FontId {
        semibold(self.px(size).max(SMALLEST + 1.0))
    }

    /// Chiều cao một dòng của phông này.
    fn row(font: &FontId) -> f32 {
        (font.size * 1.34).ceil()
    }

    /// Chữ tự xuống dòng, tối đa `rows` dòng; `center` để canh giữa từng dòng.
    fn wrapped(
        &self,
        text: &str,
        font: FontId,
        color: Color32,
        width: f32,
        rows: usize,
    ) -> Arc<Galley> {
        let mut job = LayoutJob::simple(text.into(), font, color, width);
        job.wrap = TextWrapping {
            max_width: width,
            max_rows: rows,
            break_anywhere: rows == 1,
            ..Default::default()
        };
        self.painter.layout_job(job)
    }

    /// Chữ tự xuống dòng, từng dòng canh giữa quanh điểm vẽ.
    fn centered(&self, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
        let mut job = LayoutJob::simple(text.into(), font, color, width);
        job.halign = Align::Center;
        self.painter.layout_job(job)
    }

    /// Đèn trạng thái: sáng thì tô đặc, tắt thì chỉ còn viền.
    fn lamp(&self, center: Pos2, color: Color32, lit: bool) {
        let radius = self.px(4.5).max(3.5);
        let fill = if lit { color } else { self.p.sunken };
        self.painter
            .circle(center, radius, fill, Stroke::new(1.5, color));
    }

    /// Thân của một thiết bị: nền thẻ, viền sáng dần khi rê chuột.
    fn body(&self, rect: Rect, radius: f32, glow: f32) {
        let p = &self.p;
        // Bóng đổ phẳng ngay dưới thiết bị, cho thấy nó đứng trên bàn.
        let shadow = rect.translate(vec2(0.0, self.px(5.0)));
        let dark = Color32::from_black_alpha(if p.dark { 70 } else { 26 });
        self.painter.rect_filled(shadow, radius, dark);
        let fill = opaque(p.card).lerp_to_gamma(p.button, glow * 0.45);
        self.painter.rect_filled(rect, radius, fill);
        let edge = Stroke::new(
            1.2 + glow * 0.8,
            p.control_line.lerp_to_gamma(p.accent_text, glow),
        );
        self.painter
            .rect_stroke(rect, radius, edge, StrokeKind::Inside);
    }

    fn screw(&self, at: Pos2) {
        let r = self.px(3.2).max(2.4);
        let edge = Stroke::new(1.0, self.p.control_line);
        self.painter.circle(at, r, self.p.sunken, edge);
        let d = vec2(r * 0.6, -r * 0.6);
        self.painter.line_segment([at - d, at + d], edge);
    }

    /// Nhãn của món kèm dấu mở ra. Trả về vùng đã dùng.
    fn title(&self, at: Pos2, text: &str, width: f32, glow: f32) -> Rect {
        let font = self.bold(16.0);
        let side = font.size * 0.8;
        let color = self.p.text.lerp_to_gamma(self.p.accent_text, glow);
        let shown = line(
            self.painter,
            at,
            Align2::LEFT_CENTER,
            text,
            font,
            color,
            width - side - 4.0,
        );
        let arrow = pos2(shown.right() + 4.0 + side / 2.0, at.y + 1.0);
        let arrow = Rect::from_center_size(arrow, Vec2::splat(side));
        icons::paint(self.painter, arrow, Icon::Open, self.p.accent_text);
        shown.union(arrow)
    }
}

/// Vùng bấm của một món: cả khối, không chỉ phần chữ. Trả về độ sáng khi rê chuột hoặc đang giữ focus.
fn spot(ui: &Ui, rect: Rect, page: Page, state: &str) -> (Response, f32) {
    let response = ui.interact(rect, ui.scope_id().with(page), Sense::click());
    let name = format!("{}. {state}", page.title());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    let lit = response.hovered() || response.has_focus();
    let glow = ui.ctx().animate_bool_responsive(response.id, lit);
    (response.on_hover_cursor(CursorIcon::PointingHand), glow)
}

/// Viền của món đang giữ focus. Món được cầm bằng chuột cũng giữ focus để mũi tên chỉnh tiếp, nhưng khi đó tay đang ở
/// ngay đó rồi nên không cần viền.
pub(super) fn focus(ui: &Ui, response: &Response, rect: Rect, radius: u8) {
    if response.has_focus() && response.focused_via() != Some(FocusDirection::None) {
        ui.painter().rect_stroke(
            rect.expand(3.0),
            CornerRadius::same(radius + 3),
            Stroke::new(2.0, pal(ui.ctx()).mark),
            StrokeKind::Outside,
        );
    }
}

fn voice_name(kind: VoiceKind) -> &'static str {
    match kind {
        VoiceKind::Dsp(VoiceMode::Deep) => t!("Giọng trầm · DSP", "Deep voice · DSP"),
        VoiceKind::Dsp(VoiceMode::Female) => t!("Giọng nữ · DSP", "Female voice · DSP"),
        VoiceKind::Ai => t!("Giọng nữ · AI", "Female voice · AI"),
    }
}

/// Giọng người nghe đang nhận, hiện trên mic: tên giọng đã chọn, trạng thái, và mức cần để ý. Chỉ là `Good` khi chính
/// giọng đó đang được gửi đi.
fn mic_state(session: &Session) -> (Option<&'static str>, &'static str, Mood) {
    let voice = &session.config.dsp.voice;
    if !voice.is_on() {
        let text = t!("đang tắt, giọng gốc", "off, your own voice");
        return (None, text, Mood::Idle);
    }
    let name = voice_name(voice.kind());
    let running = matches!(session.status(), Status::Running { .. });
    let (text, mood) = if voice.ai.enabled {
        // AI đã sẵn sàng mà tiếng gửi đi chưa phải của nó thì chưa phải lúc báo tốt.
        match ai::state(session, &session.ai_view()) {
            (text, Mood::Good) if !session.ai_is_heard() => (text, Mood::Idle),
            state => state,
        }
    } else if running {
        (t!("đang chạy", "running"), Mood::Good)
    } else {
        (t!("chờ Start", "waiting for Start"), Mood::Idle)
    };
    // Đang ở A thì người nghe nhận giọng gốc, dù giọng đã đổi vẫn sẵn sàng.
    if running && session.config.bypass && !matches!(mood, Mood::Warn | Mood::Bad) {
        let text = t!("đang gửi giọng gốc (A)", "sending your voice (A)");
        return (Some(name), text, Mood::Warn);
    }
    (Some(name), text, mood)
}

/// Một chặng của đường tiếng trên màn hình.
struct Step {
    label: &'static str,
    /// Đang tác động vào tiếng gửi đi.
    works: bool,
    color: Color32,
}

fn steps(session: &Session, p: &Palette) -> [Step; 5] {
    let config = &session.config;
    let dsp = &config.dsp;
    let running = matches!(session.status(), Status::Running { .. });
    let step = |label, works| Step {
        label,
        works,
        color: match (works, running) {
            (true, true) => p.flow,
            (true, false) => p.control_line,
            (false, _) => p.line,
        },
    };
    let processed = !config.bypass;
    let noise = dsp.denoise.enabled || dsp.gate.enabled || dsp.high_pass.enabled;
    let mut voice = step(t!("Giọng", "Voice"), processed && dsp.voice.is_on());
    if voice.works && running {
        voice.color = match mic_state(session).2 {
            Mood::Good => p.flow,
            mood => mood.color(p),
        };
    }
    let output = config.output.as_ref();
    let to_cable = output.is_some_and(|d| looks_like_virtual_cable(&d.name));
    let mut end = step(
        if to_cable {
            "CABLE Output"
        } else {
            t!("Đầu ra", "Output")
        },
        !config.muted && output.is_some(),
    );
    if config.muted {
        end.color = p.error;
    } else if !to_cable {
        end.color = p.warn;
    }
    [
        step("Mic", config.input.is_some()),
        step("Noise", processed && noise),
        voice,
        step("EQ", processed && dsp.eq.enabled),
        end,
    ]
}

/// Độ trễ và tải DSP của đường tiếng đang chạy.
fn live_numbers(session: &Session) -> Option<[String; 2]> {
    let stats = session.stats()?;
    // Thời gian xử lý trung bình của khung 10 ms, so với chính 10 ms đó.
    let load = stats.dsp_time.get().mean / 10_000.0 * 100.0;
    let latency = stats.latency().total();
    Some([
        tf!("Độ trễ ~{latency:.0} ms", "Latency ~{latency:.0} ms"),
        tf!("Tải DSP {load:.1} %", "DSP load {load:.1} %"),
    ])
}

/// Số đo thật đang có, trên một dòng. Đường tiếng chưa chạy thì chưa có số nào.
fn readings(session: &Session) -> String {
    match session.status() {
        Status::Running { .. } => {}
        Status::Starting => return t!("đang mở thiết bị…", "opening devices…").into(),
        _ if session.can_start() => {
            return t!(
                "Bấm Start để chạy đường tiếng",
                "Press Start to run the audio"
            )
            .into();
        }
        _ => {
            return t!(
                "Mở Thiết bị để chọn micro và đầu ra",
                "Open Devices to choose a mic and output"
            )
            .into();
        }
    }
    let Some([latency, load]) = live_numbers(session) else {
        return String::new();
    };
    let mut text = format!("{latency} · {load}");
    if session.config.dsp.voice.ai.enabled {
        let cpu = session.ai_view().usage.cpu_percent;
        if cpu > 0.0 {
            text += &tf!(" · CPU giọng AI {cpu:.0} %", " · AI voice CPU {cpu:.0} %");
        }
    }
    text
}

/// Tên preset trên mixer. Đang chỉnh tay thì luôn là Custom, đúng tên của nó trên trang EQ.
fn preset_name(eq: &Eq) -> String {
    match eq.preset {
        EqPreset::Custom if eq.enabled => EqPreset::Custom.label().into(),
        _ => eq_summary(eq),
    }
}

/// "+4.5", "-3.0", và 0 thì chỉ là "0" để các cần đang nghỉ không rối mắt.
fn short_db(db: f32) -> String {
    if db.abs() < 0.05 {
        "0".into()
    } else {
        format!("{db:+.1}")
    }
}

fn whole_db(db: f32) -> String {
    let db = db.round() + 0.0;
    if db > 0.0 {
        format!("+{db:.0}")
    } else {
        format!("{db:.0}")
    }
}

impl NineVoxApp {
    pub(super) fn desk(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let at = places(area);
        let p = pal(ui.ctx());
        tabletop(ui.painter(), area, &at, &p);
        let mut open = None;
        for (page, response) in [
            (Page::Voice, self.microphone(ui, &at)),
            (Page::Overview, self.monitor(ui, &at)),
            (Page::Eq, self.mixer(ui, &at)),
            (Page::Noise, self.noise_unit(ui, &at)),
        ] {
            if response.clicked() {
                open = Some(page);
            }
        }
        if let Some(page) = open {
            self.open_page(page);
        }
    }

    // --- Màn hình: Tổng quan ---

    /// Cả màn hình mở trang Tổng quan, trừ nút Start/Stop ở giữa.
    fn monitor(&mut self, ui: &Ui, at: &Places) -> Response {
        let p = pal(ui.ctx());
        let session = &self.session;
        let state = match session.status() {
            Status::Starting => t!("đang mở thiết bị…", "opening devices…").to_owned(),
            _ => session.state_text(),
        };
        let (response, glow) = spot(ui, at.monitor, Page::Overview, &state);
        let b = Brush {
            painter: ui.painter(),
            p,
            scale: at.scale,
        };
        let painter = b.painter;

        // Chân đế đứng trên bàn, sau khung màn hình.
        let stand = b.px(24.0).max(13.0);
        let foot = at.monitor.center_bottom();
        let frame = at.monitor.with_max_y(at.monitor.bottom() - stand);
        let steel = opaque(p.card).lerp_to_gamma(p.control_line, 0.55);
        painter.rect_filled(
            Rect::from_min_max(
                pos2(foot.x - b.px(30.0), frame.bottom() - 4.0),
                pos2(foot.x + b.px(30.0), foot.y - 2.0),
            ),
            2.0,
            steel,
        );
        let base = vec2(b.px(190.0), b.px(9.0).max(6.0));
        let base = Rect::from_center_size(pos2(foot.x, foot.y - base.y / 2.0), base);
        painter.rect_filled(base, 4.0, steel);
        b.body(frame, b.px(14.0), glow);
        focus(ui, &response, frame, b.px(14.0) as u8);
        let running = matches!(session.status(), Status::Running { .. });
        let screen = frame.shrink(b.px(10.0).max(6.0));
        painter.rect_filled(screen, b.px(7.0), p.sunken);

        let button = self.screen(
            &b,
            screen.shrink2(vec2(b.px(14.0).max(9.0), b.px(10.0).max(6.0))),
            &state,
            glow,
        );
        self.stream_key(ui, button, (button.height() * 0.42).clamp(13.0, 17.0));
        let mut tip = t!(
            "Mở Tổng quan: đường tiếng, mức vào ra, gain, nghe thử và ghi thử",
            "Open Overview: signal path, levels, gain, listening, and test recording"
        )
        .to_owned();
        if running {
            tip += &format!("\n{}", readings(&self.session));
        }
        for alert in &self.session.alerts() {
            tip += &format!("\n• {}", alert.text);
        }
        response.on_hover_text(tip)
    }

    /// Vẽ nội dung màn hình và chừa hàng dưới cùng cho Start/Stop. Trả về chỗ của nút đó.
    fn screen(&self, b: &Brush, area: Rect, state: &str, glow: f32) -> Rect {
        let p = &b.p;
        let session = &self.session;
        let running = matches!(session.status(), Status::Running { .. });
        let (heading, small) = (b.bold(16.0), b.font(13.0));
        let (title_row, row) = (Brush::row(&heading), Brush::row(&small));
        let chip = row + 5.0;

        // Việc cần để ý hiện ngay trên màn hình; không có thì là thông báo gần nhất.
        let alerts = session.alerts();
        let note = alerts.first().map(|a| (a.text.clone(), p.warn));
        let note = note.or_else(|| Some((session.notice.as_ref()?.to_string(), p.weak)));
        let button = vec2(
            b.px(150.0).clamp(104.0, 190.0),
            b.px(38.0).clamp(26.0, 46.0),
        );
        let fixed = title_row + 2.0 * row + chip + button.y;
        let spare = area.height() - fixed;
        let note = note.map(|(text, color)| {
            let more = match alerts.len() {
                0 | 1 => String::new(),
                n => format!(" (+{})", n - 1),
            };
            let rows = if spare > 3.6 * row { 2 } else { 1 };
            let width = area.width() - row - text_width(b.painter, &more, small.clone());
            (
                b.wrapped(&text, small.clone(), color, width, rows),
                more,
                color,
            )
        });
        let note_height = note.as_ref().map_or(0.0, |(g, ..)| g.size().y);
        // Cửa sổ thấp không đủ hàng cho dòng này: đang chạy thì hai số đo chính nằm hai bên nút Stop. Riêng khi chưa chọn thiết
        // bị thì nó nói phải làm gì, nên luôn hiện.
        let must = !session.is_active() && !session.can_start();
        let air = if must { 4.0 } else { 15.0 };
        let readings_fit = spare >= note_height + row + air;
        let used = fixed + note_height + if readings_fit { row } else { 0.0 };
        let gaps = 3.5 + f32::from(u8::from(readings_fit)) + f32::from(u8::from(note.is_some()));
        let gap = ((area.height() - used) / gaps).clamp(1.0, b.px(40.0));

        let mut y = area.top();
        let middle = |top: f32, height: f32| top + height / 2.0;
        let title = pos2(area.left(), middle(y, title_row));
        let shown = b.title(title, Page::Overview.title(), area.width() * 0.6, glow);
        let color = match session.logo_state() {
            LogoState::Running if session.ai_needs_care() => p.warn,
            LogoState::Running => p.good,
            LogoState::Bypass => p.warn,
            LogoState::Muted | LogoState::Error => p.error,
            LogoState::Stopped => p.weak,
        };
        let right = pos2(area.right(), middle(y, title_row));
        let room = area.right() - shown.right() - 26.0;
        let state = line(
            b.painter,
            right,
            Align2::RIGHT_CENTER,
            state,
            small.clone(),
            color,
            room,
        );
        b.lamp(pos2(state.left() - 11.0, right.y), color, running);
        y += title_row + gap;

        let m = &session.meters;
        let stats = session.stats().filter(|_| running);
        let names = [t!("Vào", "In"), t!("Ra", "Out")];
        let width = |text: &str| text_width(b.painter, text, small.clone());
        let name_width = width(names[0]).max(width(names[1])) + 9.0;
        let value_width = width("-80 dB") + 8.0;
        for (name, db, rms) in [
            (names[0], m.input_db, stats.map(|s| s.input_rms.load())),
            (names[1], m.output_db, stats.map(|s| s.output_rms.load())),
        ] {
            let center = middle(y, row);
            let at = pos2(area.left(), center);
            b.painter
                .text(at, Align2::LEFT_CENTER, name, small.clone(), p.text);
            let half = b.px(4.5).max(4.0) + gap * 0.08;
            let bar = Rect::from_x_y_ranges(
                area.left() + name_width..=area.right() - value_width,
                center - half..=center + half,
            );
            let rms = rms.map(linear_to_db).filter(|v| *v > METER_FLOOR_DB);
            let track = mix(p.sunken, p.control_line, 0.22);
            meter_bar(b.painter, bar, p, track, running.then_some(db), rms);
            let value = if running && db > METER_FLOOR_DB {
                format!("{db:.0} dB")
            } else {
                "–".into()
            };
            let at = pos2(area.right(), center);
            b.painter
                .text(at, Align2::RIGHT_CENTER, value, small.clone(), p.weak);
            y += row + gap * 0.5;
        }
        y += gap * 0.5;

        // Nút luôn ở đáy màn hình: có thêm dòng nào thì nút vẫn đứng yên, và tooltip của nó không che sơ đồ.
        let at = pos2(area.center().x, area.bottom() - button.y / 2.0);
        let button = Rect::from_center_size(at, button);
        let beside = live_numbers(session).filter(|_| running && !readings_fit);
        if let Some([latency, load]) = beside {
            let room = button.left() - area.left() - 6.0;
            let (left, right) = (area.left(), area.right());
            for (x, align, text) in [
                (left, Align2::LEFT_CENTER, latency),
                (right, Align2::RIGHT_CENTER, load),
            ] {
                let at = pos2(x, button.center().y);
                line(b.painter, at, align, &text, small.clone(), p.text, room);
            }
        }

        self.path(
            b,
            Rect::from_x_y_ranges(area.x_range(), y..=y + chip),
            &small,
        );
        y += chip + gap;
        if readings_fit {
            let at = pos2(area.left(), middle(y, row));
            let text = readings(session);
            line(
                b.painter,
                at,
                Align2::LEFT_CENTER,
                &text,
                small.clone(),
                p.text,
                area.width(),
            );
            y += row + gap;
        }
        if let Some((galley, more, color)) = note {
            let side = row - 3.0;
            let mark = pos2(area.left() + side / 2.0, y + row / 2.0);
            let icon = if alerts.is_empty() {
                Icon::Window
            } else {
                Icon::Warning
            };
            icons::paint(
                b.painter,
                Rect::from_center_size(mark, Vec2::splat(side)),
                icon,
                color,
            );
            b.painter.galley(pos2(area.left() + row, y), galley, color);
            let at = pos2(area.right(), y + row / 2.0);
            if !more.is_empty() {
                b.painter
                    .text(at, Align2::RIGHT_CENTER, more.trim(), small, color);
            }
        }
        button
    }

    /// Mic → Noise → Giọng → EQ → CABLE Output. Khâu đang tắt thì ô rỗng và chữ mờ; Mute cắt đường trước ô cuối.
    fn path(&self, b: &Brush, area: Rect, font: &FontId) {
        let p = &b.p;
        let running = matches!(self.session.status(), Status::Running { .. });
        let steps = steps(&self.session, p);
        let pad = b.px(9.0).max(5.0);
        let widths = steps
            .each_ref()
            .map(|s| text_width(b.painter, s.label, font.clone()) + 2.0 * pad);
        let space = (area.width() - widths.iter().sum::<f32>()) / (steps.len() - 1) as f32;
        let y = area.center().y;
        let mut x = area.left();
        for (i, (step, width)) in steps.iter().zip(widths).enumerate() {
            let rect = Rect::from_min_size(pos2(x, area.top()), vec2(width, area.height()));
            let fill = if step.works { p.button } else { p.sunken };
            let radius = b.px(7.0).max(5.0);
            b.painter.rect_filled(rect, radius, fill);
            let edge = Stroke::new(if step.works { 1.5 } else { 1.0 }, step.color);
            b.painter
                .rect_stroke(rect, radius, edge, StrokeKind::Inside);
            let ink = if step.works { p.text } else { p.weak };
            b.painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                step.label,
                font.clone(),
                ink,
            );
            x += width;
            if i + 1 < steps.len() {
                let cut = i + 2 == steps.len() && self.session.config.muted;
                let color = match (cut, running) {
                    (true, _) => p.error,
                    (false, true) => p.flow,
                    (false, false) => p.control_line,
                };
                let ends = [pos2(x + 1.5, y), pos2(x + space - 1.5, y)];
                b.painter.line_segment(ends, Stroke::new(1.6, color));
                if cut {
                    let mid = pos2(x + space / 2.0, y);
                    let d = 4.0;
                    for d in [vec2(d, d), vec2(d, -d)] {
                        b.painter
                            .line_segment([mid - d, mid + d], Stroke::new(1.8, color));
                    }
                } else if space > 9.0 {
                    let tip = ends[1];
                    let wing = 3.2;
                    let head = vec![tip + vec2(-wing, -wing), tip, tip + vec2(-wing, wing)];
                    b.painter.add(Shape::line(head, Stroke::new(1.6, color)));
                }
            }
            x += space;
        }
    }

    // --- Mic: Đổi giọng ---

    /// Nút tròn trên thân mic bật tắt giọng, biển tên dưới mic mở trang. Phần còn lại của mic không bấm được, để bấm lệch
    /// nút thì không có gì xảy ra.
    fn microphone(&mut self, ui: &Ui, at: &Places) -> Response {
        let p = pal(ui.ctx());
        let b = Brush {
            painter: ui.painter(),
            p,
            scale: at.scale,
        };
        let painter = b.painter;
        let rect = at.mic;

        // Biển tên trước mic. Dòng trạng thái luôn có chỗ, kể cả khi phải xuống dòng ở bàn hẹp, nên mic không nhảy.
        let (heading, small) = (b.bold(16.0), b.font(13.0));
        let (title_row, row) = (Brush::row(&heading), Brush::row(&small));
        let pad = b.px(10.0).max(7.0);
        let rows = if rect.width() < 200.0 { 3.0 } else { 2.0 };
        let plate_height = 2.0 * pad + title_row + rows * row;
        let plate = rect.with_min_y(rect.bottom() - plate_height);

        let stage = rect.with_max_y(plate.top() - b.px(6.0));
        let (button, pressing) = self.mic_switch(ui, stage);
        let (name, state, mood) = mic_state(&self.session);
        let told = name.map_or_else(|| state.to_owned(), |name| format!("{name}: {state}"));
        let (response, glow) = spot(ui, plate, Page::Voice, &told);
        let color = mood.color(&p);
        draw_microphone(&b, stage, color, pressing, self.input_waves());
        draw_switch(ui, &b, stage, &self.session, mood, pressing);
        let (center, radius) = switch_place(stage);
        let ring = Rect::from_center_size(center, Vec2::splat(2.0 * radius));
        focus(ui, &button, ring, radius as u8);

        b.body(plate, b.px(12.0), glow);
        focus(ui, &response, plate, b.px(12.0) as u8);
        let x = plate.center().x;
        let width = plate.width() - 2.0 * pad;
        let title = Page::Voice.title();
        let wide = text_width(painter, title, heading.clone()) + heading.size * 0.8 + 4.0;
        let left = x - wide.min(width) / 2.0;
        let state = b.centered(state, small.clone(), color, width);
        let name = name.map(|name| b.centered(name, small, p.text, width));
        let text = state.size().y + name.as_ref().map_or(0.0, |name| name.size().y);
        let mut y = plate.center().y - (title_row + text) / 2.0;
        b.title(pos2(left, y + title_row / 2.0), title, width, glow);
        y += title_row;
        for (galley, color) in [(name, p.text), (Some(state), color)] {
            let Some(galley) = galley else { continue };
            let height = galley.size().y;
            painter.galley(pos2(x, y), galley, color);
            y += height;
        }
        let tip = tf!(
            "Mở trang Đổi giọng và thư viện giọng. Lúc này: {told}",
            "Open the Voice changer page and the voice library. Right now: {told}"
        );
        response.on_hover_text(tip)
    }

    /// Nút trên mic: cùng một công tắc với trang Đổi giọng và tray, nên giọng, engine và model đang chọn không đổi.
    fn mic_switch(&mut self, ui: &Ui, stage: Rect) -> (Response, f32) {
        let (center, radius) = switch_place(stage);
        let area = Rect::from_center_size(center, Vec2::splat(2.0 * (radius + 4.0)));
        let response = ui.interact(area, ui.scope_id().with("voice switch"), Sense::click());
        if response.clicked() {
            self.flip_voice();
        }
        let label = t!("Bật/tắt đổi giọng", "Turn voice changer on/off");
        let on = self.session.config.dsp.voice.is_on();
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, label));
        let (name, state, _) = mic_state(&self.session);
        let tip = match name {
            Some(name) => format!("{label}\n{name}: {state}"),
            None => tf!(
                "{label}\nBấm để bật: {}",
                "{label}\nClick to turn on: {}",
                voice_name(self.session.config.dsp.voice.kind())
            ),
        };
        let lit = response.hovered() || response.has_focus();
        let glow = ui.ctx().animate_bool_responsive(response.id, lit);
        let response = response.on_hover_cursor(CursorIcon::PointingHand);
        (response.on_hover_text(tip), glow)
    }

    /// Bật giọng AI mà engine hay model chưa dùng được thì nói ngay lý do và người nghe đang nhận gì thay vào.
    fn flip_voice(&mut self) {
        self.session.toggle_voice();
        self.toast = None;
        if !self.session.config.dsp.voice.ai.enabled {
            return;
        }
        if let Some(problem) = ai::problem(&self.session, &self.session.ai_view()) {
            let text = text!(
                "Giọng nữ AI chưa chạy được: {}. Người nghe nhận {}. Bấm \"{}\" dưới mic để sửa.",
                "The AI female voice cannot run yet: {}. Listeners get {}. Click \"{}\" below the mic to fix it.",
                problem.text(),
                self.session.ai_fallback(),
                Page::Voice.title()
            );
            self.toast(text, true);
        }
    }

    /// Bao nhiêu vòng sóng quanh mic đang sáng, theo mức vào thật.
    fn input_waves(&self) -> usize {
        let running = matches!(self.session.status(), Status::Running { .. });
        let db = self.session.meters.input_db;
        [-55.0, -35.0, -18.0]
            .iter()
            .filter(|limit| running && db > **limit)
            .count()
    }

    // --- Mixer: EQ ---

    /// Mỗi cần gạt là một band thật của PEQ; đường mờ phía sau là đường EQ tổng, gồm cả band chỉ có ở trang EQ.
    fn mixer(&mut self, ui: &Ui, at: &Places) -> Response {
        let p = pal(ui.ctx());
        let (response, glow) = spot(
            ui,
            at.mixer,
            Page::Eq,
            &preset_name(&self.session.config.dsp.eq),
        );
        let b = Brush {
            painter: ui.painter(),
            p,
            scale: at.scale,
        };
        let painter = b.painter;
        let rect = at.mixer.with_max_y(at.mixer.bottom() - b.px(5.0));
        b.body(rect, b.px(14.0), glow);
        focus(ui, &response, rect, b.px(14.0) as u8);

        let inner = rect.shrink2(vec2(b.px(20.0).max(11.0), b.px(11.0).max(7.0)));
        let (heading, small, tiny) = (b.bold(16.0), b.font(13.0), b.font(12.0));
        let title_row = Brush::row(&heading);
        let label_row = Brush::row(&tiny);
        let step = inner.width() / BARS as f32;
        let numbers = step >= 30.0 && inner.height() > title_row + 2.0 * label_row + 52.0;
        let air =
            ((inner.height() - title_row - 2.0 * label_row - 52.0) * 0.12).clamp(0.0, b.px(12.0));
        let numbers_top = inner.top() + title_row + air;
        let top = if numbers {
            numbers_top + label_row + 2.0
        } else {
            inner.top() + title_row + 4.0
        };
        let knob = vec2((step * 0.56).clamp(14.0, b.px(40.0)), b.px(15.0).max(9.0));
        let rail = Rangef::new(
            top + knob.y / 2.0 + 1.0,
            inner.bottom() - label_row - knob.y / 2.0 - 1.0,
        );

        // Vùng nắm của các cần nằm sát nhau và kín cả hàng, nên kéo lệch một chút không rơi vào vùng mở trang.
        let grips = Rect::from_min_max(
            pos2(
                inner.left(),
                if numbers {
                    numbers_top
                } else {
                    inner.top() + title_row
                },
            ),
            pos2(inner.right(), rect.bottom()),
        );
        let glows: [f32; BARS] = std::array::from_fn(|i| {
            let left = inner.left() + step * i as f32;
            let column = Rect::from_x_y_ranges(left..=left + step, grips.y_range());
            self.slide_fader(ui, i, column, rail)
        });

        let eq = &self.session.config.dsp.eq;
        let preset = preset_name(eq);
        let on = eq.enabled;
        let y = inner.top() + title_row / 2.0;
        let title = b.title(pos2(inner.left(), y), Page::Eq.title(), inner.width(), glow);
        let ink = if on { p.accent_text } else { p.weak };
        // EQ tắt thì cần vẫn kéo được như trên trang EQ, nhưng phải nói ngay là chưa nghe thấy.
        let silent = !on && glows.iter().any(|glow| *glow > 0.5);
        let text = match (on, silent) {
            (true, _) => tf!("Preset: {preset}", "Preset: {preset}"),
            (_, true) => t!("đang tắt, chưa nghe thấy", "off, not heard yet").into(),
            _ => t!("đang tắt", "off").into(),
        };
        let room = inner.right() - title.right() - 26.0;
        let shown = line(
            painter,
            pos2(inner.right(), y),
            Align2::RIGHT_CENTER,
            &text,
            small,
            if silent { p.warn } else { p.text },
            room,
        );
        b.lamp(
            pos2(shown.left() - 11.0, y),
            if on { p.good } else { p.weak },
            on,
        );

        let bands = eq.bands();
        let zero = fader_y(rail, 0.0);
        painter.hline(inner.x_range(), zero, Stroke::new(1.0, p.line));
        painter.add(Shape::line(
            curve(&bands, inner, rail),
            Stroke::new(1.5, ink.gamma_multiply(0.45)),
        ));
        for (i, strip) in strips(&bands).into_iter().enumerate() {
            let x = inner.left() + step * (i as f32 + 0.5);
            draw_fader(painter, &p, x, rail, strip.db, knob, ink, glows[i]);
            let mut value = short_db(strip.db);
            if text_width(painter, &value, tiny.clone()) > step - 3.0 {
                value = whole_db(strip.db);
            }
            let (freq, strong) = (FADERS[i].1, if on { p.text } else { p.weak });
            let bottom = pos2(x, inner.bottom() - label_row / 2.0);
            // Bàn thấp không đủ chỗ cho hàng số: cần đang cầm hiện số ở chỗ tần số.
            let (label, color) = if !numbers && glows[i] > 0.5 {
                (value.as_str(), strong)
            } else {
                (freq, p.weak)
            };
            painter.text(bottom, Align2::CENTER_CENTER, label, tiny.clone(), color);
            if numbers {
                let at = pos2(x, numbers_top + label_row / 2.0);
                painter.text(at, Align2::CENTER_CENTER, value, tiny.clone(), strong);
            }
        }
        let tip = tf!(
            "Mở trang EQ: preset, thanh đơn giản và PEQ. Đang dùng: {preset}",
            "Open the EQ page: presets, simple sliders, and PEQ. In use: {preset}"
        );
        response.on_hover_text(tip)
    }

    /// Một cần gạt: kéo, lăn chuột, mũi tên, và bấm đúp để về 0 dB. Trả về độ sáng của núm.
    fn slide_fader(&mut self, ui: &Ui, fader: usize, column: Rect, rail: Rangef) -> f32 {
        let eq = self.session.config.dsp.eq;
        let bands = eq.bands();
        let strip = strips(&bands)[fader];
        let id = ui.scope_id().with(("fader", fader));
        let response = ui.interact(column, id, Sense::click_and_drag());
        let held = controls::held(ui, &response);
        let rolled = 0.5 * self.hands.notches(ui, &response);
        let wanted = self
            .hands
            .gain(ui, &response, fader, rail, strip.db, rolled);
        if let Some(db) = wanted {
            let eq = &mut self.session.config.dsp.eq;
            if !set_fader(eq, fader, db) {
                self.toast(
                    text!(
                        "Cả 10 band PEQ đang dùng ở tần số khác. Mở trang EQ để chỉnh.",
                        "All 10 PEQ bands are in use at other frequencies. Open the EQ page to adjust them."
                    ),
                    true,
                );
            }
        }

        let db = strips(&self.session.config.dsp.eq.bands())[fader].db;
        let usable = strip.band.is_some();
        let name = format!("EQ {:.0} Hz", FADERS[fader].0);
        response.widget_info(|| WidgetInfo::slider(usable, f64::from(db), &name));
        let lit = usable && (held.is_some() || response.hovered() || response.has_focus());
        let glow = ui.ctx().animate_bool_responsive(response.id, lit);
        focus(ui, &response, column.shrink2(vec2(3.0, 2.0)), 4);
        let response = response.on_hover_cursor(if usable {
            CursorIcon::ResizeVertical
        } else {
            CursorIcon::NotAllowed
        });
        if held.is_none() {
            response.on_hover_text(fader_tip(&eq, &bands, strip, fader));
        }
        glow
    }

    // --- Bảng giảm tiếng ồn ---

    fn noise_unit(&mut self, ui: &Ui, at: &Places) -> Response {
        let p = pal(ui.ctx());
        let level = rnnoise_level(&self.session.config.dsp.denoise);
        let (response, glow) = spot(ui, at.noise, Page::Noise, &format!("RNNoise {level}"));
        let b = Brush {
            painter: ui.painter(),
            p,
            scale: at.scale,
        };
        let painter = b.painter;
        let feet = b.px(7.0).max(4.0);
        let rect = at.noise.with_max_y(at.noise.bottom() - feet);
        for x in [rect.left() + b.px(34.0), rect.right() - b.px(34.0)] {
            let foot =
                Rect::from_center_size(pos2(x, rect.bottom() + feet / 2.0), vec2(b.px(30.0), feet));
            painter.rect_filled(foot, 2.0, p.control_line);
        }
        b.body(rect, b.px(12.0), glow);
        focus(ui, &response, rect, b.px(12.0) as u8);
        let corner = b.px(11.0).max(7.0);
        for at in [
            rect.left_top() + vec2(corner, corner),
            rect.right_top() + vec2(-corner, corner),
            rect.left_bottom() + vec2(corner, -corner),
            rect.right_bottom() + vec2(-corner, -corner),
        ] {
            b.screw(at);
        }

        let inner = rect.shrink2(vec2(b.px(16.0).max(9.0), b.px(20.0).max(13.0)));
        let (heading, small) = (b.bold(16.0), b.font(13.0));
        let (title_row, row) = (Brush::row(&heading), Brush::row(&small));
        let title = Page::Noise.title();
        let wide = text_width(painter, title, heading.clone()) + heading.size * 0.8 + 4.0;
        let left = inner.center().x - wide.min(inner.width()) / 2.0;
        let title_y = inner.top() + title_row / 2.0;
        b.title(pos2(left, title_y), title, inner.width(), glow);

        // Hai dòng dưới cùng: gate và giảm ù. Phần còn lại dành cho núm RNNoise.
        let line_height = row + b.px(6.0);
        let mut y = inner.bottom() - 2.0 * line_height;
        let dial_area = Rect::from_min_max(
            pos2(inner.left(), inner.top() + title_row + b.px(6.0)),
            pos2(inner.right(), y - b.px(8.0)),
        );
        if let Some(ring) = dial_ring(&b, dial_area) {
            let glow = self.turn_dial(ui, &ring);
            dial(&b, &ring, &self.session.config.dsp.denoise, glow);
        }

        let dsp = &self.session.config.dsp;
        let off = t!("tắt", "off");
        let running = matches!(self.session.status(), Status::Running { .. });
        let stats = self.session.stats().filter(|_| running);
        let open = stats.is_some_and(|s| s.gate_open.load(Relaxed));
        let gate = if dsp.gate.enabled {
            format!("{:.0} dB", dsp.gate.threshold_db)
        } else {
            off.into()
        };
        let rumble = if dsp.high_pass.enabled {
            format!("{:.0} Hz", dsp.high_pass.freq)
        } else {
            off.into()
        };
        painter.hline(inner.x_range(), y - b.px(3.0), Stroke::new(1.0, p.line));
        for (name, value, on, lit) in [
            ("Gate", gate, dsp.gate.enabled, !running || open),
            (t!("Giảm ù", "Rumble"), rumble, dsp.high_pass.enabled, true),
        ] {
            let center = y + line_height / 2.0;
            let color = if on { p.good } else { p.weak };
            b.lamp(pos2(inner.left() + 5.0, center), color, on && lit);
            let at = pos2(inner.left() + 17.0, center);
            let ink = if on { p.text } else { p.weak };
            let name = painter.text(at, Align2::LEFT_CENTER, name, small.clone(), ink);
            let at = pos2(inner.right(), center);
            line(
                painter,
                at,
                Align2::RIGHT_CENTER,
                &value,
                small.clone(),
                p.weak,
                inner.right() - name.right() - 6.0,
            );
            y += line_height;
        }
        let tip = tf!(
            "Mở trang Giảm tiếng ồn: RNNoise, giảm ù và gate. RNNoise: {level}",
            "Open the Noise reduction page: RNNoise, rumble reduction, and gate. RNNoise: {level}"
        );
        response.on_hover_text(tip)
    }

    /// Núm RNNoise: kéo quanh vòng, lăn chuột, mũi tên. Chỉ đổi mức khử; khi RNNoise tắt thì núm khóa, như thanh trượt ở
    /// trang Giảm tiếng ồn. Trả về độ sáng của núm.
    fn turn_dial(&mut self, ui: &Ui, ring: &Ring) -> f32 {
        let Denoise { enabled, amount } = self.session.config.dsp.denoise;
        let id = ui.scope_id().with("rnnoise dial");
        let response = ui.interact(ring.rect().expand(3.0), id, Sense::click_and_drag());
        let held = controls::held(ui, &response).filter(|(pressed, _)| ring.contains(*pressed));
        if (held.is_some() || response.clicked()) && !response.has_focus() {
            response.request_focus();
        }
        let mut wanted = self.hands.turn(ring, held, amount);
        let rolled = 2.0 * self.hands.notches(ui, &response);
        let nudge = rolled + Hands::arrows(ui, &response, true);
        if nudge != 0.0 {
            wanted = Some((amount.round() + nudge).clamp(0.0, 100.0));
        }
        if let Some(amount) = wanted.filter(|_| enabled) {
            self.session.config.dsp.denoise.amount = amount;
            if nudge != 0.0 {
                self.hands.nudge();
            }
        } else if wanted.is_some() {
            self.toast(
                text!(
                    "RNNoise đang tắt. Bật ở trang Giảm tiếng ồn rồi kéo để chỉnh mức.",
                    "RNNoise is off. Turn it on from the Noise reduction page, then drag to adjust."
                ),
                true,
            );
        }

        let denoise = self.session.config.dsp.denoise;
        let label = t!("Mức khử noise RNNoise (%)", "RNNoise amount (%)");
        response.widget_info(|| WidgetInfo::slider(enabled, denoise.amount.into(), label));
        let lit = enabled && (held.is_some() || response.hovered() || response.has_focus());
        let glow = ui.ctx().animate_bool_responsive(response.id, lit);
        focus(ui, &response, ring.rect(), ring.radius as u8);
        let cursor = match held {
            _ if !enabled => CursorIcon::NotAllowed,
            Some(_) => CursorIcon::Grabbing,
            None => CursorIcon::Grab,
        };
        let response = response.on_hover_cursor(cursor);
        if held.is_none() {
            let level = rnnoise_level(&denoise);
            let tip = if enabled {
                tf!(
                    "Kéo quanh vòng để chỉnh RNNoise: {level}\nLăn chuột đổi 2 %, phím mũi tên đổi 1 %. Gate và Giảm ù không đổi.",
                    "Drag around the ring to adjust RNNoise: {level}\nThe mouse wheel changes it by 2 %, arrow keys by 1 %. Gate and Rumble stay as they are."
                )
            } else {
                t!(
                    "RNNoise đang tắt. Bật ở trang Giảm tiếng ồn rồi kéo quanh vòng để chỉnh.",
                    "RNNoise is off. Turn it on from the Noise reduction page, then drag around the ring to adjust."
                )
                .into()
            };
            response.on_hover_text(tip);
        }
        glow
    }
}

fn rnnoise_level(denoise: &Denoise) -> String {
    if denoise.enabled {
        format!("{:.0} %", denoise.amount)
    } else {
        t!("tắt", "off").into()
    }
}

/// Cần này đang chỉnh band nào của PEQ, và chỉnh bằng cách nào.
fn fader_tip(eq: &Eq, bands: &[Band], strip: Strip, fader: usize) -> String {
    let freq = FADERS[fader].0;
    let Some(i) = strip.band else {
        return tf!(
            "{freq:.0} Hz: cả 10 band PEQ đang dùng ở tần số khác. Mở trang EQ để chỉnh.",
            "{freq:.0} Hz: all 10 PEQ bands are in use at other frequencies. Open the EQ page to adjust them."
        );
    };
    let (band, n) = (&bands[i], i + 1);
    let mut tip = if strip.spare {
        tf!(
            "{freq:.0} Hz: chưa có band PEQ nào ở đây. Kéo thì band {n} đang trống được đặt vào.",
            "{freq:.0} Hz: no PEQ band here yet. Dragging puts the unused band {n} here."
        )
    } else {
        tf!(
            "{freq:.0} Hz: band {n} của PEQ, {} {:.0} Hz, {} dB",
            "{freq:.0} Hz: PEQ band {n}, {} {:.0} Hz, {} dB",
            band.kind.label(),
            band.freq,
            short_db(strip.db)
        )
    };
    tip += t!(
        "\nKéo lên xuống, lăn chuột đổi 0,5 dB, phím mũi tên đổi 0,1 dB. Bấm đúp để đưa riêng band này về 0 dB.",
        "\nDrag up or down; the mouse wheel changes it by 0.5 dB, arrow keys by 0.1 dB. Double-click to set only this band to 0 dB."
    );
    if eq.preset != EqPreset::Custom {
        tip += t!(
            "\nChỉnh ở đây chuyển preset sang Custom.",
            "\nAdjusting here switches the preset to Custom."
        );
    }
    tip
}

/// Rãnh, vạch từ 0 dB tới mức đang đặt, và núm của một cần gạt. `glow` đi từ 0 tới 1 khi cần được rê tới hay đang cầm.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_fader(
    painter: &Painter,
    p: &Palette,
    x: f32,
    rail: Rangef,
    db: f32,
    knob: Vec2,
    ink: Color32,
    glow: f32,
) {
    let (zero, level) = (fader_y(rail, 0.0), fader_y(rail, db));
    let slot = Rect::from_x_y_ranges(x - 2.0..=x + 2.0, rail);
    painter.rect_filled(slot, 2.0, p.sunken);
    painter.rect_stroke(slot, 2.0, Stroke::new(1.0, p.line), StrokeKind::Outside);
    painter.vline(x, level.min(zero)..=level.max(zero), Stroke::new(3.0, ink));
    let cap = Rect::from_center_size(pos2(x, level), knob);
    painter.rect_filled(cap, 3.0, p.button_hover);
    let edge = p.control_line.lerp_to_gamma(p.accent_text, glow);
    painter.rect_stroke(cap, 3.0, Stroke::new(1.0 + glow, edge), StrokeKind::Inside);
    painter.hline(cap.x_range().shrink(2.0), level, Stroke::new(2.0, ink));
}

/// Đường EQ tổng trên nền các cần gạt. Hai cần cạnh nhau cách đúng một quãng tám nên trục ngang là thang log.
fn curve(bands: &[Band], inner: Rect, rail: Rangef) -> Vec<Pos2> {
    const PER_FADER: usize = 8;
    (0..=BARS * PER_FADER)
        .map(|i| {
            let at = i as f32 / PER_FADER as f32;
            let freq = 62.5 * (at - 0.5).exp2();
            let db = total_response_db(bands, f64::from(freq)) as f32;
            let x = inner.left() + inner.width() * at / BARS as f32;
            pos2(x, fader_y(rail, db))
        })
        .collect()
}

/// Mặt bàn: từ chỗ gặp tường tới mép trước, hơi loe ra về phía người ngồi.
fn tabletop(painter: &Painter, area: Rect, at: &Places, p: &Palette) {
    let inset = area.width() * 0.03;
    let shape = vec![
        pos2(area.left() + inset, at.back),
        pos2(area.right() - inset, at.back),
        area.right_bottom(),
        area.left_bottom(),
    ];
    painter.add(Shape::convex_polygon(shape, desk_top(p), Stroke::NONE));
    painter.line_segment(
        [
            pos2(area.left() + inset, at.back),
            pos2(area.right() - inset, at.back),
        ],
        Stroke::new(1.5, p.control_line.gamma_multiply(0.6)),
    );
}

fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    (0..=32)
        .map(|i| {
            let angle = lerp(from..=to, i as f32 / 32.0).to_radians();
            center + radius * vec2(angle.cos(), angle.sin())
        })
        .collect()
}

/// Chiều cao của mic trong `area`. Mic cao 1, rộng 0,42; phần còn lại là càng đỡ, cột và đế.
fn mic_height(area: Rect) -> f32 {
    area.height().min(area.width() / 0.62)
}

/// Tâm và bán kính của nút tròn, ở giữa phần thân dưới lưới tản.
fn switch_place(area: Rect) -> (Pos2, f32) {
    let unit = mic_height(area);
    let center = pos2(area.center().x, area.bottom() - 0.432 * unit);
    (center, (unit * 0.075).clamp(12.0, 32.0))
}

/// Nút bật tắt giọng. Chỉ tô đặc khi giọng đang chọn thật sự được gửi đi; bật mà còn chờ, đang nạp hay đang lỗi thì chỉ
/// có viền màu của trạng thái đó.
fn draw_switch(ui: &Ui, b: &Brush, area: Rect, session: &Session, mood: Mood, glow: f32) {
    let (painter, p) = (b.painter, &b.p);
    let (center, radius) = switch_place(area);
    let voice = &session.config.dsp.voice;
    let (fill, edge, ink) = match mood {
        _ if !voice.is_on() => (p.button, p.control_line, p.weak),
        Mood::Good => (p.good, p.good, theme::on(p.good)),
        Mood::Idle => (p.button, p.accent_text, p.accent_text),
        mood => (p.button, mood.color(p), mood.color(p)),
    };
    let thick = if voice.is_on() { 2.5 } else { 1.6 };
    painter.circle(
        center,
        radius + 2.5,
        opaque(p.card),
        Stroke::new(
            1.0 + glow,
            p.control_line.lerp_to_gamma(p.accent_text, glow),
        ),
    );
    painter.circle_filled(center, radius, fill);
    if voice.ai.enabled && session.ai_view().state == AiState::Loading {
        let still = ui.style().animation_time == 0.0;
        let turn = if still {
            0.0
        } else {
            (ui.input(|i| i.time) * 240.0).rem_euclid(360.0) as f32
        };
        let moving = arc(center, radius - thick / 2.0, turn, turn + 270.0);
        painter.add(Shape::line(moving, Stroke::new(thick, edge)));
    } else {
        painter.circle_stroke(center, radius - thick / 2.0, Stroke::new(thick, edge));
    }
    let symbol = Rect::from_center_size(center, Vec2::splat(radius * 1.15));
    icons::paint(painter, symbol, Icon::Power, ink);
}

/// Mic thu âm trên chân đế, đứng vừa trong `area`. `color` là màu trạng thái.
fn draw_microphone(b: &Brush, area: Rect, color: Color32, glow: f32, waves: usize) {
    let (painter, p) = (b.painter, &b.p);
    let unit = mic_height(area);
    let x = area.center().x;
    let bottom = area.bottom();
    let at = |dx: f32, up: f32| pos2(x + dx * unit, bottom - up * unit);
    let steel = opaque(p.card).lerp_to_gamma(p.control_line, 0.6 + 0.2 * glow);

    let base = Rect::from_min_max(at(-0.2, 0.05), at(0.2, 0.0));
    painter.rect_filled(base, unit * 0.022, steel);
    painter.rect_filled(
        Rect::from_min_max(at(-0.014, 0.2), at(0.014, 0.05)),
        0.0,
        steel,
    );
    let (half, head, foot) = (0.135, 0.99, 0.3);
    let yoke = Stroke::new((unit * 0.024).max(2.0), steel);
    let center = at(0.0, 0.42);
    let mut cradle = vec![at(-0.21, 0.56)];
    cradle.extend(arc(center, 0.21 * unit, 180.0, 0.0));
    cradle.push(at(0.21, 0.56));
    painter.add(Shape::line(cradle, yoke));

    let shell = Rect::from_min_max(at(-half, head), at(half, foot));
    let edge = Stroke::new(
        1.4 + glow * 0.8,
        p.control_line.lerp_to_gamma(p.accent_text, glow),
    );
    let round = (half * unit) as u8;
    let corners = CornerRadius {
        nw: round,
        ne: round,
        sw: (unit * 0.07) as u8,
        se: (unit * 0.07) as u8,
    };
    painter.rect_filled(shell, corners, opaque(p.card));
    // Lưới tản: nét ngang, ngắn lại ở phần đầu tròn.
    let neck = 0.6;
    let radius = half * unit;
    let dome = at(0.0, head).y + radius;
    let grille = p.weak.gamma_multiply(0.75);
    let rows = 8;
    for i in 1..rows {
        let y = lerp(at(0.0, head).y..=at(0.0, neck).y, i as f32 / rows as f32);
        let reach = if y < dome {
            (radius * radius - (dome - y).powi(2)).max(0.0).sqrt()
        } else {
            radius
        };
        let reach = (reach - 4.0).max(0.0);
        painter.hline(x - reach..=x + reach, y, Stroke::new(1.4, grille));
    }
    let band = Rect::from_min_max(at(-half, neck + 0.02), at(half, neck - 0.035));
    painter.rect_filled(band, 0.0, color);
    painter.rect_stroke(shell, corners, edge, StrokeKind::Inside);

    // Sóng tiếng hai bên, sáng theo mức vào thật.
    let center = at(0.0, 0.8);
    for i in 0..3 {
        let radius = (0.205 + 0.05 * i as f32) * unit;
        if radius + 2.0 > area.width() / 2.0 {
            break;
        }
        let color = if i < waves { p.flow } else { p.line };
        let stroke = Stroke::new((unit * 0.012).max(1.6), color);
        for middle in [0.0, 180.0] {
            let curve = arc(center, radius, middle - 26.0, middle + 26.0);
            painter.add(Shape::line(curve, stroke));
        }
    }
}

/// Chỗ của núm RNNoise trong `area`, chừa một dòng chữ ở dưới. Không đủ chỗ thì không có núm.
fn dial_ring(b: &Brush, area: Rect) -> Option<Ring> {
    let caption = Brush::row(&b.font(13.0));
    let radius = ((area.height() - caption) / 1.86)
        .min(area.width() / 2.0)
        .min(b.px(112.0))
        - 3.0;
    let center = pos2(
        area.center().x,
        area.center().y - caption / 2.0 + radius * 0.07,
    );
    (radius >= 14.0).then_some(Ring { center, radius })
}

/// Núm xoay của RNNoise: cung sáng dài theo mức khử đang đặt.
fn dial(b: &Brush, at: &Ring, denoise: &Denoise, glow: f32) {
    let (painter, p) = (b.painter, &b.p);
    let (on, fraction) = (denoise.enabled, denoise.amount / 100.0);
    let Ring { center, radius } = *at;
    let small = b.font(13.0);
    let caption = Brush::row(&small);
    let thick = (radius * 0.15).clamp(4.0, 12.0);
    let track = Stroke::new(thick, p.sunken);
    let ring = radius - thick / 2.0;
    let (from, end) = (Ring::FROM, Ring::angle(fraction));
    let whole = arc(center, ring, from, from + Ring::SWEEP);
    painter.add(Shape::line(whole, track));
    let color = if on { p.accent_text } else { p.control_line };
    if fraction > 0.01 {
        let lit = Stroke::new(thick, color);
        painter.add(Shape::line(arc(center, ring, from, end), lit));
    }
    let cap = radius - thick - b.px(7.0).max(4.0);
    let edge = Stroke::new(
        1.2 + glow * 0.8,
        p.control_line.lerp_to_gamma(p.accent_text, glow),
    );
    painter.circle(center, cap, p.button, edge);
    let mark = |reach: f32| at.point(end, reach / radius);
    let pointer = [mark(cap * 0.74), mark(cap - 1.5)];
    painter.line_segment(pointer, Stroke::new(thick * 0.5, color));
    if on {
        // Tay cầm ở đầu cung, để thấy vòng này kéo được.
        let edge = Stroke::new(2.0 + glow * 0.5, color);
        painter.circle(
            mark(ring),
            thick * (0.62 + 0.12 * glow),
            p.button_hover,
            edge,
        );
    }
    let font = semibold((cap * 0.46).clamp(SMALLEST + 1.0, 30.0));
    let ink = if on { p.text } else { p.weak };
    let text = rnnoise_level(denoise);
    painter.text(center, Align2::CENTER_CENTER, text, font, ink);
    let at = pos2(center.x, center.y + radius * 0.86 + caption / 2.0);
    painter.text(at, Align2::CENTER_CENTER, "RNNoise", small, p.weak);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Từ cửa sổ nhỏ nhất tới màn hình lớn: không món nào chồng lên món khác, ra ngoài, hay thành quá bé.
    #[test]
    fn everything_has_its_own_place_on_the_desk() {
        for size in [
            vec2(640.0, 320.0),
            vec2(899.0, 540.0),
            vec2(1120.0, 590.0),
            vec2(1920.0, 890.0),
            vec2(640.0, 1200.0),
            vec2(2560.0, 400.0),
        ] {
            let area = Rect::from_min_size(pos2(0.0, 62.0), size);
            let at = places(area);
            let all = [at.monitor, at.mic, at.mixer, at.noise];
            for (i, a) in all.iter().enumerate() {
                assert!(area.contains_rect(*a), "{size:?}: {a:?} ra ngoài bàn");
                assert!(a.width() >= 130.0 && a.height() >= 110.0, "{size:?}: {a:?}");
                for b in &all[i + 1..] {
                    assert!(!a.intersects(*b), "{size:?}: {a:?} chồng {b:?}");
                }
            }
            // Mixer ở giữa, bảng giảm ồn ngay bên phải nó, mic bên trái.
            assert!((at.mixer.center().x - area.center().x).abs() < 1.0);
            assert!((at.monitor.center().x - area.center().x).abs() < 1.0);
            assert!(at.mic.right() < at.mixer.left() && at.mixer.right() < at.noise.left());
            assert!(at.monitor.bottom() < at.mixer.top());
        }
    }

    /// Đường mờ sau cần gạt là đường EQ thật, và mỗi cần đứng đúng trên tần số của nó.
    #[test]
    fn the_curve_behind_the_faders_is_the_real_one() {
        let mut eq = Eq::default();
        let inner = Rect::from_min_size(pos2(100.0, 0.0), vec2(450.0, 200.0));
        let rail = Rangef::new(20.0, 180.0);
        let level = |eq: &Eq, fader: usize| {
            let points = curve(&eq.bands(), inner, rail);
            let x = inner.left() + 50.0 * (fader as f32 + 0.5);
            let at = points.iter().find(|p| (p.x - x).abs() < 0.01).unwrap();
            controls::fader_db(rail, at.y)
        };
        eq.edit_bands(crate::dsp::settings::FLAT_BANDS);
        assert!((0..BARS).all(|i| level(&eq, i) == 0.0));
        assert!(set_fader(&mut eq, 6, 9.0));
        assert!(
            (level(&eq, 6) - 9.0).abs() < 0.11,
            "band 7 nằm đúng ở 4 kHz"
        );
        assert!(level(&eq, 5) > 1.0 && level(&eq, 0).abs() < 0.11);
    }

    #[test]
    fn levels_are_short_and_never_minus_zero() {
        for (db, short, whole) in [
            (0.0, "0", "0"),
            (-0.04, "0", "0"),
            (5.6, "+5.6", "+6"),
            (-12.0, "-12.0", "-12"),
        ] {
            assert_eq!(
                (short_db(db).as_str(), whole_db(db).as_str()),
                (short, whole)
            );
        }
    }
}
