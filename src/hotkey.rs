//! Phím tắt toàn cục: kiểu dữ liệu, đọc/ghi dạng chữ, và luật xung đột. Không gọi Windows ở đây;
//! việc đăng ký thật nằm trong `platform::shell` qua trait `Registrar`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::i18n::{Text, t, text};

/// Các phím có tên riêng, theo mã phím ảo của Windows. Chữ, số và F1–F24 được tính trực tiếp.
const NAMED: [(&str, u8); 12] = [
    ("Pause", 0x13),
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
];
const F1: u8 = 0x70;
const F12: u8 = 0x7B;
const F24: u8 = 0x87;
const PAUSE: u8 = 0x13;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Mã phím ảo của Windows.
    pub vk: u8,
    /// Phím chính thứ hai, theo thứ tự người dùng đã nhấn.
    pub second: Option<u8>,
}

fn key_name(vk: u8) -> Option<String> {
    match vk {
        b'A'..=b'Z' | b'0'..=b'9' => Some(char::from(vk).to_string()),
        F1..=F24 => Some(format!("F{}", vk - F1 + 1)),
        _ => NAMED
            .iter()
            .find(|(_, code)| *code == vk)
            .map(|(name, _)| (*name).to_owned()),
    }
}

/// Mã phím ảo của một tên phím như `M`, `F9`, `PageUp`. Không phân biệt hoa thường.
pub fn key_code(name: &str) -> Option<u8> {
    if let [c] = name.as_bytes()
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_ascii_uppercase());
    }
    if let Some(n) = name.strip_prefix(['F', 'f']).and_then(|n| n.parse().ok())
        && (1..=24u8).contains(&n)
    {
        return Some(F1 + n - 1);
    }
    NAMED
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, code)| *code)
}

impl Hotkey {
    /// Một hoặc hai phím chính.
    pub fn keys(self) -> impl Iterator<Item = u8> {
        [Some(self.vk), self.second].into_iter().flatten()
    }

    pub fn has(self, vk: u8) -> bool {
        self.keys().any(|k| k == vk)
    }

    /// Từng phím chính đi riêng với cùng phím bổ trợ, như `Ctrl+U` và `Ctrl+I` của `Ctrl+U+I`.
    pub fn parts(self) -> impl Iterator<Item = Self> {
        self.keys().map(move |vk| Self {
            vk,
            second: None,
            ..self
        })
    }

    /// Bấm tổ hợp này có chạm vào tổ hợp kia không: trùng nhau bất kể thứ tự, hoặc cái này là phần đầu
    /// của cái kia. Phím bổ trợ khác nhau thì không bao giờ chạy cùng lúc.
    pub fn conflicts(self, other: Self) -> bool {
        (self.ctrl, self.alt, self.shift) == (other.ctrl, other.alt, other.shift)
            && (self.keys().all(|k| other.has(k)) || other.keys().all(|k| self.has(k)))
    }

    /// Từ chối những tổ hợp sẽ cướp phím gõ thường ngày của ứng dụng khác. Tổ hợp hai phím giữ lại cả
    /// từng phím riêng lẻ, nên mỗi phần của nó cũng phải qua được luật này.
    pub fn check(self) -> Result<Self, Text> {
        if self.second == Some(self.vk) {
            return Err(text!(
                "Hai phím chính phải khác nhau",
                "The two main keys must be different"
            ));
        }
        for part in self.parts() {
            part.check_single()?;
        }
        // Ứng dụng không thấy hai phím chính, nên với nó đây là nhấn rồi thả riêng Alt.
        if self.second.is_some() && self.alt && !self.ctrl {
            return Err(text!(
                "Tổ hợp hai phím có Alt cần thêm Ctrl; nếu không, thả Alt sẽ mở thanh menu của ứng dụng",
                "Two-key hotkeys with Alt also need Ctrl; otherwise releasing Alt opens the app's menu bar"
            ));
        }
        Ok(self)
    }

