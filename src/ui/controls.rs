//! Phần tay cầm của bàn phòng thu: núm RNNoise xoay quanh vòng, và chín cần gạt chỉnh band PEQ. Mười cần Gain ở trang EQ
//! cũng dùng phần này. Ở đây chỉ có phép tính và việc đọc chuột, phím; hình vẽ nằm trong `super::desk`.

use std::time::{Duration, Instant};

use eframe::egui::{
    Event, EventFilter, Id, Key, Modifiers, MouseWheelUnit, Pos2, Rangef, Rect, Response, Ui, Vec2,
    lerp, vec2,
};

use crate::dsp::settings::{BANDS, Band, BandKind, Eq, range};
use crate::logo::BARS;

/// Chuột đi chưa quá mức này thì vẫn là bấm, chưa phải kéo.
const SLOP: f32 = 2.0;
/// Lăn chuột hay gõ phím liên tiếp cách nhau ít hơn mức này là một lần chỉnh, nên cũng là một bước hoàn tác.
const PAUSE: Duration = Duration::from_millis(500);

// --- Núm xoay ---

/// Vòng của núm RNNoise. Góc tính bằng độ từ hướng phải, theo chiều kim đồng hồ như trên màn hình.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub center: Pos2,
    pub radius: f32,
}

impl Ring {
    /// Cung chạy từ góc dưới trái, qua đỉnh, tới góc dưới phải. Một phần tư vòng ở dưới là vùng chết.
    pub const FROM: f32 = 135.0;
    pub const SWEEP: f32 = 270.0;

    pub fn angle(fraction: f32) -> f32 {
        Self::FROM + Self::SWEEP * fraction.clamp(0.0, 1.0)
    }

    /// Điểm trên vòng ứng với góc này, cách tâm `reach` lần bán kính.
    pub fn point(&self, angle: f32, reach: f32) -> Pos2 {
        let (sin, cos) = angle.to_radians().sin_cos();
        self.center + self.radius * reach * vec2(cos, sin)
    }

    pub fn rect(&self) -> Rect {
        Rect::from_center_size(self.center, Vec2::splat(2.0 * self.radius))
    }

    pub fn contains(&self, at: Pos2) -> bool {
        self.center.distance(at) <= self.radius + 4.0
    }

    /// Hướng của con trỏ nhìn từ tâm. Quá gần tâm thì chỉ nhích một chút hướng đã quay nửa vòng, nên coi như không có.
    fn bearing(&self, at: Pos2) -> Option<f32> {
        let d = at - self.center;
        (d.length() > self.radius * 0.22).then(|| d.y.atan2(d.x).to_degrees())
    }
}

/// Một lần xoay núm. Giá trị đi theo góc con trỏ vừa quét thêm chứ không theo chỗ con trỏ đang đứng: mới chạm thì chưa
/// đổi gì, và đi qua vùng chết không bao giờ nhảy giữa 0 và 100 %.
#[derive(Clone, Copy, Debug)]
pub struct Turn {
    /// Chỗ của núm trên cung, tính cả phần con trỏ đã đi lố vào vùng chết.
    at: f32,
    bearing: Option<f32>,
}

impl Turn {
    /// Mỗi bên được đi lố nửa vùng chết, để quay lại thì núm vẫn nằm đúng dưới con trỏ.
    const SLACK: f32 = (360.0 - Ring::SWEEP) / 2.0 / Ring::SWEEP;

    pub fn new(ring: &Ring, pressed: Pos2, percent: f32) -> Self {
        Self {
            at: (percent / 100.0).clamp(0.0, 1.0),
            bearing: ring.bearing(pressed),
        }
    }

    /// Mức mới, tròn phần trăm như thanh trượt ở trang Giảm tiếng ồn.
    pub fn follow(&mut self, ring: &Ring, pointer: Pos2) -> f32 {
        let now = ring.bearing(pointer);
        if let (Some(old), Some(now)) = (self.bearing, now) {
            let swept = (now - old + 180.0).rem_euclid(360.0) - 180.0;
            self.at = (self.at + swept / Ring::SWEEP).clamp(-Self::SLACK, 1.0 + Self::SLACK);
        }
        self.bearing = now;
        (self.at.clamp(0.0, 1.0) * 100.0).round()
    }
}

// --- Cần gạt ---

