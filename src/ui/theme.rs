//! Ba bảng màu NineVox, Green và Blue, mỗi bảng có Light và Dark; kính mờ và font. Mọi màu của giao diện lấy từ `Palette`.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Theme, vec2,
};

use crate::config::{AccentChoice, GlassChoice};
use crate::logging::log;
use crate::logo::{self, BARS};
use crate::platform::system::SystemLook;

/// Bản dựng Windows đầu tiên có `DWMWA_SYSTEMBACKDROP_TYPE` (Windows 11 22H2).
const GLASS_BUILD: u32 = 22_621;
const SEMIBOLD: &str = "semibold";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// Nền đặc, dùng cho popup, hộp thoại và khi không có kính.
    pub base: Color32,
    /// Nền header và thanh trên đầu mỗi trang.
    pub panel: Color32,
    /// Nền sau các thẻ.
    pub content: Color32,
    pub card: Color32,
    /// Khung chìm trong thẻ: rãnh thanh đo, ô nhập, biểu đồ.
    pub sunken: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    pub line: Color32,
    /// Viền của control, đậm hơn `line` để nhìn rõ ranh giới.
    pub control_line: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// Nền có màu nhấn; chữ trên đó dùng `on_accent`.
    pub accent: Color32,
    pub on_accent: Color32,
    /// Chữ, nét vẽ và viền focus mang màu nhấn trên thẻ.
    pub accent_text: Color32,
    /// Vạch trang đang mở, viền focus và viền mục đang dùng.
    pub mark: Color32,
    /// Đường tiếng đang chạy.
    pub flow: Color32,
    /// Phổ âm thanh sau đường EQ.
    pub spectrum: Color32,
    pub logo: [Color32; BARS],
    /// Logo khi đã dừng; dáng thanh ngắn đã phân biệt với lúc chạy.
    pub logo_idle: [Color32; BARS],
    pub good: Color32,
    pub warn: Color32,
    pub error: Color32,
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let channel = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
    Color32::from_rgb(
        channel(a.r(), b.r()),
        channel(a.g(), b.g()),
        channel(a.b(), b.b()),
    )
}

fn luminance(c: Color32) -> f32 {
    let linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
}

/// Tỉ lệ tương phản theo WCAG, 1..21. Cả hai màu phải đặc.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn on(color: Color32) -> Color32 {
    let (white, black) = (Color32::WHITE, Color32::from_rgb(16, 18, 22));
    if contrast(white, color) >= contrast(black, color) {
        white
    } else {
        black
    }
}

/// Màu gốc của một bảng, dạng `0xRRGGBB`. `line` có thêm alpha.
struct Colors {
    base: u32,
    panel: u32,
    card: u32,
    sunken: u32,
    button: u32,
    button_hover: u32,
    line: (u32, u8),
    control_line: u32,
    text: u32,
    weak: u32,
    accent: u32,
    on_accent: u32,
    mark: u32,
    spectrum: u32,
    good: u32,
    warn: u32,
    error: u32,
}

/// Nền mận đen với lửa hồng. Đỏ crimson chỉ ở nét nhấn, cam chỉ ở logo và phổ. Màu lỗi ngả cam đất để không lẫn với hồng và
/// crimson.
const NINEVOX_DARK: Colors = Colors {
    base: 0x1A1017,
    panel: 0x120A10,
    card: 0x2A1C26,
    sunken: 0x150C12,
    button: 0x402C39,
    button_hover: 0x523849,
    line: (0xFF7896, 40),
    control_line: 0x94697D,
    text: 0xFFF4F1,
    weak: 0xCDB0BC,
    accent: 0xFF5A78,
    on_accent: 0x1B0610,
    mark: 0xE4002B,
    spectrum: 0xFFB052,
    good: 0x5AD6A0,
    warn: 0xFFD166,
    error: 0xFF6F1F,
};

/// Trắng ngọc với hồng đậm.
const NINEVOX_LIGHT: Colors = Colors {
    base: 0xFFF3F6,
    panel: 0xFADFE7,
    card: 0xFFFCFB,
    sunken: 0xF7E4EA,
    button: 0xF0C8D6,
    button_hover: 0xE5B3C5,
    line: (0x8C2850, 48),
    control_line: 0x9C7284,
    text: 0x2A0E1A,
    weak: 0x663D4D,
    accent: 0xD81B60,
    on_accent: 0xFFFFFF,
    mark: 0xD4002A,
    spectrum: 0xC2500A,
    good: 0x0F6B45,
    warn: 0x6E5600,
    error: 0xA43C00,
};