    fn check_single(self) -> Result<(), Text> {
        if key_name(self.vk).is_none() {
            return Err(text!(
                "Phím này chưa được hỗ trợ làm phím tắt",
                "This key cannot be used as a hotkey"
            ));
        }
        let bare = !self.ctrl && !self.alt;
        let function_key = (F1..=F24).contains(&self.vk) || self.vk == PAUSE;
        if bare && !function_key {
            return Err(text!(
                "Phím này cần đi kèm Ctrl hoặc Alt",
                "This key needs Ctrl or Alt with it"
            ));
        }
        if bare && self.vk == F12 {
            return Err(text!(
                "Windows giữ F12 cho trình gỡ lỗi; hãy thêm Ctrl hoặc Alt",
                "Windows reserves F12 for debuggers; add Ctrl or Alt"
            ));
        }
        let only_ctrl = self.ctrl && !self.alt && !self.shift;
        if only_ctrl && b"ACSVXYZ".contains(&self.vk) {
            return Err(text!(
                "{self} là phím soạn thảo thông dụng",
                "{self} is a common editing shortcut"
            ));
        }
        let alt_f4 = self.alt && self.vk == F1 + 3;
        let ctrl_alt_del = self.ctrl && self.alt && self.vk == 0x2E;
        if alt_f4 || ctrl_alt_del {
            return Err(text!(
                "{self} là phím của Windows",
                "{self} is a Windows shortcut"
            ));
        }
        Ok(())
    }
}

impl Hotkey {
    fn check_against(self, held: Self, holder: HotkeyAction) -> Result<(), Text> {
        if !self.conflicts(held) {
            return Ok(());
        }
        Err(if self.second.is_some() == held.second.is_some() {
            text!(
                "{self} đang dùng cho \"{}\"",
                "{self} is already used for \"{}\"",
                holder.label()
            )
        } else {
            text!(
                "{self} chồng lên {held} đang dùng cho \"{}\"",
                "{self} overlaps with {held}, which is used for \"{}\"",
                holder.label()
            )
        })
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        for (i, vk) in self.keys().enumerate() {
            let plus = if i > 0 { "+" } else { "" };
            let name = key_name(vk).unwrap_or_else(|| format!("#{vk}"));
            write!(f, "{plus}{name}")?;
        }
        Ok(())
    }
}

impl FromStr for Hotkey {
    type Err = Text;

    fn from_str(text: &str) -> Result<Self, Text> {
        let mut hotkey = Self {
            ctrl: false,
            alt: false,
            shift: false,
            vk: 0,
            second: None,
        };
        for part in text.split('+').map(str::trim) {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" => &mut hotkey.ctrl,
                "alt" => &mut hotkey.alt,
                "shift" => &mut hotkey.shift,
                _ => {
                    let code = key_code(part).ok_or_else(|| {
                        text!("Không hiểu phím \"{part}\"", "Unknown key \"{part}\"")
                    })?;
                    if hotkey.vk == 0 {
                        hotkey.vk = code;
                    } else if hotkey.second.replace(code).is_some() {
                        return Err(text!(
                            "\"{text}\" có hơn hai phím chính",
                            "\"{text}\" has more than two main keys"
                        ));
                    }
                    continue;
                }
            };
            if std::mem::replace(flag, true) {
                return Err(text!(
                    "\"{text}\" lặp phím bổ trợ",
                    "\"{text}\" repeats a modifier key"
                ));
            }
        }
        if hotkey.vk == 0 {
            return Err(text!(
                "\"{text}\" thiếu phím chính",
                "\"{text}\" has no main key"
            ));
        }
        hotkey.check()
    }
}

impl TryFrom<String> for Hotkey {
    type Error = Text;
    fn try_from(text: String) -> Result<Self, Text> {
        text.parse()
    }
}

impl From<Hotkey> for String {
    fn from(hotkey: Hotkey) -> Self {
        hotkey.to_string()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Mute,
    Bypass,
    Window,
    NextProfile,
}

impl HotkeyAction {
    pub const ALL: [Self; 4] = [Self::Mute, Self::Bypass, Self::Window, Self::NextProfile];