/// Chín cần gạt của mixer, mỗi cần cách nhau một quãng tám.
pub const FADERS: [(f32, &str); BARS] = [
    (63.0, "63"),
    (125.0, "125"),
    (250.0, "250"),
    (500.0, "500"),
    (1000.0, "1k"),
    (2000.0, "2k"),
    (4000.0, "4k"),
    (8000.0, "8k"),
    (16_000.0, "16k"),
];

/// Band cách cần gạt xa hơn bấy nhiêu quãng tám thì không còn là band của cần đó.
const REACH: f32 = 0.6;

/// Độ cao trên rãnh ứng với `db`. Khoảng chạy đúng bằng khoảng gain của PEQ, nên band nào đặt ở trang EQ cũng hiện đúng chỗ.
pub fn fader_y(rail: Rangef, db: f32) -> f32 {
    let (low, high) = (*range::GAIN.start(), *range::GAIN.end());
    let t = ((db - low) / (high - low)).clamp(0.0, 1.0);
    lerp(rail.max..=rail.min, t)
}

/// Ngược của `fader_y`, tròn 0,1 dB như khi kéo điểm trên đồ thị PEQ. Ra khỏi rãnh thì dừng ở hai đầu.
pub fn fader_db(rail: Rangef, y: f32) -> f32 {
    let (low, high) = (*range::GAIN.start(), *range::GAIN.end());
    let t = ((rail.max - y) / rail.span().max(1.0)).clamp(0.0, 1.0);
    tenths(lerp(low..=high, t))
}

pub fn tenths(db: f32) -> f32 {
    (db * 10.0).round() / 10.0 + 0.0
}

/// Band PEQ đứng sau một cần gạt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strip {
    /// `None` khi cả mười band đều đang làm việc ở chỗ khác.
    pub band: Option<usize>,
    /// Mức band đang đặt. Band tắt không tác động gì, nên là 0.
    pub db: f32,
    /// Band còn trống: kéo cần thì nó được đặt vào đúng tần số của cần.
    pub spare: bool,
}

/// Khoảng cách theo quãng tám. Shelf tác động đều lên cả phía của nó, nên mọi cần ở phía đó đều coi như sát bên.
fn distance(band: &Band, fader: usize) -> f32 {
    let octaves = (FADERS[fader].0 / band.freq).log2();
    let inside = match band.kind {
        BandKind::LowShelf => octaves <= 0.0,
        BandKind::HighShelf => octaves >= 0.0,
        _ => false,
    };
    octaves.abs() * if inside { 0.1 } else { 1.0 }
}

/// Cần nào chỉnh band nào: cặp gần nhau nhất được ghép trước, mỗi band chỉ thuộc về một cần. Chỉ dựa vào loại, tần số và
/// việc band có bật không, nên đang kéo thì không cần nào đổi sang band khác.
pub fn strips(bands: &[Band; BANDS]) -> [Strip; BARS] {
    let mut strips = [Strip::default(); BARS];
    let mut used = [false; BANDS];
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (i, band) in bands.iter().enumerate() {
        if band.enabled && band.kind.has_gain() {
            pairs.extend((0..BARS).map(|fader| (distance(band, fader), fader, i)));
        }
    }
    pairs.retain(|(far, ..)| *far <= REACH);
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, fader, i) in pairs {
        if strips[fader].band.is_none() && !used[i] {
            used[i] = true;
            strips[fader] = Strip {
                band: Some(i),
                db: bands[i].gain_db,
                spare: false,
            };
        }
    }
    // Cần chưa có band: dùng band đang tắt ở ngay chỗ đó, không thì một band chưa làm gì cả.
    let nearest = |band: &Band| {
        (0..BARS)
            .min_by(|a, b| distance(band, *a).total_cmp(&distance(band, *b)))
            .filter(|fader| distance(band, *fader) <= REACH)
    };
    for spare in [false, true] {
        for (fader, strip) in strips.iter_mut().enumerate() {
            let fits = |band: &Band| match spare {
                false => !band.enabled && nearest(band) == Some(fader),
                // Không đổi gì trong tiếng và chưa được đặt mức nào, nên dời nó đi không mất gì.
                true => band.gain_db == 0.0,
            };
            let free = |i: &usize| !used[*i] && bands[*i].kind.has_gain() && fits(&bands[*i]);
            if strip.band.is_none()
                && let Some(i) = (0..BANDS).find(free)
            {
                used[i] = true;
                *strip = Strip {
                    band: Some(i),
                    db: 0.0,
                    spare,
                };
            }
        }
    }
    strips
}