/// Nền rừng đêm với xanh ngọc lục, phổ vàng chanh. Màu tốt là ngọc lam để không lẫn với màu nhấn.
const GREEN_DARK: Colors = Colors {
    base: 0x0D1812,
    panel: 0x08100C,
    card: 0x192A21,
    sunken: 0x09120D,
    button: 0x274133,
    button_hover: 0x335442,
    line: (0x6EEBA5, 38),
    control_line: 0x65947A,
    text: 0xF0FCF4,
    weak: 0xACCCB9,
    accent: 0x40D678,
    on_accent: 0x031A0E,
    mark: 0x00B85C,
    spectrum: 0xCCE85C,
    good: 0x6EE8DE,
    warn: 0xFFD166,
    error: 0xFF7A62,
};

/// Trắng bạc hà với xanh lá đậm.
const GREEN_LIGHT: Colors = Colors {
    base: 0xF0FAF3,
    panel: 0xD7EFE0,
    card: 0xFCFFFC,
    sunken: 0xE0F2E6,
    button: 0xBADEC8,
    button_hover: 0xA2CEB4,
    line: (0x14643C, 48),
    control_line: 0x5C886E,
    text: 0x0A2416,
    weak: 0x305440,
    accent: 0x0E7A40,
    on_accent: 0xFFFFFF,
    mark: 0x008A42,
    spectrum: 0x627400,
    good: 0x005460,
    warn: 0x764E00,
    error: 0xB02818,
};

/// Nền biển đêm với xanh da trời, phổ lam ngọc.
const BLUE_DARK: Colors = Colors {
    base: 0x0D1421,
    panel: 0x080D17,
    card: 0x182338,
    sunken: 0x090F1A,
    button: 0x273756,
    button_hover: 0x33476E,
    line: (0x78AFFF, 42),
    control_line: 0x6883AC,
    text: 0xF0F6FF,
    weak: 0xAEC0DD,
    accent: 0x5CA8FF,
    on_accent: 0x041024,
    mark: 0x307CFF,
    spectrum: 0x5CE2E8,
    good: 0x5AD6A0,
    warn: 0xFFD166,
    error: 0xFF7A6A,
};

/// Trắng sương với xanh dương đậm.
const BLUE_LIGHT: Colors = Colors {
    base: 0xF1F6FF,
    panel: 0xD8E6FC,
    card: 0xFCFDFF,
    sunken: 0xE2EBFA,
    button: 0xC2D6F5,
    button_hover: 0xACC5EC,
    line: (0x194696, 48),
    control_line: 0x647BA0,
    text: 0x0C1832,
    weak: 0x364A70,
    accent: 0x1860D4,
    on_accent: 0xFFFFFF,
    mark: 0x005CE0,
    spectrum: 0x007A8E,
    good: 0x0F6B45,
    warn: 0x745200,
    error: 0xB2261E,
};

impl Palette {
    pub fn new(dark: bool, tone: AccentChoice, glass: bool) -> Self {
        let c = match (tone, dark) {
            (AccentChoice::NineVox, true) => NINEVOX_DARK,
            (AccentChoice::NineVox, false) => NINEVOX_LIGHT,
            (AccentChoice::Green, true) => GREEN_DARK,
            (AccentChoice::Green, false) => GREEN_LIGHT,
            (AccentChoice::Blue, true) => BLUE_DARK,
            (AccentChoice::Blue, false) => BLUE_LIGHT,
        };
        let tint = |hex: u32, alpha: u8| {
            let [_, r, g, b] = hex.to_be_bytes();
            Color32::from_rgba_unmultiplied(r, g, b, alpha)
        };
        let solid = |hex| tint(hex, 255);
        // Kính nhuộm màu của tông. Header đặc hơn nội dung, để nét nhấn còn rõ khi sau kính là màu trắng.
        let glassy = |hex, alpha| tint(hex, if glass { alpha } else { 255 });
        let accent = solid(c.accent);
        let logo = logo::bars(tone, !dark).map(|[r, g, b]| Color32::from_rgb(r, g, b));
        Self {
            dark,
            base: solid(c.base),
            panel: glassy(c.panel, 232),
            content: glassy(c.base, 190),
            card: glassy(c.card, 238),
            sunken: solid(c.sunken),
            button: solid(c.button),
            button_hover: solid(c.button_hover),
            line: tint(c.line.0, c.line.1),
            control_line: solid(c.control_line),
            text: solid(c.text),
            weak: solid(c.weak),
            accent,
            on_accent: solid(c.on_accent),
            accent_text: accent,
            mark: solid(c.mark),
            flow: accent,
            spectrum: solid(c.spectrum),
            logo,
            logo_idle: logo,
            good: solid(c.good),
            warn: solid(c.warn),
            error: solid(c.error),
        }
    }
}