    /// Số nhận diện khi đăng ký với Windows.
    pub fn id(self) -> i32 {
        self as i32 + 1
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mute => t!("Tắt/bật mic (Mute)", "Mute/unmute mic"),
            Self::Bypass => t!(
                "Đổi A · Gốc / B · Đã xử lý",
                "Switch A · Original / B · Processed"
            ),
            Self::Window => t!("Mở/ẩn cửa sổ", "Show/hide window"),
            Self::NextProfile => t!("Chuyển profile tiếp theo", "Next profile"),
        }
    }
}

/// Phím của một chức năng. Tắt thì vẫn nhớ tổ hợp để bật lại.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub keys: Option<Hotkey>,
    pub enabled: bool,
}

impl Default for Binding {
    fn default() -> Self {
        Self {
            keys: None,
            enabled: true,
        }
    }
}

/// Mặc định không đặt phím nào: NineVox không chiếm phím khi người dùng chưa chọn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub mute: Binding,
    pub bypass: Binding,
    pub window: Binding,
    pub next_profile: Binding,
}

impl Hotkeys {
    pub fn get(&self, action: HotkeyAction) -> &Binding {
        match action {
            HotkeyAction::Mute => &self.mute,
            HotkeyAction::Bypass => &self.bypass,
            HotkeyAction::Window => &self.window,
            HotkeyAction::NextProfile => &self.next_profile,
        }
    }

    pub fn get_mut(&mut self, action: HotkeyAction) -> &mut Binding {
        match action {
            HotkeyAction::Mute => &mut self.mute,
            HotkeyAction::Bypass => &mut self.bypass,
            HotkeyAction::Window => &mut self.window,
            HotkeyAction::NextProfile => &mut self.next_profile,
        }
    }

    /// Đặt phím cho một chức năng; từ chối nếu chức năng khác đang giữ tổ hợp trùng hoặc chồng lên nó.
    pub fn assign(&mut self, action: HotkeyAction, keys: Hotkey) -> Result<(), Text> {
        let keys = keys.check()?;
        let others = HotkeyAction::ALL.into_iter().filter(|a| *a != action);
        for holder in others {
            if let Some(held) = self.get(holder).keys {
                keys.check_against(held, holder)?;
            }
        }
        *self.get_mut(action) = Binding {
            keys: Some(keys),
            enabled: true,
        };
        Ok(())
    }

    pub fn clear(&mut self, action: HotkeyAction) {
        *self.get_mut(action) = Binding::default();
    }

    /// Các phím cần đăng ký với Windows.
    pub fn active(&self) -> Vec<(HotkeyAction, Hotkey)> {
        HotkeyAction::ALL
            .into_iter()
            .filter_map(|a| {
                let binding = self.get(a);
                binding.keys.filter(|_| binding.enabled).map(|k| (a, k))
            })
            .collect()
    }
}

/// Nơi đăng ký phím thật; test thay bằng bản giả.
pub trait Registrar {
    fn register(&mut self, id: i32, hotkey: Hotkey) -> Result<(), Text>;
    fn unregister(&mut self, id: i32);
    /// Thay toàn bộ tổ hợp hai phím đang theo dõi; danh sách rỗng là ngừng theo dõi bàn phím.
    fn watch(&mut self, chords: &[(HotkeyAction, Hotkey)]) -> Result<(), Text>;
}

/// Các phím đang giữ. Đổi danh sách thì gỡ hết rồi đăng ký lại, nên không sót phím cũ.
#[derive(Default)]
pub struct Registered {
    /// Một phím chính: Windows giữ hộ.
    single: Vec<HotkeyAction>,
    /// Hai phím chính: tự theo dõi.
    chords: Vec<HotkeyAction>,
}