/// Đặt một cần gạt, theo đúng luật của PEQ: band được bật, và preset chuyển sang Custom từ đường EQ đang nghe. Mức không
/// đổi thì không đụng vào gì. Trả về `false` khi cần này không có band nào để chỉnh.
pub fn set_fader(eq: &mut Eq, fader: usize, db: f32) -> bool {
    let mut bands = eq.bands();
    let strip = strips(&bands)[fader];
    let Some(i) = strip.band else {
        return false;
    };
    let db = tenths(db.clamp(*range::GAIN.start(), *range::GAIN.end()));
    // Thanh đơn giản cho ra gain lẻ hơn 0,1 dB; chạm nhẹ mà làm tròn nó thì đã mất preset.
    if db == tenths(strip.db) {
        return true;
    }
    if strip.spare {
        bands[i] = Band {
            enabled: true,
            kind: BandKind::Peaking,
            freq: FADERS[fader].0,
            gain_db: db,
            q: 1.0,
        };
    } else {
        bands[i].enabled = true;
        bands[i].gain_db = db;
    }
    eq.edit_bands(bands);
    true
}

/// Một lần kéo cần gạt. Núm giữ nguyên khoảng cách với con trỏ, nên chạm vào đâu trên rãnh cũng không làm nó nhảy.
#[derive(Clone, Copy, Debug)]
pub struct Grab {
    fader: usize,
    pressed: f32,
    db: f32,
    moving: bool,
}

impl Grab {
    pub fn new(fader: usize, pressed: f32, db: f32) -> Self {
        Self {
            fader,
            pressed,
            db,
            moving: false,
        }
    }

    /// Mức mới, hoặc `None` khi con trỏ chưa đi đủ xa để tính là kéo.
    pub fn follow(&mut self, rail: Rangef, pointer: f32) -> Option<f32> {
        if !self.moving {
            if (pointer - self.pressed).abs() < SLOP {
                return None;
            }
            self.moving = true;
            self.pressed += SLOP * (pointer - self.pressed).signum();
        }
        let knob = fader_y(rail, self.db);
        Some(fader_db(rail, knob + pointer - self.pressed))
    }
}

// --- Chuột và phím ---

/// Những gì người dùng đang cầm trên bàn.
#[derive(Default)]
pub struct Hands {
    turn: Option<Turn>,
    grab: Option<Grab>,
    /// Phần lẻ của bánh xe chuột trên món đang rê; touchpad gửi nhiều đoạn nhỏ hơn một nấc.
    wheel: Option<(Id, f32)>,
    nudged: Option<Instant>,
}

/// Chỗ nhấn xuống và chỗ con trỏ lúc này, khi nút chuột trái đang giữ trên `response`.
pub fn held(ui: &Ui, response: &Response) -> Option<(Pos2, Pos2)> {
    let (down, pressed) = ui.input(|i| (i.pointer.primary_down(), i.pointer.press_origin()));
    let at = response.interact_pointer_pos()?;
    (down && response.is_pointer_button_down_on()).then(|| (pressed.unwrap_or(at), at))
}

impl Hands {
    /// Xoay núm: phần trăm mới khi chuột đang giữ trên vòng.
    pub fn turn(&mut self, ring: &Ring, held: Option<(Pos2, Pos2)>, percent: f32) -> Option<f32> {
        let Some((pressed, at)) = held.filter(|(pressed, _)| ring.contains(*pressed)) else {
            self.turn = None;
            return None;
        };
        if self.turn.is_none() && pressed.distance(at) < SLOP {
            return None;
        }
        let turn = self
            .turn
            .get_or_insert_with(|| Turn::new(ring, pressed, percent));
        Some(turn.follow(ring, at))
    }

    /// Kéo cần gạt `fader`: dB mới khi chuột đang giữ nó.
    pub fn slide(
        &mut self,
        fader: usize,
        rail: Rangef,
        held: Option<(Pos2, Pos2)>,
        db: f32,
    ) -> Option<f32> {
        let Some((pressed, at)) = held else {
            self.grab.take_if(|grab| grab.fader == fader);
            return None;
        };
        let grab = match &mut self.grab {
            Some(grab) if grab.fader == fader => grab,
            grab => grab.insert(Grab::new(fader, pressed.y, db)),
        };
        grab.follow(rail, at.y)
    }

