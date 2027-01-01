//! Voice changer: đổi giọng trầm hoặc giọng nữ bằng DSP, đứng giữa gate và EQ.
//!
//! Khi tắt, khâu này không đụng tới mẫu nào và không thêm độ trễ. Khi bật, nó cần [`DELAY`] mẫu, nên tiếng gốc (A) và
//! tiếng đã xử lý (B) phải cùng trễ thêm đúng bấy nhiêu. Trộn tiếng chưa trễ với tiếng đã trễ sẽ gây tiếng lọc lược và
//! lặp âm, nên lúc bật/tắt đi qua ba bước, mỗi bước chỉ trộn những tiếng đã khớp nhau:
//!
//! 1. Độ trễ của cả hai đường trượt êm từ 0 tới `DELAY` trong 0,3 giây. Cao độ chỉ lệch tối đa khoảng 1,3 bán cung.
//! 2. Chuyển sang PSOLA đang ở giọng gốc: nó trùng với đường trễ, nên crossfade không nghe thấy.
//! 3. Cao độ, formant và EQ trượt tới giọng mới. Tắt thì làm ngược lại.

use super::filter::BandFilter;
use super::psola::{DELAY, Reader, Shift, Shifter};
use super::settings::{Band, BandKind, VoiceChanger as Settings, VoiceMode};
use super::{FRAME, Frame, Smoothed};
use crate::audio::stats::db_to_linear;

/// Số khung để độ trễ trượt hết quãng.
const SLIDE_FRAMES: usize = 30;
const SLIDE: usize = SLIDE_FRAMES * FRAME;
/// Đủ cho độ trễ lớn nhất cộng phần nội suy cần ở hai bên.
const LINE: usize = DELAY + FRAME + 2 * Reader::AHEAD;
/// Không khớp được giọng gốc sau chừng này khung thì vẫn chuyển, để nút tắt luôn có tác dụng.
const PATIENCE: u32 = 40;
const BANDS: usize = 5;

/// Đích của mọi bộ phận, suy ra từ các thanh trượt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub shift: Shift,
    pub bands: [Band; BANDS],
    pub gain_db: f32,
}

fn ratio(semitones: f32) -> f32 {
    2f32.powf(semitones / 12.0)
}

impl Shape {
    pub fn of(s: &Settings) -> Self {
        let band = |kind, freq, gain_db, q| Band {
            enabled: true,
            kind,
            freq,
            gain_db,
            q,
        };
        use BandKind::{HighShelf, LowShelf, Peaking};
        match s.mode {
            VoiceMode::Deep => {
                let d = &s.deep;
                let (depth, clarity, chest) = (d.depth * 0.01, d.clarity * 0.01, d.chest * 0.01);
                Self {
                    shift: Shift {
                        pitch: ratio(d.pitch_semitones()),
                        formant: ratio(d.formant_semitones()),
                    },
                    bands: [
                        band(LowShelf, 180.0, 2.0 * depth.min(1.0), 0.7),
                        band(Peaking, 130.0, 6.0 * chest, 0.8),
                        // Trầm xuống thì vùng 300-450 Hz dồn lại, nghe ù.
                        band(Peaking, 380.0, -2.0 * depth.min(1.0) - 3.0 * clarity, 0.9),
                        band(Peaking, 2800.0, 6.0 * clarity, 0.8),
                        band(HighShelf, 7000.0, 3.0 * clarity - 2.0 * depth.min(1.0), 0.7),
                    ],
                    // Đo trên bản ghi giọng thật: mỗi preset lệch giọng gốc không quá khoảng 1 dB theo tai.
                    gain_db: -2.5 * chest,
                }
            }
            VoiceMode::Female => {
                let f = &s.female;
                let bright = f.brightness * 0.01;
                Self {
                    shift: Shift {
                        pitch: ratio(f.pitch),
                        formant: ratio(f.formant_semitones()),
                    },
                    bands: [
                        band(LowShelf, 160.0, -4.0, 0.7),
                        band(Peaking, 130.0, 0.0, 0.8),
                        band(Peaking, 380.0, -2.0 * bright, 0.9),
                        band(Peaking, 3400.0, 4.0 * bright, 0.8),
                        band(HighShelf, 7000.0, 5.0 * bright, 0.7),
                    ],
                    gain_db: 0.6 + 0.12 * f.pitch,
                }
            }
        }
    }