#[derive(Clone, Copy)]
struct Palettes {
    light: Palette,
    dark: Palette,
}

fn palettes_id() -> egui::Id {
    egui::Id::unique("ninevox-palettes")
}

/// Bảng màu của theme đang dùng.
pub fn pal(ctx: &egui::Context) -> Palette {
    let both = ctx.data(|d| d.get_temp::<Palettes>(palettes_id()));
    let dark = ctx.theme() == Theme::Dark;
    match both {
        Some(p) if dark => p.dark,
        Some(p) => p.light,
        None => Palette::new(dark, AccentChoice::default(), false),
    }
}

/// Kính chỉ bật khi mọi điều kiện đều chắc chắn; thiếu một điều là dùng nền đặc.
pub fn glass_wanted(choice: GlassChoice, look: &SystemLook, surface_has_alpha: bool) -> bool {
    let possible = surface_has_alpha && look.build >= GLASS_BUILD && !look.high_contrast;
    possible
        && match choice {
            GlassChoice::Auto => look.transparency,
            GlassChoice::On => true,
            GlassChoice::Off => false,
        }
}

/// Cài màu và khoảng cách cho cả hai theme. Không đụng tới trạng thái nào khác của egui.
pub fn install(ctx: &egui::Context, tone: AccentChoice, glass: bool, animations: bool) {
    let both = Palettes {
        light: Palette::new(false, tone, glass),
        dark: Palette::new(true, tone, glass),
    };
    ctx.data_mut(|d| d.insert_temp(palettes_id(), both));
    for (theme, p) in [(Theme::Light, both.light), (Theme::Dark, both.dark)] {
        let mut style = (*ctx.style_of(theme)).clone();
        apply(&mut style, &p, animations);
        ctx.set_style_of(theme, style);
    }
}

fn apply(style: &mut egui::Style, p: &Palette, animations: bool) {
    let text = |size| FontId::new(size, FontFamily::Proportional);
    style.text_styles = [
        (TextStyle::Small, text(12.0)),
        (TextStyle::Body, text(14.0)),
        (TextStyle::Button, text(14.0)),
        (TextStyle::Heading, semibold(22.0)),
        (TextStyle::Monospace, text(13.5)),
    ]
    .into();
    style.animation_time = if animations { 0.12 } else { 0.0 };
    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 8.0);
    s.button_padding = vec2(10.0, 5.0);
    s.interact_size = vec2(40.0, 28.0);
    s.slider_rail_height = 6.0;
    s.combo_width = 120.0;
    s.menu_margin = Margin::same(6);
    s.tooltip_width = 360.0;

    let v = &mut style.visuals;
    v.dark_mode = p.dark;
    v.weak_text_color = Some(p.weak);
    v.hyperlink_color = p.accent_text;
    v.extreme_bg_color = p.sunken;
    v.text_edit_bg_color = Some(p.sunken);
    v.faint_bg_color = mix(p.base, p.button, 0.35);
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.error;
    v.panel_fill = p.base;
    v.window_fill = opaque(p.card);
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(14);
    v.menu_corner_radius = CornerRadius::same(10);
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 120 } else { 50 }),
    };
    v.popup_shadow = v.window_shadow;
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.on_accent);

    let w = &mut v.widgets;
    for (state, fill, line) in [
        (
            &mut w.noninteractive,
            opaque(p.card),
            Stroke::new(1.0, p.line),
        ),
        (&mut w.inactive, p.button, Stroke::new(1.0, p.line)),
        (
            &mut w.hovered,
            p.button_hover,
            Stroke::new(1.0, p.control_line),
        ),
        // egui dùng trạng thái này cho cả control đang giữ focus bàn phím.
        (
            &mut w.active,
            p.button_hover,
            Stroke::new(2.0, p.accent_text),
        ),
        (&mut w.open, p.button_hover, Stroke::new(1.0, p.accent_text)),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = line;
        state.fg_stroke = Stroke::new(1.5, p.text);
        state.corner_radius = CornerRadius::same(8);
        state.expansion = 0.0;
    }
    // Rãnh slider lấy `inactive.bg_fill`; núm lấy nét của từng trạng thái.
    w.inactive.bg_fill = mix(p.button, p.control_line, 0.35);
}

