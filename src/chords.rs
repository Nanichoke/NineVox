//! Máy trạng thái cho tổ hợp hai phím chính như `Ctrl+U+I`. Không gọi Windows ở đây: `platform::keyhook`
//! đưa từng sự kiện phím vào và làm theo kết luận.
//!
//! Chỉ nhớ trạng thái đang nhấn của các phím nằm trong tổ hợp. Phím khác đi qua mà không để lại gì.

use crate::hotkey::{Hotkey, HotkeyAction};

/// Khoảng cách dài nhất giữa hai lần lặp của một phím đang giữ, gồm cả lần chờ đầu của FilterKeys. Lâu
/// hơn thế thì lần nhấn trước đã mất tín hiệu nhả, chẳng hạn vì máy bị khóa, và đây là lần nhấn mới.
const LONGEST_REPEAT_MS: u32 = 2100;

const LCONTROL: u8 = 0xA2;
const RMENU: u8 = 0xA5;

/// Shift, Ctrl, Alt và Win, cả mã chung lẫn mã trái/phải.
pub fn is_modifier(vk: u8) -> bool {
    matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

#[derive(Clone, Copy, Debug)]
pub struct KeyEvent {
    /// Mã phím ảo của Windows; phím bổ trợ mang mã trái/phải.
    pub vk: u8,
    pub scan: u32,
    pub down: bool,
    /// Windows đã coi phím này là đang nhấn từ trước. Chỉ cần đúng với phím bổ trợ.
    pub was_down: bool,
    /// Mili giây, quay vòng.
    pub time: u32,
}

/// Các phím bổ trợ đang giữ, đọc từ Windows ở mỗi sự kiện nên không bao giờ kẹt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub right_alt: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Không chuyển phím này cho ứng dụng đang dùng.
    pub swallow: bool,
    pub fire: Option<HotkeyAction>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Press {
    /// Ứng dụng đang dùng chưa thấy lần nhấn này, nên cũng không được thấy lần nhả.
    swallowed: bool,
    /// Thứ tự nhấn trong lần giữ phím bổ trợ hiện tại; 0 là không còn tính vào tổ hợp nào.
    armed: u32,
    last: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Chords {
    chords: Vec<(HotkeyAction, Hotkey)>,
    keys: Vec<(u8, Option<Press>)>,
    presses: u32,
    /// Windows gửi AltGr thành Ctrl trái (mã quét có bit 0x200) rồi Alt phải.
    alt_gr: bool,
}

impl Chords {
    pub fn new(chords: &[(HotkeyAction, Hotkey)]) -> Self {
        let mut keys: Vec<_> = chords.iter().flat_map(|(_, h)| h.keys()).collect();
        keys.sort_unstable();
        keys.dedup();
        Self {
            chords: chords.to_vec(),
            keys: keys.into_iter().map(|vk| (vk, None)).collect(),
            presses: 0,
            alt_gr: false,
        }
    }

    /// Chạy trong hook toàn cục nên không cấp phát, không khóa và không gọi ra ngoài.
    pub fn feed(&mut self, event: KeyEvent, held: Held) -> Verdict {
        if is_modifier(event.vk) {
            self.modifier(event);
            return Verdict::default();
        }
        let Some(at) = self.keys.iter().position(|(vk, _)| *vk == event.vk) else {
            return Verdict::default();
        };
        if !event.down {
            let press = self.keys[at].1.take();
            return Verdict {
                swallow: press.is_some_and(|p| p.swallowed),
                fire: None,
            };
        }
        let alt_gr = self.alt_gr && held.right_alt;
        let here = |h: &Hotkey| {
            let modifiers = (h.ctrl, h.alt, h.shift) == (held.ctrl, held.alt, held.shift);
            modifiers && !held.win && !alt_gr && h.has(event.vk)
        };
        let owned = self.chords.iter().any(|(_, h)| here(h));
        if let Some(press) = &mut self.keys[at].1
            && event.time.wrapping_sub(press.last) <= LONGEST_REPEAT_MS
        {
            press.last = event.time;
            return Verdict {
                swallow: owned || press.swallowed,
                fire: None,
            };
        }
        let mut armed = 0;
        let mut fire = None;
        if owned {
            self.presses = self.presses.wrapping_add(1).max(1);
            armed = self.presses;
            // Một lần nhấn chỉ chạy một chức năng: tổ hợp với phím kia được nhấn gần nhất.
            fire = self
                .chords
                .iter()
                .filter(|(_, h)| here(h))
                .filter_map(|(action, h)| {
                    let other = h.keys().find(|vk| *vk != event.vk)?;
                    let (_, press) = self.keys.iter().find(|(vk, _)| *vk == other)?;
                    let order = press.as_ref()?.armed;
                    (order > 0).then_some((order, *action))
                })
                .max_by_key(|(order, _)| *order)
                .map(|(_, action)| action);
        }
        self.keys[at].1 = Some(Press {
            swallowed: owned,
            armed,
            last: event.time,
        });
        Verdict {
            swallow: owned,
            fire,
        }
    }

    /// Nhấn hay nhả phím bổ trợ là bắt đầu lại. Nhờ vậy một phím chính bị mất tín hiệu nhả không thể
    /// tự góp vào tổ hợp ở lần giữ Ctrl sau.
    fn modifier(&mut self, event: KeyEvent) {
        match event.vk {
            LCONTROL if event.down => self.alt_gr = event.scan & 0x200 != 0,
            RMENU if !event.down => self.alt_gr = false,
            _ => {}
        }
        if event.down && event.was_down {
            return;
        }
        for (_, press) in &mut self.keys {
            if let Some(press) = press {
                press.armed = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use HotkeyAction::*;

    const PASS: Verdict = Verdict {
        swallow: false,
        fire: None,
    };
    const HOLD: Verdict = Verdict {
        swallow: true,
        fire: None,
    };
    const RCONTROL: u8 = 0xA3;
    const LMENU: u8 = 0xA4;
    const LSHIFT: u8 = 0xA0;
    const LWIN: u8 = 0x5B;

    fn fires(action: HotkeyAction) -> Verdict {
        Verdict {
            swallow: true,
            fire: Some(action),
        }
    }

    /// Bàn phím giả: giữ trạng thái phím bổ trợ như Windows, mỗi sự kiện cách nhau 30 ms.
    struct Board {
        chords: Chords,
        down: Vec<u8>,
        time: u32,
    }

    impl Board {
        fn new(chords: &[(HotkeyAction, &str)]) -> Self {
            let chords: Vec<_> = chords
                .iter()
                .map(|(a, text)| (*a, text.parse().unwrap()))
                .collect();
            Self {
                chords: Chords::new(&chords),
                down: Vec::new(),
                time: u32::MAX - 100,
            }
        }

        fn event(&mut self, vk: u8, scan: u32, down: bool) -> Verdict {
            self.time = self.time.wrapping_add(30);
            let any = |list: &[u8]| self.down.iter().any(|vk| list.contains(vk));
            let held = Held {
                ctrl: any(&[LCONTROL, RCONTROL]),
                alt: any(&[LMENU, RMENU]),
                shift: any(&[LSHIFT]),
                win: any(&[LWIN]),
                right_alt: any(&[RMENU]),
            };
            let event = KeyEvent {
                vk,
                scan,
                down,
                was_down: self.down.contains(&vk),
                time: self.time,
            };
            let verdict = self.chords.feed(event, held);
            // Windows không ghi nhận phím đã bị giữ lại.
            if !verdict.swallow {
                self.down.retain(|k| *k != vk);
                if down {
                    self.down.push(vk);
                }
            }
            verdict
        }

        fn press(&mut self, vk: u8) -> Verdict {
            self.event(vk, 0, true)
        }

        fn release(&mut self, vk: u8) -> Verdict {
            self.event(vk, 0, false)
        }
    }

    #[test]
    fn fires_once_in_either_order_with_either_ctrl() {
        for ctrl in [LCONTROL, RCONTROL] {
            for [first, second] in [[b'U', b'I'], [b'I', b'U']] {
                let mut b = Board::new(&[(Mute, "Ctrl+U+I")]);
                assert_eq!(b.press(ctrl), PASS);
                assert_eq!(b.press(first), HOLD);
                assert_eq!(b.press(second), fires(Mute));
                assert_eq!(b.release(second), HOLD);
                assert_eq!(b.release(first), HOLD);
                assert_eq!(b.release(ctrl), PASS);
            }
        }
    }

    #[test]
    fn holding_does_not_repeat_but_pressing_again_does() {
        let mut b = Board::new(&[(Mute, "Ctrl+U+I")]);
        b.press(LCONTROL);
        b.press(b'U');
        assert_eq!(b.press(b'U'), HOLD, "phím đầu tự lặp");
        assert_eq!(b.press(b'I'), fires(Mute));
        for _ in 0..200 {
            assert_eq!(b.press(b'I'), HOLD);
        }
        // Thả một trong hai phím rồi nhấn lại, phím kia vẫn giữ.
        for key in [b'I', b'U', b'U', b'I'] {
            assert_eq!(b.release(key), HOLD);
            assert_eq!(b.press(key), fires(Mute));
        }
    }

    #[test]
    fn letting_go_of_ctrl_starts_over() {
        let mut b = Board::new(&[(Mute, "Ctrl+U+I")]);
        b.press(LCONTROL);
        b.press(b'U');
        b.release(LCONTROL);
        // U vẫn bị giữ và tự lặp: không được gõ chữ "u" vào ứng dụng.
        assert_eq!(b.press(b'U'), HOLD);
        assert_eq!(b.press(b'I'), PASS, "không còn Ctrl");
        b.release(b'I');
        b.press(LCONTROL);
        assert_eq!(b.press(b'I'), HOLD, "U thuộc lần giữ Ctrl trước");
        assert_eq!(b.release(b'U'), HOLD);
        assert_eq!(b.press(b'U'), fires(Mute));
    }

    /// Một số công cụ điều khiển từ xa gửi lại Ctrl trước mỗi phím.
    #[test]
    fn repeated_ctrl_does_not_break_the_combination() {
        let mut b = Board::new(&[(Mute, "Ctrl+U+I")]);
        b.press(LCONTROL);
        b.press(b'U');
        b.press(LCONTROL);
        assert_eq!(b.press(b'I'), fires(Mute));
    }

    /// Máy bị khóa hay UAC hiện lên khi đang giữ Ctrl+U: hook không thấy phím nào được nhả.
    #[test]
    fn lost_key_up_never_fires_or_eats_typing_later() {
        let mut b = Board::new(&[(Mute, "Ctrl+U+I")]);
        b.press(LCONTROL);
        b.press(b'U');
        b.down.clear();
        b.time = b.time.wrapping_add(5000);
        b.press(LCONTROL);
        assert_eq!(b.press(b'I'), HOLD, "U không còn được giữ");
        b.release(b'I');
        b.release(LCONTROL);
        assert_eq!(b.press(b'U'), PASS, "gõ chữ u bình thường");
        assert_eq!(b.release(b'U'), PASS);
    }

    #[test]
    fn single_keys_are_held_back_only_with_exactly_these_modifiers() {
        let mut b = Board::new(&[(Mute, "Ctrl+U+I")]);
        for key in [b'U', b'I'] {
            assert_eq!((b.press(key), b.release(key)), (PASS, PASS));
        }
        for extra in [LSHIFT, LMENU, LWIN] {
            b.press(LCONTROL);
            b.press(extra);
            for key in [b'U', b'I'] {
                assert_eq!(b.press(key), PASS, "{extra:#x}");
            }
            for key in [b'U', b'I', extra, LCONTROL] {
                assert_eq!(b.release(key), PASS);
            }
        }
        // Đã gõ U trước khi giữ Ctrl: ứng dụng đã thấy lần nhấn nên phải thấy cả lần nhả.
        b.press(b'U');
        b.press(LCONTROL);
        assert_eq!(b.press(b'I'), HOLD);
        assert_eq!(b.release(b'U'), PASS);
    }

    #[test]
    fn other_keys_leave_no_trace() {
        let mut b = Board::new(&[(Mute, "Ctrl+U+I")]);
        b.press(LCONTROL);
        let before = format!("{:?}", b.chords);
        for key in (0..=255).filter(|k| !is_modifier(*k) && ![b'U', b'I'].contains(k)) {
            assert_eq!(b.press(key), PASS);
            assert_eq!(b.release(key), PASS);
        }
        assert_eq!(format!("{:?}", b.chords), before);
        assert_eq!(b.chords.keys.len(), 2);
    }

    #[test]
    fn alt_gr_is_typing_not_ctrl_alt() {
        let mut b = Board::new(&[(Mute, "Ctrl+Alt+U+I")]);
        b.event(LCONTROL, 0x21D, true);
        b.press(RMENU);
        for key in [b'U', b'I'] {
            assert_eq!(b.press(key), PASS);
        }
        for key in [b'U', b'I', LCONTROL, RMENU] {
            assert_eq!(b.release(key), PASS);
        }
        // Ctrl và Alt thật, kể cả Alt phải trên bố cục không có AltGr.
        for alt in [LMENU, RMENU] {
            b.event(LCONTROL, 0x1D, true);
            b.press(alt);
            assert_eq!(b.press(b'U'), HOLD);
            assert_eq!(b.press(b'I'), fires(Mute));
            for key in [b'U', b'I', alt, LCONTROL] {
                b.release(key);
            }
        }
    }

    #[test]
    fn one_press_never_runs_two_actions() {
        let mut b = Board::new(&[(Mute, "Ctrl+U+I"), (Bypass, "Ctrl+I+O")]);
        b.press(LCONTROL);
        b.press(b'U');
        b.press(b'O');
        assert_eq!(b.press(b'I'), fires(Bypass), "O được nhấn sau U");
        b.release(b'O');
        b.release(b'I');
        assert_eq!(b.press(b'I'), fires(Mute));
    }
}