    /// Không đổi gì, với cùng tần số để thông số chỉ trượt gain.
    fn neutral(self) -> Self {
        Self {
            shift: Shift::NONE,
            bands: self.bands.map(|b| Band { gain_db: 0.0, ..b }),
            gain_db: 0.0,
        }
    }
}

/// Đường trễ thay đổi được êm. `N` phải chứa độ trễ lớn nhất, một khung, và `2 * Reader::AHEAD`.
pub(super) struct Line<const N: usize>(Box<[f32; N]>);

impl<const N: usize> Line<N> {
    pub(super) fn new() -> Self {
        Self(Box::new([0.0; N]))
    }

    pub(super) fn clear(&mut self) {
        self.0.fill(0.0);
    }

    pub(super) fn push(&mut self, frame: &Frame) {
        self.0.copy_within(FRAME.., 0);
        for (kept, x) in self.0[N - FRAME..].iter_mut().zip(frame) {
            *kept = if x.is_finite() { *x } else { 0.0 };
        }
    }

    /// Mẫu thứ `n` của khung mới nhất, trễ `delay` mẫu. Độ trễ nguyên trả lại đúng mẫu gốc với cả ba cách nội suy, nên
    /// đổi cách ở độ trễ nguyên không tạo bước nhảy.
    pub(super) fn read(&self, reader: &Reader, n: usize, delay: f64) -> f32 {
        let at = (N - FRAME + n) as f64 - delay;
        if delay >= Reader::AHEAD as f64 {
            return reader.read(&self.0[..], at);
        }
        let whole = at as usize;
        let t = (at - whole as f64) as f32;
        if t == 0.0 {
            return self.0[whole];
        }
        let (b, c) = (self.0[whole], self.0[whole + 1]);
        if delay < 2.0 {
            return b + (c - b) * t;
        }
        let (a, d) = (self.0[whole - 1], self.0[whole + 2]);
        let cubic = 2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a);
        b + 0.5 * t * (c - a + t * cubic)
    }

    /// Khung mới nhất, trễ đúng `delay` mẫu.
    pub(super) fn delayed(&self, delay: usize) -> &[f32] {
        &self.0[N - FRAME - delay..N - delay]
    }
}

pub struct VoiceChanger {
    reader: Reader,
    wet: Line<LINE>,
    dry: Line<LINE>,
    /// Vị trí trên quãng trượt độ trễ: 0 là đã tắt hẳn, `SLIDE` là đủ `DELAY`.
    slide: usize,
    shifter: Shifter,
    /// PSOLA đang phát tiếng. Chỉ bật khi độ trễ đã đủ.
    shifting: bool,
    leaving: u32,
    bands: [BandFilter; BANDS],
    gain: Smoothed,
}

/// Độ trễ ở mỗi điểm của quãng trượt: đi êm, dừng êm.
fn delay_at(slide: usize) -> f64 {
    let t = slide as f64 / SLIDE as f64;
    DELAY as f64 * (0.5 - 0.5 * (std::f64::consts::PI * t).cos())
}

impl VoiceChanger {
    /// `s` là thông số lúc mở đường tiếng. Đang bật sẵn thì vào thẳng giọng mới, không trượt.
    pub fn new(s: &Settings) -> Self {
        let neutral = Shape::of(s).neutral();
        Self {
            reader: Reader::default(),
            wet: Line::new(),
            dry: Line::new(),
            slide: if s.enabled { SLIDE } else { 0 },
            shifter: Shifter::default(),
            shifting: s.enabled,
            leaving: 0,
            bands: neutral.bands.map(|b| BandFilter::new(&b)),
            gain: Smoothed::new(1.0, 20.0),
        }
    }

    /// Độ trễ đang cộng thêm vào cả hai đường, mẫu. 0 khi đã tắt.
    pub fn delay(&self) -> f32 {
        delay_at(self.slide) as f32
    }

