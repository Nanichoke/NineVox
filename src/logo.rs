//! Logo chín thanh sóng xòe như chín đuôi. Một bộ hình học dùng chung cho cửa sổ, icon taskbar và
//! icon tray; không có file ảnh nào.

use crate::config::AccentChoice;
use crate::i18n::t;

pub const BARS: usize = 9;

/// Màu RGB của từng thanh, từ trái sang phải.
pub type BarColors = [[u8; 3]; BARS];

/// Màu logo của từng tông, từ thanh giữa ra ngoài: cam - hồng - crimson, vàng chanh - lá - ngọc, hay lam ngọc - lam - chàm.
/// Nền sáng dùng tông đậm hơn để vẫn rõ nét.
pub fn bars(tone: AccentChoice, on_light: bool) -> BarColors {
    let from_center = match (tone, on_light) {
        (AccentChoice::NineVox, false) => [
            [255, 179, 71],
            [255, 133, 71],
            [255, 90, 120],
            [242, 47, 85],
            [228, 0, 43],
        ],
        (AccentChoice::NineVox, true) => [
            [199, 74, 8],
            [207, 58, 36],
            [216, 27, 96],
            [212, 0, 42],
            [168, 0, 36],
        ],
        (AccentChoice::Green, false) => [
            [214, 238, 96],
            [146, 228, 92],
            [64, 214, 120],
            [20, 186, 122],
            [0, 158, 116],
        ],
        (AccentChoice::Green, true) => [
            [104, 122, 0],
            [58, 126, 16],
            [14, 122, 64],
            [0, 110, 76],
            [0, 90, 72],
        ],
        (AccentChoice::Blue, false) => [
            [112, 234, 236],
            [84, 204, 250],
            [92, 168, 255],
            [64, 132, 252],
            [80, 108, 240],
        ],
        (AccentChoice::Blue, true) => [
            [0, 126, 150],
            [0, 112, 186],
            [24, 96, 212],
            [32, 74, 192],
            [48, 50, 164],
        ],
    };
    std::array::from_fn(|i| from_center[i.abs_diff(BARS / 2)])
}

/// Trạng thái mà logo thể hiện, bằng cả hình lẫn màu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogoState {
    Running,
    /// Các thanh thu ngắn.
    #[default]
    Stopped,
    /// Xám, có vạch chéo.
    Muted,
    /// Đủ chín thanh, màu trung tính.
    Bypass,
    /// Thanh ngắn, chấm đỏ ở góc.
    Error,
}

impl LogoState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => t!("đang chạy", "running"),
            Self::Stopped => t!("đã dừng", "stopped"),
            Self::Muted => t!("đang tắt mic", "mic muted"),
            Self::Bypass => t!("đang gửi tiếng gốc (A)", "sending original (A)"),
            Self::Error => t!("lỗi thiết bị", "device error"),
        }
    }
}

/// Tọa độ trong ô vuông đơn vị, gốc ở góc trên trái.
pub type Point = [f32; 2];

pub struct Shape {
    pub bars: [(Point, Point); BARS],
    pub half_width: f32,
    pub slash: Option<(Point, Point)>,
    /// Tâm và bán kính chấm báo lỗi.
    pub badge: Option<(Point, f32)>,
}

/// `level` 0..1 làm các thanh vươn theo mức tiếng khi đang chạy; 1 là dáng logo chuẩn.
pub fn shape(state: LogoState, level: f32) -> Shape {
    const TIPS: [f32; BARS] = [0.41, 0.52, 0.49, 0.66, 0.74, 0.66, 0.49, 0.52, 0.41];
    const ROOT: f32 = 0.22;
    const CENTER: Point = [0.5, 0.86];
    let short = matches!(state, LogoState::Stopped | LogoState::Error);
    let bars = std::array::from_fn(|i| {
        let angle = (i as f32 - 4.0) * 20f32.to_radians();
        let (sin, cos) = angle.sin_cos();
        let tip = if short {
            0.36
        } else {
            ROOT + (TIPS[i] - ROOT) * (0.55 + 0.45 * level.clamp(0.0, 1.0))
        };
        let at = |r: f32| [CENTER[0] + r * sin, CENTER[1] - r * cos];
        (at(ROOT), at(tip))
    });
    Shape {
        bars,
        half_width: 0.032,
        slash: (state == LogoState::Muted).then_some(([0.14, 0.14], [0.86, 0.86])),
        badge: (state == LogoState::Error).then_some(([0.78, 0.24], 0.17)),
    }
}

fn distance([x, y]: Point, (a, b): (Point, Point)) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let along = ((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy).max(1e-9);
    let t = along.clamp(0.0, 1.0);
    (x - a[0] - t * dx).hypot(y - a[1] - t * dy)
}

