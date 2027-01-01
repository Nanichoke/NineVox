//! Icon nét vẽ bằng code, trên lưới 24x24, và logo chín sóng.

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2, vec2};

use crate::logo::{self, BARS, LogoState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Overview,
    Noise,
    Eq,
    Voice,
    Devices,
    Profile,
    Settings,
    Diagnostics,
    Mic,
    MicOff,
    Play,
    Stop,
    Power,
    Undo,
    Record,
    Folder,
    Copy,
    Paste,
    Refresh,
    Check,
    Cross,
    Clock,
    Eye,
    Warning,
    Info,
    Plus,
    Trash,
    Edit,
    Import,
    Export,
    Reset,
    Save,
    Cable,
    Chat,
    Keyboard,
    Palette,
    Window,
    Compress,
    Limit,
    Gate,
    Rumble,
    Headphones,
    Star,
    StarFull,
    Desk,
    Back,
    /// Dấu "mở ra" cạnh nhãn của một món bấm được.
    Open,
    /// Nút mở danh sách.
    More,
}

enum Part {
    /// Đường gấp khúc hở.
    Line(&'static [(f32, f32)]),
    /// Đa giác kín, chỉ viền.
    Loop(&'static [(f32, f32)]),
    /// Đa giác lồi, tô đặc.
    Solid(&'static [(f32, f32)]),
    /// Vòng tròn rỗng: tâm x, y, bán kính.
    Ring(f32, f32, f32),
    /// Chấm đặc.
    Dot(f32, f32, f32),
    /// Cung tròn: tâm, bán kính, góc đầu và cuối theo độ, chiều kim đồng hồ từ hướng phải.
    Arc(f32, f32, f32, f32, f32),
}

use Part::{Arc, Dot, Line, Loop, Ring, Solid};

const STAR: Part = Loop(&[
    (12., 3.),
    (14.5, 9.2),
    (21., 9.7),
    (16., 13.9),
    (17.6, 20.3),
    (12., 16.8),
    (6.4, 20.3),
    (8., 13.9),
    (3., 9.7),
    (9.5, 9.2),
]);

fn parts(icon: Icon) -> &'static [Part] {
    const PAGE: Part = Loop(&[(6., 3.), (14., 3.), (18., 7.), (18., 21.), (6., 21.)]);
    match icon {
        Icon::Overview => &[Line(&[
            (2., 12.),
            (6., 12.),
            (9., 4.),
            (14., 20.),
            (17., 12.),
            (22., 12.),
        ])],
        Icon::Noise => &[
            Line(&[(3., 10.), (3., 14.)]),
            Line(&[(7., 6.), (7., 18.)]),
            Line(&[(11., 3.), (11., 21.)]),
            Line(&[(15., 9.), (15., 15.)]),
            Dot(18.5, 12., 1.),
            Dot(21.5, 12., 1.),
        ],
        Icon::Eq => &[
            Line(&[(5., 3.), (5., 21.)]),
            Line(&[(12., 3.), (12., 21.)]),
            Line(&[(19., 3.), (19., 21.)]),
            Dot(5., 15., 2.6),
            Dot(12., 8., 2.6),
            Dot(19., 13., 2.6),
        ],
        Icon::Voice => &[
            Ring(9., 8., 4.),
            Arc(9., 21., 7., 180., 360.),
            Arc(14., 8., 5., 300., 420.),
            Arc(14., 8., 8.5, 305., 415.),
        ],
        Icon::Headphones => &[
            Arc(12., 12.5, 8.5, 180., 360.),
            Line(&[(3.5, 12.5), (3.5, 16.)]),
            Line(&[(20.5, 12.5), (20.5, 16.)]),
            Loop(&[(3.5, 14.), (7.5, 14.), (7.5, 20.), (3.5, 20.)]),
            Loop(&[(16.5, 14.), (20.5, 14.), (20.5, 20.), (16.5, 20.)]),
        ],
        Icon::Star => &[STAR],
        // Ngôi sao không lồi nên tô bằng năm cánh, mỗi cánh từ tâm ra một đỉnh.
        Icon::StarFull => &[
            Solid(&[(12., 12.6), (9.5, 9.2), (12., 3.), (14.5, 9.2)]),
            Solid(&[(12., 12.6), (14.5, 9.2), (21., 9.7), (16., 13.9)]),
            Solid(&[(12., 12.6), (16., 13.9), (17.6, 20.3), (12., 16.8)]),
            Solid(&[(12., 12.6), (12., 16.8), (6.4, 20.3), (8., 13.9)]),
            Solid(&[(12., 12.6), (8., 13.9), (3., 9.7), (9.5, 9.2)]),
            STAR,
        ],
        Icon::Desk => &[
            Loop(&[(6., 3.), (18., 3.), (18., 11.), (6., 11.)]),
            Line(&[(12., 11.), (12., 15.)]),
            Line(&[(2., 15.), (22., 15.)]),
            Line(&[(4., 15.), (4., 21.)]),
            Line(&[(20., 15.), (20., 21.)]),
        ],
        Icon::Back => &[
            Line(&[(10., 5.), (3., 12.), (10., 19.)]),
            Line(&[(3., 12.), (21., 12.)]),
        ],
        Icon::Open => &[Line(&[(9., 5.), (16., 12.), (9., 19.)])],
        Icon::More => &[Line(&[(5., 9.), (12., 16.), (19., 9.)])],
        // Phích cắm, để không lẫn với mic của trang Đổi giọng trên bàn.
        Icon::Devices => &[
            Line(&[(9., 2.), (9., 8.)]),
            Line(&[(15., 2.), (15., 8.)]),
            Loop(&[
                (5., 8.),
                (19., 8.),
                (19., 12.),
                (15., 17.),
                (9., 17.),
                (5., 12.),
            ]),
            Line(&[(12., 17.), (12., 22.)]),
        ],
        Icon::Mic => MIC,
        Icon::MicOff => &[
            Loop(&[
                (9., 5.),
                (10., 3.),
                (14., 3.),
                (15., 5.),
                (15., 11.),
                (14., 13.),
                (10., 13.),
                (9., 11.),
            ]),
            Arc(12., 11., 7., 0., 180.),
            Line(&[(12., 18.), (12., 21.)]),
            Line(&[(3., 3.), (21., 21.)]),
        ],
        Icon::Profile => &[Loop(&[
            (6., 3.),
            (18., 3.),
            (18., 21.),
            (12., 16.),
            (6., 21.),
        ])],
        Icon::Settings => &[
            Ring(12., 12., 3.2),
            Ring(12., 12., 7.),
            Line(&[(12., 5.), (12., 2.)]),
            Line(&[(12., 19.), (12., 22.)]),
            Line(&[(5., 12.), (2., 12.)]),
            Line(&[(19., 12.), (22., 12.)]),
            Line(&[(7., 7.), (5., 5.)]),
            Line(&[(17., 17.), (19., 19.)]),
            Line(&[(17., 7.), (19., 5.)]),
            Line(&[(7., 17.), (5., 19.)]),
        ],
        Icon::Diagnostics => &[
            Line(&[(3., 3.), (3., 21.), (21., 21.)]),
            Line(&[(7., 16.), (11., 10.), (15., 13.), (20., 5.)]),
        ],
        Icon::Play => &[Loop(&[(7., 4.), (20., 12.), (7., 20.)])],
        Icon::Stop => &[Loop(&[(6., 6.), (18., 6.), (18., 18.), (6., 18.)])],
        Icon::Power => &[
            Arc(12., 13., 8., -52., 232.),
            Line(&[(12., 2.5), (12., 11.5)]),
        ],
        Icon::Undo => &[
            Line(&[(8., 4.), (3., 9.), (8., 14.)]),
            Line(&[(3., 9.), (14., 9.)]),
            Arc(14., 14.5, 5.5, 270., 450.),
            Line(&[(14., 20.), (9., 20.)]),
        ],
        Icon::Record => &[Ring(12., 12., 9.), Dot(12., 12., 4.5)],
        Icon::Folder => &[Loop(&[
            (3., 5.),
            (9., 5.),
            (11., 8.),
            (21., 8.),
            (21., 19.),
            (3., 19.),
        ])],
        Icon::Copy => &[
            Loop(&[(9., 9.), (20., 9.), (20., 21.), (9., 21.)]),
            Line(&[(5., 15.), (4., 15.), (4., 3.), (15., 3.), (15., 5.)]),
        ],
        Icon::Paste => &[
            Loop(&[(5., 5.), (19., 5.), (19., 21.), (5., 21.)]),
            Loop(&[(9., 3.), (15., 3.), (15., 7.), (9., 7.)]),
            Line(&[(9., 12.), (15., 12.)]),
            Line(&[(9., 16.), (13., 16.)]),
        ],
        Icon::Refresh => &[
            Arc(12., 12., 8., 300., 570.),
            Line(&[(16., 1.), (16., 6.), (11., 6.)]),
        ],
        Icon::Check => &[Line(&[(4., 12.), (10., 18.), (20., 6.)])],
        Icon::Cross => &[Line(&[(5., 5.), (19., 19.)]), Line(&[(19., 5.), (5., 19.)])],
        Icon::Clock => &[
            Ring(12., 12., 9.),
            Line(&[(12., 6.), (12., 12.), (16., 14.)]),
        ],
        Icon::Eye => &[
            Loop(&[
                (2., 12.),
                (7., 6.5),
                (12., 5.),
                (17., 6.5),
                (22., 12.),
                (17., 17.5),
                (12., 19.),
                (7., 17.5),
            ]),
            Ring(12., 12., 3.),
        ],
        Icon::Warning => &[
            Loop(&[(12., 3.), (22., 20.), (2., 20.)]),
            Line(&[(12., 9.), (12., 14.)]),
            Dot(12., 17., 1.2),
        ],
        Icon::Info => &[
            Ring(12., 12., 9.),
            Line(&[(12., 11.), (12., 16.5)]),
            Dot(12., 7.6, 1.2),
        ],
        Icon::Plus => &[
            Line(&[(12., 4.), (12., 20.)]),
            Line(&[(4., 12.), (20., 12.)]),
        ],
        Icon::Trash => &[
            Line(&[(3., 6.), (21., 6.)]),
            Line(&[(5., 6.), (6., 21.), (18., 21.), (19., 6.)]),
            Line(&[(9., 6.), (9., 3.), (15., 3.), (15., 6.)]),
            Line(&[(10., 10.), (10., 17.)]),
            Line(&[(14., 10.), (14., 17.)]),
        ],
        Icon::Edit => &[
            Loop(&[(4., 20.), (5., 15.), (16., 4.), (20., 8.), (9., 19.)]),
            Line(&[(13., 7.), (17., 11.)]),
        ],
        Icon::Import => &[
            Line(&[(12., 3.), (12., 15.)]),
            Line(&[(7., 10.), (12., 15.), (17., 10.)]),
            Line(&[(4., 16.), (4., 21.), (20., 21.), (20., 16.)]),
        ],
        Icon::Export => &[
            Line(&[(12., 15.), (12., 3.)]),
            Line(&[(7., 8.), (12., 3.), (17., 8.)]),
            Line(&[(4., 16.), (4., 21.), (20., 21.), (20., 16.)]),
        ],
        Icon::Reset => &[
            Arc(12., 12., 8., 240., 510.),
            Line(&[(8., 1.), (8., 6.), (13., 6.)]),
        ],
        Icon::Save => &[PAGE, Line(&[(9., 13.), (11.5, 16.), (15.5, 10.)])],
        Icon::Cable => &[
            Loop(&[(3., 8.), (9., 8.), (9., 16.), (3., 16.)]),
            Line(&[(9., 12.), (15., 12.)]),
            Loop(&[(15., 8.), (21., 8.), (21., 16.), (15., 16.)]),
        ],
        Icon::Chat => &[
            Loop(&[
                (3., 4.),
                (21., 4.),
                (21., 16.),
                (12., 16.),
                (7., 21.),
                (7., 16.),
                (3., 16.),
            ]),
            Line(&[(8., 10.), (16., 10.)]),
        ],
        Icon::Keyboard => &[
            Loop(&[(2., 6.), (22., 6.), (22., 18.), (2., 18.)]),
            Dot(6., 10., 1.),
            Dot(10., 10., 1.),
            Dot(14., 10., 1.),
            Dot(18., 10., 1.),
            Line(&[(8., 14.5), (16., 14.5)]),
        ],
        Icon::Palette => &[
            Ring(12., 12., 9.),
            Dot(8.5, 9.5, 1.5),
            Dot(14., 8., 1.5),
            Dot(16.5, 13., 1.5),
            Dot(9., 15., 1.5),
        ],
        Icon::Window => &[
            Loop(&[(3., 4.), (21., 4.), (21., 20.), (3., 20.)]),
            Line(&[(3., 9.), (21., 9.)]),
        ],
        Icon::Compress => &[
            Line(&[(3., 21.), (12., 11.), (21., 7.)]),
            Line(&[(3., 3.), (3., 21.), (21., 21.)]),
        ],
        Icon::Limit => &[
            Line(&[(3., 5.), (21., 5.)]),
            Line(&[(3., 19.), (7., 9.), (11., 19.), (15., 9.), (19., 19.)]),
        ],
        Icon::Gate => &[Line(&[
            (3., 18.),
            (9., 18.),
            (9., 6.),
            (15., 6.),
            (15., 18.),
            (21., 18.),
        ])],
        Icon::Rumble => &[Line(&[
            (3., 20.),
            (8., 18.),
            (11., 9.),
            (14., 6.),
            (21., 6.),
        ])],
    }
}

const MIC: &[Part] = &[
    Loop(&[
        (9., 5.),
        (10., 3.),
        (14., 3.),
        (15., 5.),
        (15., 11.),
        (14., 13.),
        (10., 13.),
        (9., 11.),
    ]),
    Arc(12., 11., 7., 0., 180.),
    Line(&[(12., 18.), (12., 21.)]),
    Line(&[(8., 21.), (16., 21.)]),
];

pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let scale = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - vec2(12.0, 12.0) * scale;
    let at = |x: f32, y: f32| origin + vec2(x, y) * scale;
    let stroke = Stroke::new((1.9 * scale).max(1.3), color);
    let points =
        |list: &[(f32, f32)]| -> Vec<Pos2> { list.iter().map(|(x, y)| at(*x, *y)).collect() };
    for part in parts(icon) {
        match part {
            Line(list) => {
                painter.add(Shape::line(points(list), stroke));
            }
            Loop(list) => {
                painter.add(Shape::closed_line(points(list), stroke));
            }
            Solid(list) => {
                painter.add(Shape::convex_polygon(points(list), color, Stroke::NONE));
            }
            Ring(x, y, r) => {
                painter.circle_stroke(at(*x, *y), r * scale, stroke);
            }
            Dot(x, y, r) => {
                painter.circle_filled(at(*x, *y), r * scale, color);
            }
            Arc(x, y, r, from, to) => {
                let curve = (0..=20)
                    .map(|i| {
                        let angle = (from + (to - from) * i as f32 / 20.0).to_radians();
                        at(x + r * angle.cos(), y + r * angle.sin())
                    })
                    .collect();
                painter.add(Shape::line(curve, stroke));
            }
        }
    }
}

/// Logo chín sóng. `level` 0..1 cho các thanh vươn theo tiếng.
pub fn logo(
    painter: &Painter,
    rect: Rect,
    state: LogoState,
    level: f32,
    colors: [Color32; BARS],
    alert: Color32,
) {
    let shape = logo::shape(state, level);
    let side = rect.width().min(rect.height());
    let origin = rect.center() - vec2(side, side) / 2.0;
    let at = |p: logo::Point| pos2(origin.x + p[0] * side, origin.y + p[1] * side);
    let line = |from, to, half: f32, color| {
        let (from, to, half) = (at(from), at(to), half * side);
        painter.line_segment([from, to], Stroke::new(half * 2.0, color));
        painter.circle_filled(from, half, color);
        painter.circle_filled(to, half, color);
    };
    for ((from, to), color) in shape.bars.into_iter().zip(colors) {
        line(from, to, shape.half_width, color);
    }
    if let Some((from, to)) = shape.slash {
        line(from, to, shape.half_width * 1.3, alert);
    }
    if let Some((center, radius)) = shape.badge {
        painter.circle_filled(at(center), radius * side, alert);
    }
}
