//! Đổi cao độ và formant độc lập bằng PSOLA, độ trễ cố định [`DELAY`].
//!
//! Giọng nói hữu thanh là một dãy xung gần giống nhau, mỗi xung mang theo cộng hưởng của khoang miệng (formant).
//! Ở đây:
//!
//! 1. Bám chu kỳ bằng tương quan chuẩn hóa trên bản 12 kHz đã lọc thông thấp.
//! 2. Đặt một mốc cho mỗi chu kỳ, chọn chỗ giống mốc trước nhất.
//! 3. Cắt một hạt dài hai chu kỳ quanh mốc rồi đặt lại các hạt thưa hơn (trầm) hoặc dày hơn (cao). Hình dạng của hạt
//!    không đổi nên formant giữ nguyên; muốn đổi formant thì đọc hạt nhanh hoặc chậm hơn.
//!
//! Âm vô thanh (s, x, kh, th) và im lặng đi thẳng qua, đúng từng mẫu. Đường cao độ của từng thanh điệu được giữ vì
//! khoảng cách mới luôn bằng chu kỳ tại đúng lúc đó chia cho một hệ số.
//!
//! Hạt chỉ được đọc khi tới lúc phát, nên không cần chờ trọn hai chu kỳ: 15 ms là đủ cho giọng xuống tới khoảng 70 Hz.

use super::{FRAME, Frame};

/// Độ trễ, mẫu: 15 ms. Đo trên giọng thật: 10 ms bắt đầu làm rung cao độ của giọng trầm, 20 ms gần như không hơn gì.
pub const DELAY: usize = 720;

/// Mẫu 48 kHz được giữ lại. Mọi vị trí bên dưới tính từ đầu đoạn này và lùi `FRAME` sau mỗi khung.
const HISTORY: usize = 4096;
/// Bản để dò chu kỳ thưa hơn bấy nhiêu lần.
const STEP: usize = 4;
const LOW: usize = HISTORY / STEP;
const LOW_TAPS: usize = 64;
/// `low[j]` ứng với mẫu 48 kHz thứ `STEP * j - LOW_LAG` (lệch thêm nửa mẫu, như nhau ở mọi chỗ).
const LOW_LAG: usize = LOW_TAPS / 2 - STEP;

/// Chu kỳ dò được, mẫu 12 kHz: 500 tới 65 Hz.
const MIN_LAG: usize = 24;
const MAX_LAG: usize = 184;
/// Đoạn đem so: 20 ms.
const WINDOW: usize = 240;

/// Hạt của âm vô thanh cách nhau 5 ms.
const PLAIN: f64 = 240.0;
/// Hằng số thời gian để cao độ và formant trượt tới giá trị mới, mẫu.
const GLIDE: f64 = 0.025 * 48_000.0;

const TAPS: usize = 16;
const PHASES: usize = 128;
const FADE: usize = 512;

/// Hệ số tần số: 1 là giữ nguyên, 0.5 là thấp đi một quãng tám.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub pitch: f32,
    pub formant: f32,
}

impl Shift {
    pub const NONE: Self = Self {
        pitch: 1.0,
        formant: 1.0,
    };
}

/// Tâm của một chu kỳ trong tiếng vào.
#[derive(Clone, Copy, Default)]
struct Mark {
    at: f64,
    period: f64,
}

#[derive(Clone, Copy, Default)]
struct Grain {
    /// Tâm hạt ở tiếng ra và ở tiếng vào.
    at: f64,
    from: f64,
    /// Độ dài hai nửa cửa sổ ở tiếng ra.
    left: f64,
    right: f64,
    /// Đọc nhanh hay chậm, tức là hệ số formant.
    rate: f64,
    gain: f32,
    period: f64,
    voiced: bool,
}

/// Bảng nội suy sinc. Vị trí nguyên trả lại đúng mẫu gốc.
pub struct Reader(Box<[[f32; TAPS]]>);

impl Default for Reader {
    fn default() -> Self {
        let half = TAPS as f64 / 2.0;
        let rows = (0..=PHASES).map(|phase| {
            let shift = phase as f64 / PHASES as f64;
            let mut row = [0.0f64; TAPS];
            for (i, c) in row.iter_mut().enumerate() {
                let t = i as f64 - (half - 1.0) - shift;
                let x = std::f64::consts::PI * t;
                let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                let fade = 0.5 + 0.5 * (std::f64::consts::PI * t / half).cos();
                *c = if t.abs() < half { sinc * fade } else { 0.0 };
            }
            let sum: f64 = row.iter().sum();
            row.map(|c| (c / sum) as f32)
        });
        Self(rows.collect())
    }
}