    /// Đổi giọng `wet` tại chỗ và làm trễ `dry` đúng bằng `wet`. Trả về `false` khi đã tắt và không làm gì.
    pub fn process(&mut self, s: &Settings, wet: &mut Frame, dry: &mut Frame) -> bool {
        if !s.enabled && self.slide == 0 {
            return false;
        }
        self.wet.push(wet);
        self.dry.push(dry);
        self.shifter.feed(wet);
        if self.shifting {
            self.shift(s, wet);
            dry.copy_from_slice(self.dry.delayed(DELAY));
            return true;
        }
        for n in 0..FRAME {
            self.slide = if s.enabled {
                (self.slide + 1).min(SLIDE)
            } else {
                self.slide.saturating_sub(1)
            };
            let delay = delay_at(self.slide);
            wet[n] = self.wet.read(&self.reader, n, delay);
            dry[n] = self.dry.read(&self.reader, n, delay);
        }
        if self.slide == SLIDE {
            self.shifting = true;
            self.leaving = 0;
            self.shifter.restart();
            let neutral = Shape::of(s).neutral();
            self.bands = neutral.bands.map(|b| BandFilter::new(&b));
            self.gain = Smoothed::new(1.0, 20.0);
        } else if self.slide == 0 {
            // Lần bật sau không được nghe lại tiếng của lần này.
            self.wet.clear();
            self.dry.clear();
            self.shifter.reset();
        }
        true
    }