impl Registered {
    pub fn action(&self, id: i32) -> Option<HotkeyAction> {
        let mut all = self.single.iter().chain(&self.chords);
        all.find(|a| a.id() == id).copied()
    }

    /// Trả về lỗi của từng phím không đăng ký được; các phím khác vẫn dùng bình thường.
    pub fn apply(
        &mut self,
        wanted: &[(HotkeyAction, Hotkey)],
        registrar: &mut impl Registrar,
    ) -> Vec<(HotkeyAction, Text)> {
        for action in self.single.drain(..) {
            registrar.unregister(action.id());
        }
        let mut failed = Vec::new();
        let mut accepted: Vec<(HotkeyAction, Hotkey)> = Vec::new();
        for (action, hotkey) in wanted {
            // Giao diện đã chặn chồng phím; ở đây chỉ còn cấu hình sửa tay.
            let clash = accepted
                .iter()
                .find_map(|(holder, held)| hotkey.check_against(*held, *holder).err());
            let result = match clash {
                Some(e) => Err(e),
                None if hotkey.second.is_some() => Ok(()),
                None => registrar
                    .register(action.id(), *hotkey)
                    .map(|()| self.single.push(*action)),
            };
            match result {
                Ok(()) => accepted.push((*action, *hotkey)),
                Err(e) => failed.push((*action, e)),
            }
        }
        accepted.retain(|(_, hotkey)| hotkey.second.is_some());
        self.chords.clear();
        match registrar.watch(&accepted) {
            Ok(()) => self.chords.extend(accepted.iter().map(|(a, _)| *a)),
            Err(e) => failed.extend(accepted.iter().map(|(a, _)| (*a, e.clone()))),
        }
        failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    fn keys(text: &str) -> Hotkey {
        text.parse().unwrap()
    }

    #[test]
    fn text_form_round_trips() {
        for text in [
            "Ctrl+Alt+M",
            "F9",
            "Pause",
            "Ctrl+Shift+F12",
            "Alt+0",
            "Ctrl+Alt+Shift+PageDown",
            "Ctrl+U+I",
            "Ctrl+I+U",
            "Ctrl+Alt+U+I",
            "Ctrl+Alt+1+2",
            "F9+F10",
        ] {
            assert_eq!(keys(text).to_string(), text);
        }
        assert_eq!(keys(" shift + ctrl+m ").to_string(), "Ctrl+Shift+M");
        assert_eq!((keys("Ctrl+Alt+M").vk, keys("F24").vk), (0x4D, 0x87));
    }

    #[test]
    fn bad_or_harmful_combinations_are_refused() {
        for text in [
            "",
            "Ctrl",
            "M",
            "Shift+M",
            "Ctrl+Alt",
            "Ctrl+M+N+O",
            "Ctrl+M+M",
            "U+I",
            "Shift+U+I",
            "U+F9",
            "F9+F12",
            "Ctrl+U+C",
            "Ctrl+Z+U",
            "Alt+F4+U",
            "Alt+1+2",
            "Alt+Shift+F9+F10",
            "Ctrl+Alt+U+Delete",
            "Ctrl+Ctrl+M",
            "Win+M",
            "Ctrl+É",
            "F25",
            "F0",
            "F12",
            "Ctrl+C",
            "Alt+F4",
            "Ctrl+Alt+Delete",
        ] {
            assert!(text.parse::<Hotkey>().is_err(), "{text}");
        }
    }

    #[test]
    fn nothing_is_registered_until_the_user_chooses_a_key() {
        assert!(Hotkeys::default().active().is_empty());
    }

    #[test]
    fn json_keeps_disabled_keys() {
        let mut h = Hotkeys::default();
        h.assign(HotkeyAction::Mute, keys("Ctrl+Alt+M")).unwrap();
        h.assign(HotkeyAction::Window, keys("F9")).unwrap();
        h.window.enabled = false;
        let json = serde_json::to_string(&h).unwrap();
        assert!(json.contains(r#""keys":"Ctrl+Alt+M""#), "{json}");
        let back: Hotkeys = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h);
        assert_eq!(back.active(), [(HotkeyAction::Mute, keys("Ctrl+Alt+M"))]);
        assert!(serde_json::from_str::<Hotkeys>(r#"{"mute":{"keys":"Ctrl+?"}}"#).is_err());
    }

    #[test]
    fn same_keys_cannot_serve_two_actions() {
        let mut h = Hotkeys::default();
        h.assign(HotkeyAction::Mute, keys("Ctrl+Alt+M")).unwrap();
        // Đặt lại chính nó thì được; chức năng khác thì không, kể cả khi phím đang tắt.
        h.assign(HotkeyAction::Mute, keys("Ctrl+Alt+M")).unwrap();
        h.mute.enabled = false;
        let e = h
            .assign(HotkeyAction::Bypass, keys("Ctrl+Alt+M"))
            .unwrap_err();
        assert!(e.as_str().contains("Mute"), "{e}");
        assert_eq!(h.bypass, Binding::default());
        h.clear(HotkeyAction::Mute);
        h.assign(HotkeyAction::Bypass, keys("Ctrl+Alt+M")).unwrap();
    }

    #[test]
    fn overlapping_keys_cannot_serve_two_actions() {
        for (held, wanted) in [
            ("Ctrl+U+I", "Ctrl+U"),
            ("Ctrl+U+I", "Ctrl+I"),
            ("Ctrl+U+I", "Ctrl+I+U"),
            ("Ctrl+U+I", "Ctrl+U+I"),
            ("Ctrl+U", "Ctrl+U+I"),
            ("Ctrl+I", "Ctrl+U+I"),
        ] {
            let mut h = Hotkeys::default();
            h.assign(HotkeyAction::Mute, keys(held)).unwrap();
            let e = h.assign(HotkeyAction::Window, keys(wanted)).unwrap_err();
            for lang in [Lang::Vi, Lang::En] {
                assert!(e.get(lang).contains("Mute"), "{e}");
                assert!(e.get(lang).contains(wanted), "{e}");
            }
            assert_eq!(h.window, Binding::default());
            // Chính chức năng đó thì đổi thoải mái.
            h.assign(HotkeyAction::Mute, keys(wanted)).unwrap();
        }
        // Phím bổ trợ phải khớp chính xác nên các tổ hợp này không bao giờ chạy cùng lúc.
        for other in ["Ctrl+Alt+U+I", "Ctrl+Shift+U", "Alt+I", "Ctrl+U+O"] {
            assert!(!keys("Ctrl+U+I").conflicts(keys(other)), "{other}");
        }
    }

    /// Giả Windows: một số phím đã bị ứng dụng khác giữ.
    #[derive(Default)]
    struct Fake {
        taken: Vec<Hotkey>,
        held: Vec<(i32, Hotkey)>,
        hook: Option<Vec<(HotkeyAction, Hotkey)>>,
        hook_broken: bool,
    }

    impl Registrar for Fake {
        fn register(&mut self, id: i32, hotkey: Hotkey) -> Result<(), Text> {
            if self.taken.contains(&hotkey) || self.held.iter().any(|(_, h)| *h == hotkey) {
                return Err(Text::raw("ứng dụng khác đang dùng"));
            }
            self.held.push((id, hotkey));
            Ok(())
        }
        fn unregister(&mut self, id: i32) {
            self.held.retain(|(held, _)| *held != id);
        }
        fn watch(&mut self, chords: &[(HotkeyAction, Hotkey)]) -> Result<(), Text> {
            self.hook = None;
            if chords.is_empty() {
                return Ok(());
            }
            if self.hook_broken {
                return Err(Text::raw("không cài được hook"));
            }
            self.hook = Some(chords.to_vec());
            Ok(())
        }
    }

    #[test]
    fn keyboard_is_watched_only_while_a_two_key_hotkey_is_on() {
        let mut windows = Fake::default();
        let mut registered = Registered::default();
        let mut h = Hotkeys::default();
        h.assign(HotkeyAction::Bypass, keys("F10")).unwrap();
        assert!(registered.apply(&h.active(), &mut windows).is_empty());
        assert!(windows.hook.is_none());

        let chord = (HotkeyAction::Mute, keys("Ctrl+U+I"));
        h.assign(chord.0, chord.1).unwrap();
        assert!(registered.apply(&h.active(), &mut windows).is_empty());
        assert_eq!(windows.hook, Some(vec![chord]));
        assert_eq!(windows.held.len(), 1, "F10 vẫn nhờ Windows");
        assert_eq!(registered.action(chord.0.id()), Some(chord.0));

        // Tắt, đổi thành một phím, hoặc xóa đều gỡ hook.
        let changes: [fn(&mut Hotkeys); 3] = [
            |h| h.mute.enabled = false,
            |h| h.assign(HotkeyAction::Mute, keys("Ctrl+U")).unwrap(),
            |h| h.clear(HotkeyAction::Mute),
        ];
        for change in changes {
            let mut changed = h;
            change(&mut changed);
            assert!(registered.apply(&changed.active(), &mut windows).is_empty());
            assert!(windows.hook.is_none());
            registered.apply(&h.active(), &mut windows);
            assert!(windows.hook.is_some());
        }
        registered.apply(&[], &mut windows);
        assert!(windows.hook.is_none() && windows.held.is_empty());
        assert_eq!(registered.action(chord.0.id()), None);
    }

    #[test]
    fn broken_hook_is_reported_and_single_keys_still_work() {
        let mut windows = Fake {
            hook_broken: true,
            ..Default::default()
        };
        let mut registered = Registered::default();
        let mut h = Hotkeys::default();
        h.assign(HotkeyAction::Mute, keys("Ctrl+U+I")).unwrap();
        h.assign(HotkeyAction::Bypass, keys("F10")).unwrap();
        let failed = registered.apply(&h.active(), &mut windows);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, HotkeyAction::Mute);
        assert_eq!(registered.action(HotkeyAction::Mute.id()), None);
        let bypass = HotkeyAction::Bypass;
        assert_eq!(registered.action(bypass.id()), Some(bypass));
    }

    /// Cấu hình sửa tay có thể chứa hai tổ hợp chồng nhau.
    #[test]
    fn overlap_in_a_hand_edited_file_keeps_only_the_first() {
        let mut windows = Fake::default();
        let wanted = [
            (HotkeyAction::Mute, keys("Ctrl+U")),
            (HotkeyAction::Window, keys("Ctrl+U+I")),
        ];
        let failed = Registered::default().apply(&wanted, &mut windows);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, HotkeyAction::Window);
        assert!(windows.hook.is_none());
    }

    #[test]
    fn conflict_is_reported_and_other_keys_still_work() {
        let mut windows = Fake {
            taken: vec![keys("F9")],
            ..Default::default()
        };
        let mut registered = Registered::default();
        let mut h = Hotkeys::default();
        h.assign(HotkeyAction::Mute, keys("F9")).unwrap();
        h.assign(HotkeyAction::Bypass, keys("F10")).unwrap();
        let failed = registered.apply(&h.active(), &mut windows);
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, HotkeyAction::Mute);
        assert_eq!(windows.held.len(), 1);
        let id = windows.held[0].0;
        assert_eq!(registered.action(id), Some(HotkeyAction::Bypass));

        // Đổi phím rồi tắt hết: không còn giữ phím nào.
        h.assign(HotkeyAction::Mute, keys("F8")).unwrap();
        assert!(registered.apply(&h.active(), &mut windows).is_empty());
        assert_eq!(windows.held.len(), 2);
        h.mute.enabled = false;
        h.clear(HotkeyAction::Bypass);
        assert!(registered.apply(&h.active(), &mut windows).is_empty());
        assert!(windows.held.is_empty());
        assert_eq!(registered.action(id), None);
    }
}