impl Reader {
    /// Số mẫu cần có ở phía sau vị trí đọc.
    pub const AHEAD: usize = TAPS / 2;

    /// Giá trị của `x` ở vị trí `at`; cần đủ `AHEAD` mẫu ở hai bên.
    #[inline]
    pub fn read(&self, x: &[f32], at: f64) -> f32 {
        let whole = at as usize;
        let phase = (at - whole as f64) as f32 * PHASES as f32;
        let row = (phase as usize).min(PHASES - 1);
        let blend = phase - row as f32;
        let from = whole - (TAPS / 2 - 1);
        let x = &x[from..from + TAPS];
        let (a, b) = (&self.0[row], &self.0[row + 1]);
        let mut sum = 0.0;
        for i in 0..TAPS {
            sum += x[i] * (a[i] + (b[i] - a[i]) * blend);
        }
        sum
    }
}

pub struct Shifter {
    history: Box<[f32; HISTORY]>,
    low: Box<[f32; LOW]>,
    low_pass: [f32; LOW_TAPS],
    reader: Reader,
    fade: Box<[f32; FADE + 1]>,
    /// Chu kỳ đang bám, mẫu 12 kHz. `None` khi vô thanh hoặc im lặng.
    lag: Option<f64>,
    /// Số lần dò liên tiếp không chắc chắn mà vẫn giữ chu kỳ cũ.
    unsure: u32,
    marks: [Mark; 64],
    mark_count: usize,
    grains: [Grain; 32],
    grain_count: usize,
    pitch: f64,
    formant: f64,
    /// Số mẫu đầu hạt nhiều nhất từng bị mất vì đặt hạt quá muộn.
    #[cfg(test)]
    cut: f64,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = [0.0f32; 8];
    for (a, b) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            sum[i] += a[i] * b[i];
        }
    }
    sum.iter().sum()
}

/// Độ giống nhau, -1 tới 1, của hai đoạn quanh `a` và `b`.
fn similarity(x: &[f32], a: usize, b: usize, before: usize, after: usize) -> f32 {
    let (p, q) = (&x[a - before..a + after], &x[b - before..b + after]);
    let (mut pq, mut pp, mut qq) = (0.0f32, 1e-9f32, 1e-9f32);
    for (p, q) in p.iter().zip(q) {
        pq += p * q;
        pp += p * p;
        qq += q * q;
    }
    pq / (pp * qq).sqrt()
}

impl Default for Shifter {
    fn default() -> Self {
        let mut low_pass = [0.0f32; LOW_TAPS];
        let taps = LOW_TAPS as f64;
        for (i, c) in low_pass.iter_mut().enumerate() {
            let x = std::f64::consts::TAU * 1100.0 / 48_000.0 * (i as f64 - (taps - 1.0) / 2.0);
            let window = 0.5 - 0.5 * (std::f64::consts::TAU * (i as f64 + 0.5) / taps).cos();
            *c = (x.sin() / x * window) as f32;
        }
        let sum: f32 = low_pass.iter().sum();
        let fade = std::array::from_fn(|i| {
            0.5 + 0.5 * (std::f32::consts::PI * i as f32 / FADE as f32).cos()
        });
        let mut shifter = Self {
            history: Box::new([0.0; HISTORY]),
            low: Box::new([0.0; LOW]),
            low_pass: low_pass.map(|c| c / sum),
            reader: Reader::default(),
            fade: Box::new(fade),
            lag: None,
            unsure: 0,
            marks: [Mark::default(); 64],
            mark_count: 0,
            grains: [Grain::default(); 32],
            grain_count: 0,
            pitch: 1.0,
            formant: 1.0,
            #[cfg(test)]
            cut: 0.0,
        };
        shifter.restart();
        shifter
    }
}

