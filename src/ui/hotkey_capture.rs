//! Gom các phím người dùng nhấn khi đang chờ đặt phím tắt thành một tổ hợp một hoặc hai phím chính.
//!
//! `Ctrl+U` có thể là phần đầu của `Ctrl+U+I`, nên chỉ chốt khi mọi phím đã được thả. Nhờ vậy phím vừa
//! đặt cũng không bao giờ tự chạy vì tay còn đang giữ.

use eframe::egui::{Event, Key, Modifiers};

use crate::hotkey::{Hotkey, HotkeyAction, key_code};
use crate::i18n::{Text, t, text, tf};

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Không liên quan: để nguyên cho phần khác của giao diện.
    Ignore,
    /// Đã nhận, chờ tiếp.
    Wait,
    Cancel,
    Refuse(Text),
}

#[derive(Clone, Debug)]
pub struct Capture {
    pub action: HotkeyAction,
    keys: Option<Hotkey>,
    /// Phím chính đang giữ, theo vị trí trên bàn phím: giữ Shift thì `1` nhấn xuống báo là `!`.
    down: Vec<Key>,
    /// Vừa bị từ chối: bỏ qua mọi phím cho tới khi thả hết các phím chính.
    refused: bool,
}

impl Capture {
    pub fn new(action: HotkeyAction) -> Self {
        Self {
            action,
            keys: None,
            down: Vec::new(),
            refused: false,
        }
    }