    /// Mức mới của một cần gain: kéo, phím mũi tên đổi 0,1 dB, và bấm đúp để về 0 dB. `rolled` là số dB bánh xe vừa đổi.
    /// Vừa cầm vào thì cần giữ focus, để mũi tên chỉnh tiếp được ngay.
    pub fn gain(
        &mut self,
        ui: &Ui,
        response: &Response,
        fader: usize,
        rail: Rangef,
        db: f32,
        rolled: f32,
    ) -> Option<f32> {
        let held = held(ui, response);
        if (held.is_some() || response.clicked()) && !response.has_focus() {
            response.request_focus();
        }
        let mut wanted = self.slide(fader, rail, held, db);
        if response.double_clicked() {
            wanted = Some(0.0);
        }
        let nudge = rolled + 0.1 * Self::arrows(ui, response, false);
        if nudge != 0.0 {
            wanted = Some(db + nudge);
            self.nudge();
        }
        wanted
    }

    /// Số nấc bánh xe vừa lăn trên `response`; lăn lên là dương. Ctrl và bánh xe để dành cho phóng to.
    pub fn notches(&mut self, ui: &Ui, response: &Response) -> f32 {
        if !response.hovered() || response.is_pointer_button_down_on() {
            self.wheel.take_if(|(id, _)| *id == response.id);
            return 0.0;
        }
        let rolled: f32 = ui.input(|i| {
            let wheel = i.events.iter().filter_map(|event| match event {
                Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if !modifiers.command => Some(match unit {
                    MouseWheelUnit::Point => delta.y / 40.0,
                    MouseWheelUnit::Line | MouseWheelUnit::Page => delta.y,
                }),
                _ => None,
            });
            wheel.sum()
        });
        let rest = self.wheel.filter(|(id, _)| *id == response.id);
        let sum = rest.map_or(0.0, |(_, rest)| rest) + rolled;
        self.wheel = Some((response.id, sum.fract()));
        sum.trunc()
    }