/// Mặt bàn và cạnh bàn, pha từ nền và viền của theme đang dùng: bàn không có bảng màu riêng.
pub fn desk_top(p: &Palette) -> Color32 {
    mix(p.base, p.control_line, 0.2)
}

pub fn desk_edge(p: &Palette) -> Color32 {
    mix(p.base, p.control_line, 0.08)
}

pub fn opaque(c: Color32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgb(r, g, b)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD.into()))
}

/// Font mặc định của egui thiếu một số chữ tiếng Việt; dùng Segoe UI có sẵn của Windows.
pub fn install_fonts(ctx: &egui::Context) {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let dir = std::path::Path::new(&windows).join("Fonts");
    let mut fonts = FontDefinitions::default();
    let mut load = |name: &str, file: &str| match std::fs::read(dir.join(file)) {
        Ok(bytes) => {
            let data = Arc::new(FontData::from_owned(bytes));
            fonts.font_data.insert(name.into(), data);
            true
        }
        Err(e) => {
            log(&format!("Không nạp được font {file}: {e}"));
            false
        }
    };
    let (regular, bold) = (
        load("Segoe UI", "segoeui.ttf"),
        load("Segoe UI Semibold", "seguisb.ttf"),
    );
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let with = |names: &[(&str, bool)]| -> Vec<String> {
        let loaded = names.iter().filter(|(_, ok)| *ok);
        loaded
            .map(|(name, _)| (*name).to_owned())
            .chain(fallback.iter().cloned())
            .collect()
    };
    let body = with(&[("Segoe UI", regular)]);
    let heading = with(&[("Segoe UI Semibold", bold), ("Segoe UI", regular)]);
    // Số của Segoe UI rộng bằng nhau, nên bảng số liệu dùng cùng font mà cột vẫn thẳng.
    fonts.families.insert(FontFamily::Monospace, body.clone());
    fonts.families.insert(FontFamily::Proportional, body);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), heading);
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Màu thấy trên màn hình khi `top` (có alpha) nằm trên `behind`.
    fn over(top: Color32, behind: Color32) -> Color32 {
        mix(behind, opaque(top), f32::from(top.a()) / 255.0)
    }

    /// Mọi tổ hợp của tông, Dark và kính.
    fn every_look() -> impl Iterator<Item = (AccentChoice, bool, bool)> {
        let modes = [(false, false), (false, true), (true, false), (true, true)];
        AccentChoice::ALL
            .into_iter()
            .flat_map(move |tone| modes.map(|(dark, glass)| (tone, dark, glass)))
    }

    /// Chữ phải đọc được ở mọi tông, cả khi phía sau kính là trắng hoặc đen hoàn toàn.
    #[test]
    fn text_is_readable_in_every_theme_over_any_background() {
        for (dark, glass) in [(false, false), (false, true), (true, false), (true, true)] {
            for tone in AccentChoice::ALL {
                let p = Palette::new(dark, tone, glass);
                for behind in [Color32::BLACK, Color32::WHITE] {
                    let content = over(p.content, behind);
                    let card = over(p.card, content);
                    let panel = over(p.panel, behind);
                    let check = |name: &str, fg, bg, min: f32| {
                        let ratio = contrast(fg, bg);
                        assert!(
                            ratio >= min,
                            "{name} dark={dark} glass={glass} {tone:?} sau {behind:?}: {ratio:.2}"
                        );
                    };
                    for (name, bg) in [("thẻ", card), ("panel", panel)] {
                        check(name, p.text, bg, 7.0);
                        check(name, p.weak, bg, 4.5);
                    }
                    check("tiêu đề trang", p.text, content, 4.5);
                    check("tốt", p.good, card, 4.5);
                    check("cảnh báo", p.warn, card, 4.5);
                    check("lỗi", p.error, card, 4.5);
                    check("màu nhấn", p.accent_text, card, 4.0);
                    check("viền control", p.control_line, card, 3.0);
                }
                assert!(contrast(p.on_accent, p.accent) >= 4.4, "{tone:?}");
                assert!(contrast(p.text, p.button) >= 7.0);
                assert!(contrast(p.weak, p.sunken) >= 4.5);
            }
        }
    }

    /// Ngưỡng WCAG AA trên mọi bề mặt của mọi tông: 4,5 với chữ, 3 với nét vẽ và ranh giới control.
    #[test]
    fn every_tone_meets_wcag_on_every_surface() {
        for (tone, dark, glass) in every_look() {
            let p = Palette::new(dark, tone, glass);
            let check = |name: &str, fg, bg, min: f32| {
                let ratio = contrast(fg, bg);
                assert!(
                    ratio >= min,
                    "{name} {tone:?} dark={dark} glass={glass}: {ratio:.2} < {min}"
                );
            };
            for behind in [Color32::BLACK, Color32::WHITE] {
                let card = over(p.card, over(p.content, behind));
                let panel = over(p.panel, behind);
                check("màu nhấn trên thẻ", p.accent_text, card, 4.5);
                check("icon trang đang mở", p.accent_text, panel, 3.0);
                for (name, bg) in [("thẻ", card), ("panel", panel)] {
                    check(name, p.mark, bg, 3.0);
                    check(name, p.accent, bg, 3.0);
                }
                for (i, bar) in p.logo.into_iter().chain(p.logo_idle).enumerate() {
                    check(&format!("logo {i}"), bar, panel, 3.0);
                }
                // Header hiện trạng thái bằng các màu này.
                check("tốt trên header", p.good, panel, 4.2);
                check("cảnh báo trên header", p.warn, panel, 4.2);
                check("lỗi trên header", p.error, panel, 4.2);
            }
            check("nút chính", p.on_accent, p.accent, 4.5);
            check("nút lỗi", on(p.error), p.error, 4.5);
            check("chữ trên nút", p.text, p.button_hover, 7.0);
            check("trang đang mở", p.accent_text, p.button, 3.0);
            check("chữ phụ trong ô chìm", p.weak, p.sunken, 4.5);
            for c in [p.accent_text, p.spectrum, p.good, p.warn, p.error, p.mark] {
                check("nét trên biểu đồ và thanh đo", c, p.sunken, 3.0);
            }
        }
    }

    /// Bàn phòng thu chỉ dùng màu pha từ bảng màu của theme, nên phải đọc được ở mọi tổ hợp: chữ
    /// trên cạnh bàn và trong màn hình, đường viền của các món trên mặt bàn.
    #[test]
    fn the_desk_is_readable_in_every_theme() {
        for dark in [false, true] {
            for glass in [false, true] {
                for tone in AccentChoice::ALL {
                    let p = Palette::new(dark, tone, glass);
                    let check = |name: &str, fg, bg, min: f32| {
                        let ratio = contrast(fg, bg);
                        let what = format!("{name} dark={dark} glass={glass} {tone:?}");
                        assert!(ratio >= min, "{what}: {ratio:.2} < {min}");
                    };
                    for (name, bg) in [
                        ("cạnh bàn", desk_edge(&p)),
                        ("màn hình", p.sunken),
                        ("thân máy", opaque(p.card)),
                    ] {
                        check(name, p.text, bg, 7.0);
                        check(name, p.weak, bg, 4.5);
                        check(name, p.good, bg, 4.2);
                        check(name, p.warn, bg, 4.2);
                        check(name, p.error, bg, 4.2);
                    }
                    check("chữ phụ trên phím", p.weak, p.button, 4.5);
                    check("viền phím", p.control_line, desk_edge(&p), 2.7);
                    // Mặt bàn đứng giữa nền và viền: thấy được là một mặt phẳng khác mà không lấn các món.
                    let top = desk_top(&p);
                    assert_eq!((top.a(), desk_edge(&p).a()), (255, 255));
                    assert!(
                        distance(top, opaque(p.base)) >= 0.02,
                        "mặt bàn chìm vào nền"
                    );
                    check("viền món đồ trên mặt bàn", p.control_line, top, 2.0);
                }
            }
        }
    }

    /// Khoảng cách cảm nhận trong OKLab; dưới khoảng 0,1 là dễ nhầm khi nhìn lướt.
    fn distance(a: Color32, b: Color32) -> f32 {
        let lab = |c: Color32| {
            let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| {
                let v = f32::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            let l = (0.4122 * r + 0.5363 * g + 0.0515 * b).cbrt();
            let m = (0.2119 * r + 0.6807 * g + 0.1074 * b).cbrt();
            let s = (0.0883 * r + 0.2817 * g + 0.6300 * b).cbrt();
            [
                0.2105 * l + 0.7936 * m - 0.0041 * s,
                1.978 * l - 2.4286 * m + 0.4506 * s,
                0.0259 * l + 0.7828 * m - 0.8087 * s,
            ]
        };
        let (a, b) = (lab(a), lab(b));
        (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
    }

    #[test]
    fn status_colors_are_not_mistaken_for_the_accents() {
        for (tone, dark, _) in every_look() {
            let p = Palette::new(dark, tone, false);
            let status = [("tốt", p.good), ("cảnh báo", p.warn), ("lỗi", p.error)];
            for (i, (name, color)) in status.iter().enumerate() {
                let accents = [("màu nhấn", p.accent), ("vạch nhấn", p.mark)];
                for (other, c) in status[i + 1..].iter().chain(&accents) {
                    let d = distance(*color, *c);
                    assert!(
                        d >= 0.1,
                        "{name} giống {other}, {tone:?} dark={dark}: {d:.3}"
                    );
                }
            }
        }
    }

    /// Tông nào cũng đổi cả nền, thẻ, viền và chữ chứ không chỉ màu nhấn, và mọi bề mặt của nó đều ngả đúng màu.
    #[test]
    fn every_tone_replaces_the_whole_palette() {
        let parts = |p: &Palette| {
            [
                p.base,
                p.panel,
                p.content,
                p.card,
                p.sunken,
                p.button,
                p.button_hover,
                p.line,
                p.control_line,
                p.text,
                p.weak,
                p.accent,
                p.mark,
                p.spectrum,
                p.logo[0],
                p.logo[4],
            ]
        };
        for (tone, dark, glass) in every_look() {
            let p = Palette::new(dark, tone, glass);
            for other in AccentChoice::ALL.into_iter().filter(|t| *t != tone) {
                let other = Palette::new(dark, other, glass);
                for (i, (a, b)) in parts(&p).into_iter().zip(parts(&other)).enumerate() {
                    assert_ne!(a, b, "{tone:?} dark={dark}: màu {i}");
                }
            }
            for (i, c) in parts(&p)[..13].iter().enumerate() {
                let [r, g, b, _] = c.to_srgba_unmultiplied();
                let fits = match tone {
                    AccentChoice::NineVox => r >= g && r >= b,
                    AccentChoice::Green => g >= r && g >= b,
                    AccentChoice::Blue => b >= r && b >= g,
                };
                assert!(fits, "{tone:?} dark={dark}: màu {i} là {c:?}");
            }
            let depth = |c| luminance(opaque(c));
            assert!(depth(p.panel) < depth(p.content), "header sâu hơn");
            assert!(depth(p.content) < depth(p.card), "thẻ nổi lên");
            // Nền của trang đang mở và của nút phải tách khỏi header và thẻ.
            for behind in [p.panel, p.card] {
                let d = distance(p.button, opaque(behind));
                assert!(d >= 0.05, "nút chìm vào nền, {tone:?} dark={dark}: {d:.3}");
            }
        }
    }

    #[test]
    fn without_glass_every_surface_is_opaque() {
        for (tone, dark, _) in every_look() {
            let p = Palette::new(dark, tone, false);
            for c in [p.base, p.panel, p.content, p.card] {
                assert_eq!(c.a(), 255);
            }
            let glass = Palette::new(dark, tone, true);
            assert!(glass.content.a() < 255 && glass.card.a() > 230);
            assert!(glass.panel.a() < 255);
        }
    }

    #[test]
    fn glass_falls_back_whenever_something_is_missing() {
        let good = SystemLook {
            transparency: true,
            build: GLASS_BUILD,
            ..Default::default()
        };
        assert!(glass_wanted(GlassChoice::Auto, &good, true));
        assert!(!glass_wanted(GlassChoice::Off, &good, true));
        assert!(
            !glass_wanted(GlassChoice::On, &good, false),
            "bề mặt không alpha"
        );
        for bad in [
            SystemLook {
                build: 19_045,
                ..good
            },
            SystemLook {
                high_contrast: true,
                ..good
            },
        ] {
            assert!(!glass_wanted(GlassChoice::On, &bad, true));
        }
        let no_effects = SystemLook {
            transparency: false,
            ..good
        };
        assert!(!glass_wanted(GlassChoice::Auto, &no_effects, true));
        assert!(glass_wanted(GlassChoice::On, &no_effects, true));
    }
}
