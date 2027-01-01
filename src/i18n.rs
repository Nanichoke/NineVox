//! Tiếng Việt và tiếng Anh của mọi chuỗi mà người dùng nhìn thấy.
//!
//! Hai bản dịch luôn viết cạnh nhau ngay tại chỗ dùng, nên thiếu một bên là không biên dịch được:
//!
//! * `t!("Thiết bị", "Devices")`: chuỗi tĩnh theo ngôn ngữ đang dùng.
//! * `tf!("{n} mẫu", "{n} samples")`: như `format!`.
//! * `text!("Lỗi {e}", "Error {e}")`: giữ cả hai bản, cho lỗi và thông báo còn hiện sau khi được tạo.
//!
//! Ngôn ngữ đang dùng thuộc về từng luồng. Luồng giao diện và luồng tray đặt theo lựa chọn của người
//! dùng; mọi luồng khác giữ tiếng Việt, cũng là ngôn ngữ của log.

use std::cell::Cell;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Vi,
    En,
}

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::Vi) };
}

pub fn lang() -> Lang {
    CURRENT.get()
}

/// Đặt ngôn ngữ cho luồng đang gọi.
pub fn set_lang(lang: Lang) {
    CURRENT.set(lang);
}

fn with_lang<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    let before = CURRENT.replace(lang);
    let result = f();
    CURRENT.set(before);
    result
}

#[macro_export]
macro_rules! t {
    ($vi:literal, $en:literal $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::Vi => $vi,
            $crate::i18n::Lang::En => $en,
        }
    };
}

#[macro_export]
macro_rules! tf {
    ($vi:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::Vi => format!($vi $(, $arg)*),
            $crate::i18n::Lang::En => format!($en $(, $arg)*),
        }
    };
}

#[macro_export]
macro_rules! text {
    ($vi:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        $crate::i18n::Text::of(|| $crate::tf!($vi, $en $(, $arg)*))
    };
}

pub use crate::{t, text, tf};

/// Một câu bằng cả hai ngôn ngữ; hiện ra theo ngôn ngữ của luồng đang đọc.
///
/// Cố ý không có `From<String>`: chuỗi chỉ có một ngôn ngữ phải ghi rõ là `Text::raw`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text {
    vi: String,
    en: String,
}

impl Text {
    /// Chạy `f` một lần cho mỗi ngôn ngữ. `Text`, `t!` và các hàm `label()` dùng bên trong đều tự
    /// ra đúng ngôn ngữ của lần đó.
    pub fn of(f: impl Fn() -> String) -> Self {
        Self {
            vi: with_lang(Lang::Vi, &f),
            en: with_lang(Lang::En, &f),
        }
    }

    /// Dữ liệu không dịch: thông báo của Windows, tên thiết bị.
    pub fn raw(text: impl Into<String>) -> Self {
        let vi = text.into();
        let en = vi.clone();
        Self { vi, en }
    }

    pub fn as_str(&self) -> &str {
        self.get(lang())
    }

    pub fn get(&self, lang: Lang) -> &str {
        match lang {
            Lang::Vi => &self.vi,
            Lang::En => &self.en,
        }
    }

    /// Log luôn bằng tiếng Việt, để đối chiếu được giữa các lần chạy và các bản.
    pub fn for_log(&self) -> &str {
        self.get(Lang::Vi)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<Text> for String {
    fn from(text: Text) -> Self {
        text.to_string()
    }
}

/// Có chữ cái chỉ tiếng Việt mới dùng. Để test tìm câu còn sót trong giao diện tiếng Anh.
#[cfg(test)]
pub fn looks_vietnamese(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, '\u{c0}'..='\u{1b0}' | '\u{1ea0}'..='\u{1ef9}') && !matches!(c, '×' | '÷')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_follows_the_current_language_even_when_nested() {
        let hint = text!("bị rút", "was unplugged");
        let outer = text!(
            "Micro {hint}: {:.1} ms",
            "The microphone {hint}: {:.1} ms",
            2.5
        );
        assert_eq!(outer.as_str(), "Micro bị rút: 2.5 ms");
        set_lang(Lang::En);
        assert_eq!(outer.to_string(), "The microphone was unplugged: 2.5 ms");
        assert_eq!(outer.for_log(), "Micro bị rút: 2.5 ms");
        assert_eq!(lang(), Lang::En, "dựng Text không đổi ngôn ngữ đang dùng");
        assert_eq!(t!("Tối", "Dark"), "Dark");
    }

    #[test]
    fn other_threads_keep_the_log_language() {
        set_lang(Lang::En);
        let other = std::thread::spawn(lang).join().unwrap();
        assert_eq!((lang(), other), (Lang::En, Lang::Vi));
    }

    /// Chuỗi đầu tiên trong `code` và phần còn lại sau nó.
    fn literal(code: &str) -> Option<(&str, &str)> {
        let code = code.trim_start().strip_prefix('"')?;
        let mut escaped = false;
        let end = code.find(|c| {
            let done = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            done
        })?;
        Some((&code[..end], &code[end + 1..]))
    }

    /// Quét mã nguồn: mọi cặp dịch đều có phần tiếng Anh thật, không sót chữ Việt hay thiếu số liệu.
    #[test]
    fn every_translation_has_both_languages() {
        let mut dirs = vec![std::path::PathBuf::from("src")];
        let mut pairs = 0;
        while let Some(dir) = dirs.pop() {
            for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path.ends_with("i18n.rs") {
                    continue;
                }
                let code = std::fs::read_to_string(&path).unwrap();
                for call in ["t!(", "tf!(", "text!("] {
                    for (at, _) in code.match_indices(call) {
                        let before = code[..at].chars().next_back();
                        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                            continue;
                        }
                        let rest = &code[at + call.len()..];
                        let what = format!("{}: {:.60}", path.display(), rest.trim_start());
                        let (vi, rest) = literal(rest).expect(&what);
                        let rest = rest.trim_start().strip_prefix(',').expect(&what);
                        let (en, _) = literal(rest).expect(&what);
                        assert!(!vi.is_empty() && !en.is_empty(), "{what}");
                        assert!(!looks_vietnamese(en), "{what}: {en}");
                        let blanks = |text: &str| text.matches('{').count();
                        assert_eq!(blanks(vi), blanks(en), "{what}");
                        pairs += 1;
                    }
                }
            }
        }
        assert!(pairs > 300, "chỉ thấy {pairs} cặp");
    }

    #[test]
    fn vietnamese_detector() {
        assert!(looks_vietnamese("đã dừng") && looks_vietnamese("Tối"));
        assert!(!looks_vietnamese("A · Original … ~56 ms ● • ±6 dB × “ok”"));
    }
}