    /// `alt_right` là phím Alt phải đang được giữ. Với bố cục có AltGr, đó là AltGr: winit báo nó mà
    /// không kèm Ctrl hay Alt nào.
    pub fn feed(&mut self, event: &Event, alt_right: bool) -> Step {
        let (key, physical, held) = match event {
            Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat: false,
                modifiers,
            } => (*key, *physical_key, *modifiers),
            Event::Key {
                key,
                physical_key,
                pressed: false,
                ..
            } => {
                let id = physical_key.unwrap_or(*key);
                self.down.retain(|k| *k != id);
                self.refused &= !self.down.is_empty();
                return Step::Ignore;
            }
            // egui đổi Ctrl+C, Ctrl+X, Ctrl+V và các tổ hợp Insert/Delete tương đương thành sự kiện này.
            Event::Copy | Event::Cut | Event::Paste(_) => {
                return self.refuse(text!(
                    "Tổ hợp này dùng để chép, cắt hoặc dán",
                    "This combination is used to copy, cut, or paste"
                ));
            }
            _ => return Step::Ignore,
        };
        match key {
            Key::Escape => return Step::Cancel,
            Key::ControlLeft
            | Key::ControlRight
            | Key::AltLeft
            | Key::AltRight
            | Key::ShiftLeft
            | Key::ShiftRight => return Step::Wait,
            _ => {}
        }
        let alone = self.down.is_empty();
        self.down.push(physical.unwrap_or(key));
        if self.refused {
            return Step::Wait;
        }
        if alt_right && !held.alt {
            return self.refuse(text!(
                "AltGr không dùng làm phím tắt được; hãy giữ Ctrl+Alt",
                "AltGr cannot be used in a hotkey; hold Ctrl+Alt instead"
            ));
        }
        let Some(vk) = key_code(key.name()).or_else(|| digit(physical?)) else {
            return self.refuse(text!(
                "Phím {} chưa được hỗ trợ",
                "The {} key is not supported",
                key.name()
            ));
        };
        let (first, second) = match self.keys {
            // Phím trước đã thả thì hai phím không cùng được giữ: đây là lựa chọn mới.
            Some(keys) if !alone && keys.has(vk) => (keys.vk, keys.second),
            Some(keys) if !alone && keys.second.is_none() => (keys.vk, Some(vk)),
            Some(_) if !alone => {
                return self.refuse(text!(
                    "Phím tắt có tối đa hai phím chính",
                    "A hotkey can have at most two main keys"
                ));
            }
            _ => (vk, None),
        };
        let keys = Hotkey {
            ctrl: held.ctrl,
            alt: held.alt,
            shift: held.shift,
            vk: first,
            second,
        };
        match keys.check() {
            Ok(keys) => {
                self.keys = Some(keys);
                Step::Wait
            }
            Err(e) => self.refuse(e),
        }
    }

    fn refuse(&mut self, error: Text) -> Step {
        self.keys = None;
        self.refused = !self.down.is_empty();
        Step::Refuse(error)
    }

    /// Tổ hợp đã chốt, khi không còn phím nào được giữ. Trùng với chức năng khác hay không vẫn do
    /// `Hotkeys::assign` quyết định.
    pub fn finish(&mut self, held: Modifiers) -> Option<Hotkey> {
        let released = self.down.is_empty() && !held.any();
        released.then(|| self.keys.take())?
    }

    /// Chữ trên nút đang chờ: tổ hợp đã nhận, hoặc các phím bổ trợ đang giữ.
    pub fn prompt(&self, held: Modifiers) -> String {
        if let Some(keys) = self.keys {
            let more = if keys.second.is_some() { "" } else { "+…" };
            return format!("{keys}{more}");
        }
        let keys: String = [
            (held.ctrl, "Ctrl+"),
            (held.alt, "Alt+"),
            (held.shift, "Shift+"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        if keys.is_empty() {
            t!("Bấm phím… (Esc để hủy)", "Press keys… (Esc cancels)").to_owned()
        } else {
            tf!("{keys}… (Esc để hủy)", "{keys}… (Esc cancels)")
        }
    }
}

/// Giữ Shift thì phím `1` báo là `!`; phím tắt vẫn là phím số đó.
fn digit(physical: Key) -> Option<u8> {
    key_code(physical.name()).filter(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, set_lang};

    const CTRL: Modifiers = Modifiers::CTRL;
    const NONE: Modifiers = Modifiers::NONE;

    fn event(key: Key, physical: Key, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(physical),
            pressed,
            repeat: false,
            modifiers,
        }
    }

    fn new() -> Capture {
        Capture::new(HotkeyAction::Mute)
    }

    impl Capture {
        fn press(&mut self, key: Key, held: Modifiers) -> Step {
            self.feed(&event(key, key, true, held), false)
        }

        fn release(&mut self, key: Key) {
            let step = self.feed(&event(key, key, false, NONE), false);
            assert_eq!(step, Step::Ignore);
        }

        fn saved(&mut self) -> Option<String> {
            self.finish(NONE).map(|k| k.to_string())
        }
    }

    fn message(step: Step) -> Text {
        match step {
            Step::Refuse(text) => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn modifiers_alone_keep_waiting() {
        for key in [
            Key::ControlLeft,
            Key::ControlRight,
            Key::AltLeft,
            Key::AltRight,
            Key::ShiftLeft,
            Key::ShiftRight,
        ] {
            // Trạng thái phím bổ trợ có thể tới trước hoặc sau chính phím đó.
            for held in [CTRL, NONE, CTRL | Modifiers::ALT] {
                let mut c = new();
                let step = c.feed(&event(key, key, true, held), key == Key::AltRight);
                assert_eq!(step, Step::Wait, "{key:?}");
                c.release(key);
                assert_eq!(c.saved(), None);
            }
        }
    }

    #[test]
    fn one_main_key_is_saved_when_everything_is_released() {
        let (alt, shift) = (Modifiers::ALT, Modifiers::SHIFT);
        for (key, held, expected) in [
            (Key::U, CTRL, "Ctrl+U"),
            (Key::M, CTRL | alt, "Ctrl+Alt+M"),
            (Key::F9, CTRL | shift, "Ctrl+Shift+F9"),
            (Key::Num0, alt, "Alt+0"),
            (Key::F9, NONE, "F9"),
        ] {
            let mut c = new();
            assert_eq!(c.press(key, held), Step::Wait);
            assert_eq!(c.finish(held), None, "còn giữ phím chính");
            c.release(key);
            if held.any() {
                assert_eq!(c.finish(held), None, "còn giữ phím bổ trợ");
            }
            assert_eq!(c.saved().unwrap(), expected);
            assert_eq!(c.saved(), None, "chỉ chốt một lần");
        }
        // Shift được thả trước phím số: nhả xuống báo tên khác lúc nhấn.
        let mut c = new();
        c.feed(
            &event(Key::Exclamationmark, Key::Num1, true, CTRL | shift),
            false,
        );
        c.release(Key::Num1);
        assert_eq!(c.saved().unwrap(), "Ctrl+Shift+1");
        // Alt phải trên bố cục không có AltGr là Alt bình thường.
        let mut c = new();
        c.feed(&event(Key::M, Key::M, true, alt), true);
        c.release(Key::M);
        assert_eq!(c.saved().unwrap(), "Alt+M");
    }

    #[test]
    fn two_main_keys_held_together_are_saved_in_order() {
        for (first, second, expected) in
            [(Key::U, Key::I, "Ctrl+U+I"), (Key::I, Key::U, "Ctrl+I+U")]
        {
            for released_first in [first, second] {
                let mut c = new();
                assert_eq!(c.press(first, CTRL), Step::Wait);
                assert_eq!(c.prompt(CTRL), format!("Ctrl+{}+…", first.name()));
                assert_eq!(c.press(second, CTRL), Step::Wait);
                assert_eq!(c.prompt(CTRL), expected);
                c.release(released_first);
                assert_eq!(c.saved(), None);
                assert_eq!(c.prompt(NONE), expected, "vẫn hiện trong lúc thả tay");
                c.release(if released_first == first {
                    second
                } else {
                    first
                });
                assert_eq!(c.saved().unwrap(), expected);
            }
        }
    }

    #[test]
    fn keys_pressed_one_after_another_are_not_a_combination() {
        let mut c = new();
        c.press(Key::U, CTRL);
        c.release(Key::U);
        c.press(Key::I, CTRL);
        c.release(Key::I);
        assert_eq!(c.saved().unwrap(), "Ctrl+I");
    }

    #[test]
    fn refused_combination_is_dropped_until_the_keys_are_released() {
        let mut c = new();
        c.press(Key::U, CTRL);
        c.press(Key::I, CTRL);
        let three = message(c.press(Key::O, CTRL));
        assert!(three.as_str().contains("tối đa hai"));
        assert_eq!(c.press(Key::P, CTRL), Step::Wait);
        for key in [Key::U, Key::I, Key::O, Key::P] {
            assert_eq!(c.saved(), None);
            c.release(key);
        }
        assert_eq!(c.saved(), None, "không lưu phần còn sót");
        // Ctrl vẫn giữ, thử ngay phím khác.
        assert_eq!(c.press(Key::K, CTRL), Step::Wait);
        c.release(Key::K);
        assert_eq!(c.saved().unwrap(), "Ctrl+K");

        // Alt+1 dùng được, thêm phím thứ hai thì không.
        let mut c = new();
        assert_eq!(c.press(Key::Num1, Modifiers::ALT), Step::Wait);
        let menu = message(c.press(Key::Num2, Modifiers::ALT));
        assert!(menu.as_str().contains("cần thêm Ctrl"));
        c.release(Key::Num1);
        c.release(Key::Num2);
        assert_eq!(c.saved(), None);

        // Phần nào của tổ hợp cũng phải an toàn, vì phím đó sẽ bị giữ lại.
        for (first, second) in [(Key::U, Key::Z), (Key::Z, Key::U)] {
            let mut c = new();
            let steps = [c.press(first, CTRL), c.press(second, CTRL)];
            assert!(steps.iter().any(|s| matches!(s, Step::Refuse(_))));
            c.release(first);
            c.release(second);
            assert_eq!(c.saved(), None);
        }
    }

    #[test]
    fn refusals_follow_the_language() {
        let enter = message(new().press(Key::Enter, CTRL));
        // Chỉ hàng số mới lấy theo vị trí phím; ký tự khác thì không đoán.
        let quote = message(new().feed(&event(Key::Quote, Key::Q, true, CTRL), false));
        let alt_gr = message(new().feed(&event(Key::M, Key::M, true, NONE), true));
        let paste = message(new().feed(&Event::Paste("bí mật".into()), false));
        assert_eq!(enter.as_str(), "Phím Enter chưa được hỗ trợ");
        assert!(alt_gr.as_str().starts_with("AltGr không"));
        set_lang(Lang::En);
        assert_eq!(enter.as_str(), "The Enter key is not supported");
        assert_eq!(quote.as_str(), "The Quote key is not supported");
        assert!(alt_gr.as_str().contains("hold Ctrl+Alt"));
        assert_eq!(
            paste.as_str(),
            "This combination is used to copy, cut, or paste"
        );
    }

    #[test]
    fn escape_cancels_and_other_events_pass_through() {
        let mut c = new();
        c.press(Key::U, CTRL);
        assert_eq!(c.press(Key::Escape, CTRL), Step::Cancel);
        let mut repeated = event(Key::M, Key::M, true, CTRL);
        if let Event::Key { repeat, .. } = &mut repeated {
            *repeat = true;
        }
        for event in [repeated, Event::PointerGone] {
            assert_eq!(new().feed(&event, false), Step::Ignore);
        }
    }

    #[test]
    fn button_shows_held_modifiers() {
        let all = CTRL | Modifiers::ALT | Modifiers::SHIFT;
        assert_eq!(new().prompt(NONE), "Bấm phím… (Esc để hủy)");
        assert_eq!(new().prompt(all), "Ctrl+Alt+Shift+… (Esc để hủy)");
        set_lang(Lang::En);
        let ctrl_alt = CTRL | Modifiers::ALT;
        assert_eq!(new().prompt(ctrl_alt), "Ctrl+Alt+… (Esc cancels)");
    }
}