    /// Số lần bấm mũi tên khi `response` đang giữ focus. Trái và phải chỉ tính khi `sideways`; không thì chúng chuyển focus
    /// sang cần bên cạnh.
    pub fn arrows(ui: &Ui, response: &Response, sideways: bool) -> f32 {
        if !response.has_focus() {
            return 0.0;
        }
        let filter = EventFilter {
            vertical_arrows: true,
            horizontal_arrows: sideways,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        ui.input_mut(|i| {
            let mut count = |key| i.count_and_consume_key(Modifiers::NONE, key) as f32;
            let mut sum = count(Key::ArrowUp) - count(Key::ArrowDown);
            if sideways {
                sum += count(Key::ArrowRight) - count(Key::ArrowLeft);
            }
            sum
        })
    }

    /// Ghi nhận một lần chỉnh bằng bánh xe hoặc phím.
    pub fn nudge(&mut self) {
        self.nudged = Some(Instant::now());
    }

    /// Còn đang lăn bánh xe hay gõ phím dở, nên chưa chốt bước hoàn tác và chưa lưu.
    pub fn is_nudging(&self) -> bool {
        self.nudged.is_some_and(|at| at.elapsed() < PAUSE)
    }

    /// Kết thúc lần chỉnh đang dở. `true` nếu có.
    pub fn rest(&mut self) -> bool {
        self.nudged.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::settings::{EqPreset, FLAT_BANDS};

    const RING: Ring = Ring {
        center: Pos2::new(200.0, 300.0),
        radius: 100.0,
    };

    /// Kéo con trỏ dọc vòng từ góc này tới góc kia, từng độ một.
    fn sweep(turn: &mut Turn, from: f32, to: f32) -> f32 {
        let steps = (to - from).abs().ceil().max(1.0) as i32;
        let mut value = f32::NAN;
        for i in 1..=steps {
            let angle = lerp(from..=to, i as f32 / steps as f32);
            value = turn.follow(&RING, RING.point(angle, 0.9));
        }
        value
    }

    /// Kéo núm tới vạch nào thì được đúng phần trăm của vạch đó: góc dưới trái 0, đỉnh 50, góc dưới phải 100.
    #[test]
    fn the_dial_reads_the_mark_under_the_pointer() {
        for (percent, angle) in [
            (0.0, 135.0),
            (25.0, 202.5),
            (50.0, 270.0),
            (75.0, 337.5),
            (100.0, 405.0),
        ] {
            assert_eq!(Ring::angle(percent / 100.0), angle);
            for start in [0.0, 30.0, 100.0] {
                let from = Ring::angle(start / 100.0);
                let mut turn = Turn::new(&RING, RING.point(from, 0.9), start);
                assert_eq!(sweep(&mut turn, from, angle), percent, "từ {start}");
            }
        }
    }

    /// Chạm vào đâu cũng chưa đổi gì, kể cả phía đối diện núm, trong vùng chết hay ngay tâm.
    #[test]
    fn touching_the_dial_never_moves_it() {
        for percent in [0.0, 37.0, 50.0, 100.0] {
            for angle in [0.0, 90.0, 135.0, 200.0, 315.0] {
                for reach in [0.0, 0.3, 0.9] {
                    let at = RING.point(angle, reach);
                    let mut turn = Turn::new(&RING, at, percent);
                    assert_eq!(turn.follow(&RING, at), percent);
                }
            }
        }
    }

    /// Đi qua vùng chết, kể cả quay nhiều vòng: luôn đứng yên ở đầu đang tới, không bao giờ nhảy sang đầu kia.
    #[test]
    fn the_dead_zone_never_flips_between_the_ends() {
        for (start, direction, stuck) in [(70.0, 1.0, 100.0), (30.0, -1.0, 0.0)] {
            let mut angle = Ring::angle(start / 100.0);
            let mut turn = Turn::new(&RING, RING.point(angle, 0.9), start);
            let mut last = start;
            for _ in 0..800 {
                angle += direction;
                let now = turn.follow(&RING, RING.point(angle, 0.9));
                assert!((now - last) * direction >= 0.0, "{last} → {now}");
                last = now;
            }
            assert_eq!(last, stuck);
            // Quay ngược lại thì giá trị đi ngược lại dần dần, không đột ngột.
            for _ in 0..200 {
                angle -= direction;
                let now = turn.follow(&RING, RING.point(angle, 0.9));
                assert!((last - now) * direction >= 0.0 && (last - now).abs() <= 1.0);
                last = now;
            }
            assert!((last - stuck).abs() > 40.0, "{last}");
        }
        // Lố vào vùng chết rồi quay lại: núm vẫn nằm đúng dưới con trỏ.
        let mut turn = Turn::new(&RING, RING.point(405.0, 0.9), 100.0);
        assert_eq!(sweep(&mut turn, 405.0, 445.0), 100.0);
        assert_eq!(sweep(&mut turn, 445.0, 337.5), 75.0);
    }

    /// Kéo xuyên qua tâm, nơi hướng đổi nửa vòng trong một khung hình, không làm giá trị nhảy.
    #[test]
    fn crossing_the_centre_does_not_jump() {
        let mut turn = Turn::new(&RING, RING.point(180.0, 0.9), 40.0);
        for reach in [0.6, 0.3, 0.1, 0.0] {
            assert_eq!(turn.follow(&RING, RING.point(180.0, reach)), 40.0);
        }
        for reach in [0.1, 0.3, 0.9] {
            assert_eq!(turn.follow(&RING, RING.point(0.0, reach)), 40.0);
        }
    }

    const RAIL: Rangef = Rangef {
        min: 100.0,
        max: 280.0,
    };

    #[test]
    fn the_fader_runs_over_the_whole_peq_range() {
        for (db, y) in [(18.0, 100.0), (0.0, 190.0), (-18.0, 280.0), (6.0, 160.0)] {
            assert_eq!(fader_y(RAIL, db), y);
            assert_eq!(fader_db(RAIL, y), db);
        }
        assert_eq!(fader_db(RAIL, -500.0), 18.0);
        assert_eq!(fader_db(RAIL, 900.0), -18.0);
        // Cùng bước 0,1 dB với đồ thị PEQ, và không bao giờ là "-0".
        assert_eq!(fader_db(RAIL, 187.4), 0.5);
        assert!(fader_db(RAIL, 190.2).is_sign_positive());
    }

    /// Chạm lệch khỏi núm hay run tay một chút không đổi gì. Kéo ra ngoài rãnh rồi quay lại thì núm lại nằm dưới con trỏ.
    #[test]
    fn a_grabbed_fader_moves_with_the_pointer_and_never_jumps() {
        let mut grab = Grab::new(3, 250.0, 6.0);
        assert_eq!(grab.follow(RAIL, 250.0), None);
        assert_eq!(grab.follow(RAIL, 251.5), None);
        assert_eq!(grab.follow(RAIL, 248.0), Some(6.0), "mốc kéo");
        assert_eq!(grab.follow(RAIL, 238.0), Some(8.0));
        assert_eq!(grab.follow(RAIL, 0.0), Some(18.0));
        assert_eq!(grab.follow(RAIL, 238.0), Some(8.0));
        assert_eq!(grab.follow(RAIL, 999.0), Some(-18.0));
    }

    fn bands_of(bands: &[Band; BANDS]) -> Vec<Option<(usize, bool)>> {
        let strips = strips(bands).into_iter();
        strips.map(|s| s.band.map(|i| (i + 1, s.spare))).collect()
    }

    /// PEQ phẳng: mỗi cần là band gần nó nhất; band 8 (6,3 kHz) nằm giữa hai cần nên chỉ chỉnh ở trang EQ. Preset đơn giản
    /// dùng bảy band, và hai cần không có band thì lấy band còn trống.
    #[test]
    fn every_fader_has_its_own_band() {
        let own = |i: usize| Some((i, false));
        let spare = |i: usize| Some((i, true));
        assert_eq!(
            bands_of(&FLAT_BANDS),
            [1, 2, 3, 4, 5, 6, 7, 9, 10].map(own).to_vec()
        );
        for preset in EqPreset::ALL {
            if preset == EqPreset::Custom {
                continue;
            }
            assert_eq!(
                bands_of(&preset.tone().bands()),
                vec![
                    own(1),
                    spare(8),
                    own(2),
                    own(3),
                    spare(9),
                    own(4),
                    own(5),
                    own(6),
                    own(7)
                ],
                "{preset:?}"
            );
        }
    }

    /// Mười band đặt bất kỳ: kéo một cần chỉ đổi đúng một band, tới đúng số vừa kéo, và không cần nào khác nhúc nhích.
    #[test]
    fn moving_one_fader_never_moves_another() {
        let mut seed = 7u32;
        let mut random = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % n
        };
        let mut locked = 0;
        for round in 0..3000 {
            let mut bands = FLAT_BANDS;
            for band in &mut bands {
                band.enabled = random(3) > 0;
                band.kind = BandKind::ALL[random(5) as usize];
                band.freq = 20.0 * 1000f32.powf(random(1000) as f32 / 999.0);
                band.gain_db = (random(5) as f32 - 2.0) * 3.0;
            }
            let mut eq = Eq::default();
            eq.edit_bands(bands);
            let before = strips(&bands);
            for fader in 0..BARS {
                let mut eq = eq;
                let old = before[fader];
                assert!(set_fader(&mut eq, fader, 7.5) == old.band.is_some());
                let Some(i) = old.band else {
                    locked += 1;
                    assert_eq!(eq.bands(), bands, "{round}");
                    continue;
                };
                let now = strips(&eq.bands());
                let what = format!("{round}/{fader}: {bands:?}");
                assert_eq!(now[fader].db, 7.5, "{what}");
                assert_eq!(now[fader].band, Some(i), "{what}");
                for other in (0..BARS).filter(|o| *o != fader) {
                    assert_eq!(now[other].db, before[other].db, "{what}");
                    // Band trống có thể đổi chỗ cho nhau, vì chưa cần nào thật sự dùng nó.
                    if before[other].band.is_some_and(|i| bands[i].enabled) && !before[other].spare
                    {
                        assert_eq!(now[other].band, before[other].band, "{what}");
                    }
                }
                let changed = (0..BANDS).filter(|&i| eq.bands()[i] != bands[i]);
                assert_eq!(changed.collect::<Vec<_>>(), [i], "{what}");
            }
        }
        assert!(locked > 0, "có lúc không còn band nào trống");
    }

    /// Kéo từ preset đơn giản: thành Custom, giữ nguyên mọi band đang nghe. Các thanh đơn giản và preset còn nguyên để quay
    /// lại. Đặt đúng mức đang có thì không có gì đổi, nên chạm nhẹ không làm mất preset.
    #[test]
    fn dragging_from_a_simple_preset_becomes_custom_without_losing_it() {
        let mut eq = Eq::default();
        eq.select(EqPreset::Podcast);
        let podcast = eq;
        for fader in 0..BARS {
            let same = strips(&eq.bands())[fader].db;
            assert!(set_fader(&mut eq, fader, same));
        }
        assert_eq!(eq, podcast);

        assert!(set_fader(&mut eq, 4, -4.5));
        assert_eq!(eq.preset, EqPreset::Custom);
        assert_eq!(eq.tone, podcast.tone);
        let (old, new) = (podcast.bands(), eq.bands());
        assert_eq!(new[..7], old[..7], "bảy band của preset không đổi");
        let band = new[strips(&new)[4].band.unwrap()];
        assert!(band.enabled && band.freq == 1000.0 && band.gain_db == -4.5);
        eq.select(EqPreset::Podcast);
        assert_eq!(eq.bands(), old);
    }
}