impl Shifter {
    /// Quên hết tiếng cũ.
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.low.fill(0.0);
        (self.lag, self.unsure, self.mark_count) = (None, 0, 0);
        self.restart();
    }

    /// Bắt đầu đặt hạt lại từ giọng gốc; giữ tiếng và các mốc đã có. Khung kế tiếp mà `render` trả về trùng với
    /// tiếng vào trễ `DELAY`, rồi mới trượt dần tới giọng mới.
    pub fn restart(&mut self) {
        (self.pitch, self.formant) = (1.0, 1.0);
        let at = (HISTORY - DELAY) as f64;
        self.grains[0] = Grain {
            at,
            from: at,
            left: PLAIN,
            right: PLAIN,
            rate: 1.0,
            gain: 1.0,
            period: PLAIN,
            voiced: false,
        };
        self.grain_count = 1;
    }

    /// Nạp một khung và cập nhật chu kỳ cùng các mốc.
    pub fn feed(&mut self, frame: &Frame) {
        self.history.copy_within(FRAME.., 0);
        for (kept, x) in self.history[HISTORY - FRAME..].iter_mut().zip(frame) {
            // Không giữ NaN/Inf (sẽ kẹt lại nhiều khung) và số quá nhỏ (denormal làm CPU chậm).
            let usable = x.is_finite() && x.abs() > 1e-15;
            *kept = if usable { x.clamp(-64.0, 64.0) } else { 0.0 };
        }
        self.low.copy_within(FRAME / STEP.., 0);
        for j in LOW - FRAME / STEP..LOW {
            let end = (j + 1) * STEP;
            let low = dot(&self.history[end - LOW_TAPS..end], &self.low_pass);
            self.low[j] = if low.abs() > 1e-15 { low } else { 0.0 };
        }

        let moved = FRAME as f64;
        for mark in &mut self.marks[..self.mark_count] {
            mark.at -= moved;
        }
        // Mốc cũ hơn mức này không còn hạt nào dùng, và không đủ tiếng phía trước để so.
        let oldest = (HISTORY - DELAY - 2 * FRAME) as f64 - 1000.0;
        let gone = self.marks[..self.mark_count].partition_point(|m| m.at < oldest);
        self.marks.copy_within(gone..self.mark_count, 0);
        self.mark_count -= gone;
        for grain in &mut self.grains[..self.grain_count] {
            grain.at -= moved;
            grain.from -= moved;
        }
        for end in [HISTORY - FRAME / 2, HISTORY] {
            self.track(end / STEP);
            self.extend(end);
        }
    }

    /// Dò chu kỳ ở cuối `low[..end]`.
    fn track(&mut self, end: usize) {
        let recent = &self.low[end - WINDOW..end];
        let energy = dot(recent, recent);
        // Dưới khoảng -70 dBFS thì coi như im lặng.
        if energy < WINDOW as f32 * 1e-7 {
            (self.lag, self.unsure) = (None, 0);
            return;
        }
        let at = |lag: usize| &self.low[end - WINDOW - lag..end - lag];
        let mut earlier = dot(at(MIN_LAG - 1), at(MIN_LAG - 1));
        let mut likeness = [0.0f32; MAX_LAG + 2];
        for lag in MIN_LAG - 1..=MAX_LAG + 1 {
            if lag >= MIN_LAG {
                let (new, old) = (self.low[end - WINDOW - lag], self.low[end - lag]);
                earlier = (earlier + new * new - old * old).max(0.0);
            }
            likeness[lag] = dot(recent, at(lag)) / ((energy * earlier).sqrt() + 1e-6);
        }

        let mut best: Option<(f32, f64, f32)> = None;
        for lag in MIN_LAG..=MAX_LAG {
            let (a, b, c) = (likeness[lag - 1], likeness[lag], likeness[lag + 1]);
            let peak = b > 0.25 && b >= a && b >= c;
            if !peak {
                continue;
            }
            let bend = a - 2.0 * b + c;
            let offset = if bend < -1e-9 {
                (0.5 * (a - c) / bend).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            let place = lag as f64 + f64::from(offset);
            // Chu kỳ dài gấp đôi cũng giống gần bằng: ưu tiên chu kỳ ngắn và chu kỳ gần lần trước.
            let near = self
                .lag
                .is_some_and(|last| (place / last).log2().abs() < 0.25);
            let score = b - 0.06 * (lag as f32 / MIN_LAG as f32).log2() + f32::from(near) * 0.12;
            if best.is_none_or(|(s, ..)| score > s) {
                best = Some((score, place, b));
            }
        }
        let enough = if self.lag.is_some() { 0.45 } else { 0.62 };
        match best {
            Some((_, place, sure)) if sure > enough => (self.lag, self.unsure) = (Some(place), 0),
            // Thanh ngã và nặng có lúc thanh quản nghẹt, chu kỳ rối trong chốc lát.
            _ if self.lag.is_some() && self.unsure < 3 => self.unsure += 1,
            _ => (self.lag, self.unsure) = (None, 0),
        }
    }

    fn push(&mut self, mark: Mark) {
        if self.mark_count == self.marks.len() {
            self.marks.copy_within(1.., 0);
            self.mark_count -= 1;
        }
        self.marks[self.mark_count] = mark;
        self.mark_count += 1;
    }

    fn power(&self, at: usize) -> f32 {
        let near = &self.low[at - 4..at + 4];
        dot(near, near)
    }

    /// Tìm chỗ trong `range` (mẫu 12 kHz) giống mốc `from` nhất, chính xác tới một mẫu 48 kHz.
    fn match_mark(
        &self,
        from: f64,
        range: std::ops::RangeInclusive<usize>,
        lag: f64,
        end: usize,
    ) -> (f64, f32) {
        let whole = lag as usize;
        let (before, after) = (whole * 6 / 10, whole / 4);
        let origin = ((from + LOW_LAG as f64) / STEP as f64).round() as usize;
        let loudest = range.clone().map(|at| self.power(at)).fold(1e-12, f32::max);
        let mut best = (f32::MIN, *range.start());
        for at in range {
            let away = (at.abs_diff(origin) as f32 - lag as f32) / lag as f32;
            let score = similarity(&self.low[..], origin, at, before, after)
                // Kéo nhẹ về chỗ mạnh nhất để mốc không trôi khỏi tâm xung.
                + 0.05 * self.power(at) / loudest
                - away * away;
            if score > best.0 {
                best = (score, at);
            }
        }
        let (before, after) = (before * STEP, after * STEP);
        let rough = best.1 * STEP - LOW_LAG;
        let mut fine = (f32::MIN, rough);
        for at in rough - 5..=(rough + 5).min(end - after) {
            let score = similarity(&self.history[..], from as usize, at, before, after);
            if score > fine.0 {
                fine = (score, at);
            }
        }
        (fine.1 as f64, fine.0)
    }

    /// Nối thêm mốc tới sát `end`.
    fn extend(&mut self, end: usize) {
        let Some(lag) = self.lag else { return };
        let whole = lag as usize;
        let period = lag * STEP as f64;
        let to_low = |at: f64| ((at + LOW_LAG as f64) / STEP as f64).round() as usize;
        let last = self.mark_count.checked_sub(1).map(|i| self.marks[i].at);
        if last.is_none_or(|at| end as f64 - at > 2.6 * period + 96.0) {
            self.begin(end, lag);
        }
        loop {
            let last = self.marks[self.mark_count - 1];
            let from = to_low(last.at);
            let range = from + whole * 8 / 10..=from + whole * 5 / 4 + 1;
            if range.end() + whole / 4 + 1 > end / STEP {
                return;
            }
            let (at, _) = self.match_mark(last.at, range, lag, end);
            let period = (at - last.at).clamp(period * 0.75, period * 1.3);
            self.push(Mark { at, period });
        }
    }

    /// Đặt mốc đầu tiên của một đoạn hữu thanh ở chỗ mạnh nhất, rồi dò ngược để không bỏ sót đầu âm: chu kỳ chỉ được
    /// nhận ra sau khi giọng đã vang vài chu kỳ.
    fn begin(&mut self, end: usize, lag: f64) {
        let whole = lag as usize;
        let period = lag * STEP as f64;
        let stop = end / STEP - whole / 4 - 5;
        let mut first = stop;
        for at in stop - whole..stop {
            if self.power(at) > self.power(first) {
                first = at;
            }
        }
        let first = (first * STEP - LOW_LAG) as f64;
        let mut earlier = [Mark { at: first, period }; 6];
        let mut count = 1;
        // Trước chỗ này thì tiếng đã phát đi rồi.
        let sent = (HISTORY - DELAY - FRAME) as f64;
        let previous = self
            .mark_count
            .checked_sub(1)
            .map_or(sent, |i| self.marks[i].at.max(sent) + 1.3 * period);
        while count < earlier.len() {
            let next = earlier[count - 1].at;
            let from = ((next + LOW_LAG as f64) / STEP as f64).round() as usize;
            if next - 1.3 * period < previous {
                break;
            }
            let range = from - whole * 5 / 4 - 1..=from - whole * 8 / 10;
            let (at, sure) = self.match_mark(next, range, lag, end);
            if sure < 0.6 {
                break;
            }
            earlier[count - 1].period = next - at;
            earlier[count] = Mark { at, period };
            count += 1;
        }
        for mark in earlier[..count].iter().rev() {
            self.push(*mark);
        }
    }

    /// Mốc gần `at` nhất, nếu chỗ đó hữu thanh. Mốc chưa kịp đặt thì suy ra từ chu kỳ đang bám.
    fn nearest(&self, at: f64) -> Option<Mark> {
        let marks = &self.marks[..self.mark_count];
        let last = *marks.last()?;
        if let Some(lag) = self.lag
            && at > last.at + last.period * 0.5
        {
            let period = lag * STEP as f64;
            let steps = ((at - last.at) / period).round().max(1.0);
            let at = last.at + steps * period;
            return (steps < 5.0).then_some(Mark { at, period });
        }
        let after = marks.partition_point(|m| m.at < at);
        let near = [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter_map(|i| marks.get(i))
            .min_by(|a, b| (a.at - at).abs().total_cmp(&(b.at - at).abs()))?;
        ((near.at - at).abs() <= near.period * 0.62).then_some(*near)
    }

    /// Chu kỳ ngay tại `at`, nội suy giữa các khoảng cách mốc. Lấy chu kỳ của mốc gần nhất thì đường cao độ trễ nửa
    /// chu kỳ, và thanh sắc, ngã lệch 20 cent thay vì 4.
    fn period_at(&self, at: f64) -> Option<f64> {
        let marks = &self.marks[..self.mark_count];
        let gap = |after: usize| {
            let (a, b) = (marks.get(after.checked_sub(1)?)?, marks.get(after)?);
            let gap = b.at - a.at;
            (gap < b.period * 1.35).then_some(((a.at + b.at) / 2.0, gap))
        };
        let after = marks.partition_point(|m| m.at <= at);
        let Some((centre, now)) = gap(after) else {
            return self.lag.map(|lag| lag * STEP as f64);
        };
        let side = if at < centre {
            after.checked_sub(1).and_then(gap)
        } else {
            gap(after + 1)
        };
        Some(side.map_or(now, |(other, value)| {
            let t = ((at - centre) / (other - centre)).clamp(0.0, 1.0);
            now + (value - now) * t
        }))
    }

    /// Đặt hạt kế tiếp.
    fn plan(&mut self, target: Shift) {
        let last = self.grains[self.grain_count - 1];
        let mut at = last.at + PLAIN;
        if last.voiced {
            let period = self.period_at(last.at).unwrap_or(last.period);
            let middle = last.at + 0.5 * period / self.pitch;
            at = last.at + self.period_at(middle).unwrap_or(period) / self.pitch;
        } else {
            // Vào đoạn hữu thanh đúng ở một mốc, để đầu âm không bị dời chỗ.
            let near = last.at + PLAIN * 0.35..last.at + PLAIN * 1.3;
            let marks = &self.marks[..self.mark_count];
            if let Some(mark) = marks.iter().find(|m| near.contains(&m.at)) {
                at = mark.at;
            }
        }

        let part = 1.0 - (-(at - last.at) / GLIDE).exp();
        for (value, target) in [
            (&mut self.pitch, f64::from(target.pitch)),
            (&mut self.formant, f64::from(target.formant)),
        ] {
            *value *= (target / *value).powf(part);
            if (*value / target - 1.0).abs() < 2e-3 {
                *value = target;
            }
        }
        let plain = self.pitch == 1.0 && self.formant == 1.0;

        let mut mark = self.nearest(at);
        if plain && let Some(mark) = &mut mark {
            // Giọng gốc: đưa dần hạt về đúng mốc của nó. Khi đã khớp thì tiếng ra trùng từng mẫu với đường trễ, và
            // lúc bắt đầu đổi giọng các hạt đã nằm sẵn ở tâm xung.
            let away = mark.at - at;
            if (last.at - last.from).abs() < 0.5 {
                at = (at + away).max(last.at + 0.3 * mark.period);
                mark.at = at;
            } else {
                at += away.clamp(-0.1 * mark.period, 0.1 * mark.period);
            }
        }
        let gap = at - last.at;
        let grain = match mark {
            Some(mark) => Grain {
                at,
                from: mark.at,
                left: mark.period / self.formant,
                right: mark.period / self.formant,
                rate: self.formant,
                // Hạt dày và ngắn hơn thì cộng lại to hơn; bù để âm lượng giữ nguyên.
                gain: (self.formant / self.pitch).sqrt() as f32,
                period: mark.period,
                voiced: true,
            },
            None => Grain {
                at,
                from: at,
                left: gap,
                right: PLAIN,
                rate: 1.0,
                gain: 1.0,
                period: PLAIN,
                voiced: false,
            },
        };
        self.grains[self.grain_count] = grain;
        #[cfg(test)]
        {
            let sent = (HISTORY - DELAY - FRAME) as f64;
            self.cut = self.cut.max(sent - (grain.at - grain.left));
        }
        // Hai nửa cửa sổ dài đúng bằng khoảng cách thì cộng lại bằng 1.
        if plain || !grain.voiced || !last.voiced {
            self.grains[self.grain_count - 1].right = gap;
            self.grains[self.grain_count].left = gap;
        }
        self.grain_count += 1;
    }

    /// Chỗ sớm nhất mà hạt kế tiếp có thể bắt đầu vang. Giọng cao thì các hạt dày hơn độ dài của chúng, nên hạt kế
    /// tiếp vang từ trước tâm hạt cuối; đặt nó muộn hơn thì mất đoạn đầu và nghe thành tiếng click. Formant đang hạ
    /// xuống `target` thì hạt kế tiếp dài hơn hạt này.
    fn next_start(&self, target: Shift) -> f64 {
        let last = &self.grains[self.grain_count - 1];
        if !last.voiced {
            return last.at;
        }
        let formant = self.formant.min(f64::from(target.formant));
        // Thêm 10 % cho lúc chu kỳ đang dài ra. Nhiều hơn thì hạt phải đặt khi chưa đủ tiếng để biết chu kỳ thật.
        let early = 1.1 * last.period * (1.0 / formant - 1.0 / self.pitch);
        last.at - early.max(0.0)
    }

    /// Khung tiếng ra ứng với tiếng vào từ `DELAY + FRAME` tới `DELAY` mẫu trước.
    pub fn render(&mut self, target: Shift, frame: &mut Frame) {
        let (start, end) = (HISTORY - DELAY - FRAME, HISTORY - DELAY);
        while self.grain_count < self.grains.len() && self.next_start(target) < end as f64 {
            self.plan(target);
        }
        frame.fill(0.0);
        let limit = (HISTORY - Reader::AHEAD - 1) as f64;
        for grain in &self.grains[..self.grain_count] {
            let from = (grain.at - grain.left).ceil().max(start as f64) as usize;
            let to = (grain.at + grain.right).ceil().clamp(0.0, end as f64) as usize;
            for n in from..to {
                let offset = n as f64 - grain.at;
                let length = if offset < 0.0 {
                    grain.left
                } else {
                    grain.right
                };
                let place = (offset.abs() / length) as f32 * FADE as f32;
                let i = (place as usize).min(FADE - 1);
                let window = self.fade[i] + (self.fade[i + 1] - self.fade[i]) * (place - i as f32);
                let at = (grain.from + offset * grain.rate).min(limit);
                let sample = self.reader.read(&self.history[..], at);
                frame[n - start] += grain.gain * window * sample;
            }
        }
        // Luôn giữ hạt cuối: hạt kế tiếp được đặt theo nó.
        let done = self.grains[..self.grain_count - 1]
            .iter()
            .take_while(|g| g.at + g.right <= end as f64)
            .count();
        self.grains.copy_within(done..self.grain_count, 0);
        self.grain_count -= done;
    }

    /// Khung kế tiếp có trùng với tiếng vào trễ `DELAY` không, nếu đích là [`Shift::NONE`].
    pub fn is_plain(&self) -> bool {
        self.pitch == 1.0
            && self.formant == 1.0
            && self.grains[..self.grain_count]
                .iter()
                .all(|g| g.rate == 1.0 && g.gain == 1.0 && (g.at - g.from).abs() < 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::super::signals::{
        colour, frequency, max_step, noise, peak, rms_db, sine, sung, voice,
    };
    use super::*;

    fn shift(x: &[f32], pitch: f32, formant: f32) -> Vec<f32> {
        let mut shifter = Shifter::default();
        let mut out = Vec::with_capacity(x.len());
        for frame in x.as_chunks::<FRAME>().0 {
            let mut y = *frame;
            shifter.feed(frame);
            shifter.render(Shift { pitch, formant }, &mut y);
            out.extend_from_slice(&y);
        }
        out
    }

    /// Tiếng vào ứng với `out`, tính cả độ trễ.
    fn delayed(x: &[f32]) -> Vec<f32> {
        let mut y = vec![0.0; DELAY];
        y.extend_from_slice(&x[..x.len() - DELAY]);
        y
    }

    #[test]
    fn no_shift_returns_the_delayed_input() {
        let mut x = voice(0.3, 48_000);
        x.extend(noise(0.1, 24_000));
        x.extend(vec![0.0; 24_000]);
        x.extend(sine(180.0, 0.4, 24_000));
        let out = shift(&x, 1.0, 1.0);
        for (i, (a, b)) in out.iter().zip(delayed(&x)).enumerate() {
            assert!((a - b).abs() < 1e-5, "mẫu {i}: {a} thay vì {b}");
        }
    }

    #[test]
    fn pitch_moves_by_the_requested_factor() {
        for f0 in [85.0, 120.0, 180.0, 240.0] {
            for x in [sine(f0, 0.3, 48_000), sung(0.3, 48_000, |_| f0)] {
                for pitch in [0.65, 0.8, 0.95, 1.25, 1.6, 1.9] {
                    let out = shift(&x, pitch, 1.0);
                    let heard = frequency(&out[24_000..28_800]).unwrap();
                    let cents = 1200.0 * (heard / (f0 * pitch)).log2();
                    assert!(cents.abs() < 12.0, "{f0} Hz x{pitch}: lệch {cents:.0} cent");
                }
            }
        }
    }

    /// Hai trục độc lập: đổi formant không động tới cao độ, đổi cao độ gần như không động tới màu tiếng.
    #[test]
    fn formants_and_pitch_move_independently() {
        let x = sung(0.3, 48_000, |_| 130.0);
        let original = colour(&x[24_000..43_200]);
        let mut last = 0.0;
        for formant in [0.8, 0.9, 1.0, 1.12, 1.25] {
            let out = shift(&x, 1.0, formant);
            let part = &out[24_000..43_200];
            let cents = 1200.0 * (frequency(&part[..4800]).unwrap() / 130.0).log2();
            assert!(
                cents.abs() < 8.0,
                "formant x{formant}: cao độ lệch {cents:.0} cent"
            );
            let moved = colour(part) / original;
            assert!(
                (moved / formant - 1.0).abs() < 0.06,
                "x{formant} thành x{moved:.2}"
            );
            assert!(moved > last);
            last = moved;
        }
        for pitch in [0.75, 1.5] {
            let moved = colour(&shift(&x, pitch, 1.0)[24_000..43_200]) / original;
            assert!(
                (moved - 1.0).abs() < 0.12,
                "cao độ x{pitch}: màu tiếng x{moved:.2}"
            );
        }
    }

    /// Sáu dạng thanh điệu, kể cả lên nhanh 60 % trong 0,3 giây: hình dạng đường cao độ phải còn nguyên.
    #[test]
    fn tones_keep_their_shape() {
        let bend = |t: f32| (std::f32::consts::PI * t).sin();
        let tones: [(&str, &dyn Fn(f32) -> f32); 6] = [
            ("ngang", &|_| 1.0),
            ("huyền", &|t| 1.0 - 0.2 * t),
            ("sắc", &|t| 1.0 + 0.6 * t * t),
            ("hỏi", &|t| 1.0 - 0.25 * bend(t)),
            ("ngã", &|t| 0.95 + 0.5 * t * t - 0.15 * bend(t)),
            ("nặng", &|t| 1.0 - 0.35 * t * t),
        ];
        for base in [130.0, 190.0] {
            for (name, tone) in tones {
                let f0 = |s: f32| base * tone(((s - 0.3) / 0.3).clamp(0.0, 1.0));
                let x = sung(0.3, 43_200, f0);
                for pitch in [0.75, 1.5] {
                    let out = shift(&x, pitch, 1.0);
                    for at in (14_400..30_000).step_by(960) {
                        // Đường cao độ gãy góc ở đây; đo chính tiếng vào cũng lệch tới 17 cent.
                        if at == 28_800 {
                            continue;
                        }
                        let heard = frequency(&out[at + DELAY - 1000..at + DELAY + 1000])
                            .unwrap_or_else(|| panic!("{name} {base} Hz x{pitch}: mất chu kỳ"));
                        let wanted = f0(at as f32 / 48_000.0) * pitch;
                        let cents = 1200.0 * (heard / wanted).log2();
                        assert!(
                            cents.abs() < 30.0,
                            "{name} {base} Hz x{pitch}: {cents:.0} cent"
                        );
                    }
                }
            }
        }
    }

    /// Âm xát và im lặng không có chu kỳ để đổi: phải đi qua nguyên vẹn ở mọi thông số.
    #[test]
    fn unvoiced_sound_passes_untouched() {
        let mut x = vec![0.0; 9600];
        // Nhiễu đã lọc bỏ phần trầm, như âm s.
        let hiss = noise(0.2, 48_001);
        x.extend(hiss.windows(2).map(|w| (w[1] - w[0]) * 0.5));
        for (pitch, formant) in [(0.7, 0.85), (1.8, 1.2)] {
            let out = shift(&x, pitch, formant);
            let error: Vec<f32> = out.iter().zip(delayed(&x)).map(|(a, b)| a - b).collect();
            assert!(rms_db(&error) < rms_db(&x) - 40.0, "{}", rms_db(&error));
        }
    }

    #[test]
    fn bad_input_never_escapes_and_is_forgotten() {
        let good = voice(0.3, 48_000);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, 1e-40] {
            let mut x = good.clone();
            x[12_000..12_100].fill(bad);
            let (clean, dirty) = (shift(&good, 0.8, 0.9), shift(&x, 0.8, 0.9));
            assert!(dirty.iter().all(|v| v.is_finite()), "{bad}");
            assert!(peak(&dirty[24_000..]) < 1.5 * peak(&clean), "{bad}");
        }
    }

    /// Tiếng rất nhỏ, rất lớn, gõ phím và im lặng lâu: ra vẫn cùng cỡ với vào, không có đoạn kẹt.
    #[test]
    fn extreme_levels_stay_in_proportion() {
        for level in [0.0005, 0.01, 0.99, 8.0] {
            let x = voice(level, 48_000);
            for (pitch, formant) in [(0.65, 0.8), (1.8, 1.25)] {
                let change = rms_db(&shift(&x, pitch, formant)) - rms_db(&x);
                assert!(change.abs() < 3.0, "mức {level}, x{pitch}: {change:.1} dB");
            }
        }
        let mut clicks = vec![0.0; 48_000 * 4];
        for (i, at) in (4000..180_000).step_by(9000).enumerate() {
            for (k, v) in noise(0.9, 300).into_iter().enumerate() {
                clicks[at + k] = v * (-(k as f32) / (20.0 + 10.0 * (i % 4) as f32)).exp();
            }
        }
        let out = shift(&clicks, 0.75, 0.88);
        assert!(peak(&out) < 1.3 * peak(&clicks), "{}", peak(&out));
        let quiet = shift(&vec![0.0; 48_000 * 5], 1.5, 1.1);
        assert_eq!(peak(&quiet), 0.0);
    }

    /// Kéo thanh liên tục: bước nhảy giữa hai mẫu không lớn hơn khi giữ yên ở mức mạnh nhất.
    #[test]
    fn moving_the_target_glides_without_steps() {
        let x = sung(0.3, 48_000 * 3, |t| 130.0 + 20.0 * (t * 5.0).sin());
        let still = [0.65, 1.8].map(|p| max_step(&shift(&x, p, 1.0)[4800..]));
        let mut shifter = Shifter::default();
        let mut out = Vec::new();
        for (i, frame) in x.as_chunks::<FRAME>().0.iter().enumerate() {
            let mut y = *frame;
            let pitch = [0.65, 1.8, 1.0, 0.9][i / 9 % 4];
            let formant = [0.8, 1.25, 1.0, 1.1, 0.95][i / 7 % 5];
            shifter.feed(frame);
            shifter.render(Shift { pitch, formant }, &mut y);
            out.extend_from_slice(&y);
        }
        let limit = still[0].max(still[1]) * 1.6;
        let biggest = max_step(&out[4800..]);
        assert!(biggest < limit, "{biggest} so với {limit}");
        assert!(shifter.cut < 1.0, "hạt mất {} mẫu đầu", shifter.cut);
    }
}