    fn shift(&mut self, s: &Settings, wet: &mut Frame) {
        let shape = Shape::of(s);
        let shape = if s.enabled { shape } else { shape.neutral() };
        self.leaving = if s.enabled { 0 } else { self.leaving + 1 };
        // Mọi thứ đã về giọng gốc thì khung này trùng với đường trễ: chuyển hẳn sang đường trễ.
        let settled = self.leaving > 10 && self.shifter.is_plain();
        self.shifter.render(shape.shift, wet);
        let gain = db_to_linear(shape.gain_db);
        for x in wet.iter_mut() {
            *x *= self.gain.next(gain);
        }
        for (filter, band) in self.bands.iter_mut().zip(&shape.bands) {
            filter.process(wet, band);
        }
        if settled || self.leaving > PATIENCE {
            for (n, (x, plain)) in wet.iter_mut().zip(self.wet.delayed(DELAY)).enumerate() {
                *x += (plain - *x) * (n + 1) as f32 / FRAME as f32;
            }
            self.shifting = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::settings::{DeepVoice, FemaleVoice};
    use super::super::signals::{frequency, max_step, noise, peak, rms_db, sine, sung, voice};
    use super::*;

    fn settings(enabled: bool, mode: VoiceMode) -> Settings {
        Settings {
            enabled,
            mode,
            ..Default::default()
        }
    }

    /// Bật nhưng mọi thanh ở 0: đường xử lý chỉ còn là độ trễ.
    fn silent_change() -> Settings {
        Settings {
            enabled: true,
            deep: DeepVoice {
                depth: 0.0,
                clarity: 0.0,
                chest: 0.0,
            },
            ..Default::default()
        }
    }

    /// Chạy cùng một tiếng ở cả hai đường. Trả về (đã đổi, gốc, độ trễ sau mỗi khung).
    fn run(x: &[f32], at: impl Fn(usize) -> Settings) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let mut changer = VoiceChanger::new(&at(0));
        let (mut wet, mut dry, mut delays) = (Vec::new(), Vec::new(), Vec::new());
        for (i, frame) in x.as_chunks::<FRAME>().0.iter().enumerate() {
            let (mut w, mut d) = (*frame, *frame);
            changer.process(&at(i), &mut w, &mut d);
            wet.extend_from_slice(&w);
            dry.extend_from_slice(&d);
            delays.push(changer.delay());
        }
        (wet, dry, delays)
    }

    #[test]
    fn off_changes_no_bit_and_adds_no_delay() {
        let mut x = noise(0.8, 48_000);
        (x[5], x[6], x[7]) = (f32::NAN, 1e-42, -0.0);
        let (wet, dry, delays) = run(&x, |_| settings(false, VoiceMode::Deep));
        let bits = |x: &[f32]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&wet), bits(&x));
        assert_eq!(bits(&dry), bits(&x));
        assert!(delays.iter().all(|d| *d == 0.0));
    }

    /// Bật, đang chạy, tắt, bật lại giữa chừng: tiếng gốc và tiếng đã xử lý khớp nhau ở từng mẫu, nên bấm A/B lúc nào
    /// cũng không có tiếng lọc lược. Nhiễu trắng làm lộ mọi độ lệch.
    #[test]
    fn both_paths_stay_aligned_through_every_switch() {
        let mut on = silent_change();
        let mut off = on;
        off.enabled = false;
        on.enabled = true;
        for x in [noise(0.3, 480 * 400), voice(0.3, 480 * 400)] {
            let (wet, dry, delays) = run(&x, |i| match i {
                0..20 | 120..160 | 175..180 | 300.. => off,
                _ => on,
            });
            for (i, (a, b)) in wet.iter().zip(&dry).enumerate() {
                assert!((a - b).abs() < 1e-4, "khung {}: {a} và {b}", i / 480);
            }
            assert_eq!(delays[100], DELAY as f32);
            // Độ trễ chỉ đi từng bước nhỏ: không bỏ hay lặp đoạn nào.
            for d in delays.windows(2) {
                assert!((d[1] - d[0]).abs() < 0.082 * FRAME as f32, "{d:?}");
            }
            // Khoảng 0,4 giây sau khi tắt thì trở lại đúng từng mẫu, không còn trễ.
            assert_eq!(*delays.last().unwrap(), 0.0);
            assert_eq!(wet[480 * 350..], x[480 * 350..]);
            assert_eq!(dry[480 * 350..], x[480 * 350..]);
        }
    }

    #[test]
    fn switching_and_changing_presets_never_clicks() {
        let deep = DeepVoice::presets().map(|(_, p)| p);
        let female = FemaleVoice::presets().map(|(_, p)| p);
        let presets: Vec<Settings> = (0..6)
            .map(|i| Settings {
                enabled: true,
                mode: VoiceMode::ALL[i / 3],
                deep: deep[i % 3],
                female: female[i % 3],
                ..Default::default()
            })
            .collect();
        let x = sung(0.2, 480 * 600, |t| 140.0 + 25.0 * (t * 4.0).sin());
        let steady = presets
            .iter()
            .map(|p| max_step(&run(&x, |_| *p).0[4800..]))
            .fold(0.0, f32::max);
        let (wet, ..) = run(&x, |i| {
            let mut s = presets[i / 13 % 6];
            s.enabled = i / 50 % 3 != 2;
            s
        });
        assert!(wet.iter().all(|v| v.is_finite()));
        let biggest = max_step(&wet[4800..]);
        assert!(biggest < 1.6 * steady, "{biggest} / {steady}");
        assert!(peak(&wet) < 4.0 * peak(&x));

        // Sine thuần không che được tiếng click nào.
        let x = sine(200.0, 0.3, 480 * 300);
        let on = settings(true, VoiceMode::Deep);
        let off = settings(false, VoiceMode::Deep);
        let (wet, dry, _) = run(&x, |i| if i / 60 % 2 == 1 { on } else { off });
        assert!(max_step(&wet) < 1.5 * max_step(&x), "{}", max_step(&wet));
        assert!(max_step(&dry) < 1.15 * max_step(&x), "{}", max_step(&dry));
    }

    #[test]
    fn each_direction_moves_the_voice_the_right_way() {
        let x = sung(0.2, 48_000 * 2, |_| 130.0);
        for (mode, wanted) in [
            (VoiceMode::Deep, DeepVoice::default().pitch_semitones()),
            (VoiceMode::Female, FemaleVoice::default().pitch),
        ] {
            let (wet, dry, _) = run(&x, |i| settings(i >= 10, mode));
            let heard = frequency(&wet[72_000..76_800]).unwrap();
            let semitones = 12.0 * (heard / 130.0).log2();
            assert!((semitones - wanted).abs() < 0.15, "{mode:?}: {semitones}");
            // Tiếng gốc không đổi cao độ.
            assert!((frequency(&dry[72_000..76_800]).unwrap() - 130.0).abs() < 0.5);
        }
    }

    /// Mọi preset giữ âm lượng gần như cũ, để đổi giọng không làm người nghe giật mình.
    #[test]
    fn presets_keep_the_loudness() {
        let x = voice(0.2, 48_000 * 3);
        for i in 0..6 {
            let mut s = settings(true, VoiceMode::ALL[i / 3]);
            s.deep = DeepVoice::presets()[i % 3].1;
            s.female = FemaleVoice::presets()[i % 3].1;
            let change = rms_db(&run(&x, |_| s).0[24_000..]) - rms_db(&x[24_000..]);
            assert!(change.abs() < 3.0, "{s:?}: {change:.1} dB");
        }
    }

    /// Mở đường tiếng khi Voice changer đã bật sẵn: có ngay độ trễ đủ và giọng mới, không trượt.
    #[test]
    fn starting_enabled_needs_no_ramp() {
        let x = sung(0.2, 48_000, |_| 130.0);
        let (wet, dry, delays) = run(&x, |_| settings(true, VoiceMode::Female));
        assert!(delays.iter().all(|d| *d == DELAY as f32));
        assert_eq!(dry[DELAY..], x[..x.len() - DELAY]);
        assert!(frequency(&wet[14_400..19_200]).unwrap() > 160.0);
    }
}