/// Vẽ logo thành ảnh RGBA (alpha rời) cạnh `size`, có khử răng cưa.
pub fn rasterize(state: LogoState, size: usize, colors: &BarColors, alert: [u8; 3]) -> Vec<u8> {
    let shape = shape(state, 1.0);
    let pixel = 1.0 / size as f32;
    // Icon nhỏ cần nét tối thiểu khoảng một điểm ảnh rưỡi mới nhìn rõ.
    let half = shape.half_width.max(0.7 * pixel);
    let cover = |d: f32| (0.5 - d / pixel).clamp(0.0, 1.0);
    let mut rgba = Vec::with_capacity(size * size * 4);
    for i in 0..size * size {
        let p = [
            ((i % size) as f32 + 0.5) * pixel,
            ((i / size) as f32 + 0.5) * pixel,
        ];
        // Thanh phủ điểm này nhiều nhất quyết định màu.
        let (mut alpha, mut rgb) = (0.0, colors[0]);
        for (bar, color) in shape.bars.iter().zip(colors) {
            let c = cover(distance(p, *bar) - half);
            if c > alpha {
                (alpha, rgb) = (c, *color);
            }
        }
        if let Some(slash) = shape.slash {
            let d = distance(p, slash);
            // Khoét một viền trống quanh vạch để nó tách khỏi các thanh.
            alpha *= 1.0 - cover(d - half * 1.3 - 1.2 * pixel);
            let line = cover(d - half * 1.3);
            if line > alpha {
                (alpha, rgb) = (line, alert);
            }
        }
        if let Some((center, radius)) = shape.badge {
            let d = (p[0] - center[0]).hypot(p[1] - center[1]);
            alpha *= 1.0 - cover(d - radius - 1.2 * pixel);
            let dot = cover(d - radius);
            if dot > alpha {
                (alpha, rgb) = (dot, alert);
            }
        }
        rgba.extend([rgb[0], rgb[1], rgb[2], (alpha * 255.0).round() as u8]);
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [LogoState; 5] = [
        LogoState::Running,
        LogoState::Stopped,
        LogoState::Muted,
        LogoState::Bypass,
        LogoState::Error,
    ];

    #[test]
    fn everything_stays_inside_the_square() {
        for state in ALL {
            let s = shape(state, 1.0);
            let w = s.half_width;
            for (a, b) in s.bars {
                for v in [a[0], a[1], b[0], b[1]] {
                    assert!((w..=1.0 - w).contains(&v), "{state:?} {v}");
                }
            }
        }
    }

    /// Đếm số vùng có màu trên một cung đi ngang qua các thanh: phải thấy đủ chín thanh rời nhau.
    #[test]
    fn nine_separate_bars_are_visible() {
        let size = 128;
        let image = rasterize(LogoState::Running, size, &[[255; 3]; BARS], [255, 0, 0]);
        let mut inside = false;
        let mut count = 0;
        for step in 0..=2000 {
            let angle = (-95.0 + 190.0 * step as f32 / 2000.0).to_radians();
            let x = (0.5 + 0.34 * angle.sin()) * size as f32;
            let y = (0.86 - 0.34 * angle.cos()) * size as f32;
            let alpha = image
                .get((y as usize * size + x as usize) * 4 + 3)
                .copied()
                .unwrap_or(0);
            let now = alpha > 127;
            count += usize::from(now && !inside);
            inside = now;
        }
        assert_eq!(count, BARS);
    }

    /// Mỗi thanh giữ đúng màu của nó, và dải màu của tông nào cũng đối xứng, chuyển dần từ giữa ra ngoài.
    #[test]
    fn every_tone_colors_every_bar() {
        let size = 128;
        for (tone, on_light) in AccentChoice::ALL
            .into_iter()
            .flat_map(|tone| [(tone, false), (tone, true)])
        {
            let colors = bars(tone, on_light);
            let image = rasterize(LogoState::Running, size, &colors, [0; 3]);
            for (i, (a, b)) in shape(LogoState::Running, 1.0).bars.iter().enumerate() {
                let at = |k: usize| ((a[k] + b[k]) / 2.0 * size as f32) as usize;
                let pixel = &image[(at(1) * size + at(0)) * 4..][..4];
                assert_eq!((&pixel[..3], pixel[3]), (&colors[i][..], 255), "thanh {i}");
                assert_eq!(colors[i], colors[BARS - 1 - i]);
            }
            assert!(colors[4][1] > colors[0][1], "{tone:?}: giữa sáng hơn ngoài");
            for other in AccentChoice::ALL.into_iter().filter(|t| *t != tone) {
                assert_ne!(colors, bars(other, on_light));
            }
        }
    }

    #[test]
    fn every_state_has_its_own_silhouette() {
        // So riêng kênh alpha: phân biệt được cả khi không thấy màu. Bypass và đang chạy cùng
        // dáng, khác màu.
        let alpha = |s| -> Vec<u8> {
            let image = rasterize(s, 32, &[[255; 3]; BARS], [255, 0, 0]);
            image.chunks(4).map(|p| p[3]).collect()
        };
        for (i, a) in ALL.iter().enumerate() {
            for b in &ALL[i + 1..] {
                let same = alpha(*a) == alpha(*b);
                let pair = [*a, *b] == [LogoState::Running, LogoState::Bypass];
                assert_eq!(same, pair, "{a:?} {b:?}");
            }
        }
    }
}
