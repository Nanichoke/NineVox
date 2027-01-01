//! Trang Cài đặt.

use eframe::egui::{self, Align, Key, Layout, Sense, Ui, Vec2};

use super::hotkey_capture::{Capture, Step};
use super::icons::{self, Icon};
use super::theme::{self, pal};
use super::widgets::{
    Look, button, card, columns, fact, hint, icon_button, segmented, small, strong, toggle,
};
use super::{NineVoxApp, Page};
use crate::config::{
    AccentChoice, GlassChoice, LanguageChoice, OnClose, ThemeChoice, config_path, logs_dir,
    notices_path,
};
use crate::hotkey::HotkeyAction;
use crate::i18n::{t, text, tf};
use crate::logo::LogoState;
use crate::platform::{sound, system};

const AUTHOR: &str = "Quoc (Nanichoke)";

fn text_width(ui: &Ui, text: &str) -> f32 {
    let galley = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    galley.size().x
}

impl NineVoxApp {
    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        if let Some(error) = self.session.last_error.clone() {
            card(
                ui,
                Icon::Warning,
                t!("Lỗi gần nhất", "Latest error"),
                |ui| {
                    ui.add(egui::Label::new(error.as_str()).wrap());
                    if button(ui, Look::Normal, None, t!("Đã hiểu", "Got it")).clicked() {
                        self.session.last_error = None;
                    }
                },
            );
        }
        columns(ui, 2, 380.0, |cols| {
            let last = cols.len() - 1;
            self.look_card(&mut cols[0]);
            self.window_card(&mut cols[0]);
            self.hotkey_card(&mut cols[last]);
            self.data_card(&mut cols[last]);
        });
        // Xếp dọc khi hẹp, nên Giới thiệu luôn là thẻ cuối.
        columns(ui, 2, 380.0, |cols| {
            let last = cols.len() - 1;
            self.update_card(&mut cols[0]);
            self.about_card(&mut cols[last]);
        });
    }

    fn look_card(&mut self, ui: &mut Ui) {
        card(ui, Icon::Palette, t!("Giao diện", "Appearance"), |ui| {
            let s = &mut self.session.config.app;
            ui.label(t!("Ngôn ngữ", "Language"));
            // Tên ngôn ngữ luôn viết bằng chính nó, để chọn nhầm vẫn tìm được đường về.
            segmented(
                ui,
                &mut s.language,
                &[
                    (LanguageChoice::System, t!("Theo hệ thống", "System")),
                    (LanguageChoice::Vietnamese, "Tiếng Việt"),
                    (LanguageChoice::English, "English"),
                ],
            );
            if s.language == LanguageChoice::System {
                hint(
                    ui,
                    t!(
                        "Windows tiếng Việt thì dùng tiếng Việt, còn lại dùng tiếng Anh.",
                        "Uses Vietnamese when Windows is in Vietnamese, otherwise English."
                    ),
                );
            }
            ui.label("Theme");
            segmented(
                ui,
                &mut s.theme,
                &[
                    (ThemeChoice::System, t!("Theo Windows", "System")),
                    (ThemeChoice::Light, t!("Sáng", "Light")),
                    (ThemeChoice::Dark, t!("Tối", "Dark")),
                ],
            );
            ui.label(t!("Màu", "Color"));
            segmented(
                ui,
                &mut s.accent,
                &AccentChoice::ALL.map(|tone| (tone, tone.label())),
            );
            hint(
                ui,
                t!(
                    "Mỗi màu đổi cả nền, thẻ, viền, chữ và logo, ở cả Sáng và Tối.",
                    "Each color changes backgrounds, cards, borders, text, and the logo, in both Light and Dark."
                ),
            );
            ui.label(t!("Kính mờ", "Glass effect"));
            segmented(
                ui,
                &mut s.glass,
                &[
                    (GlassChoice::Auto, t!("Tự động", "Auto")),
                    (GlassChoice::On, t!("Bật", "On")),
                    (GlassChoice::Off, t!("Tắt", "Off")),
                ],
            );
            let wanted = theme::glass_wanted(GlassChoice::On, &self.look, self.surface_has_alpha);
            hint(
                ui,
                if self.glass {
                    t!(
                        "Kính đang bật. Cửa sổ không được chọn thì Windows tự chuyển sang nền đặc.",
                        "Glass is on. Windows makes the background solid while the window is not active."
                    )
                } else if !wanted {
                    t!(
                        "Máy này không dùng được kính (cần Windows 11 22H2 và card hỗ trợ), nên đang dùng nền đặc.",
                        "Glass is not available here (it needs Windows 11 22H2 and a supported graphics card), so the background is solid."
                    )
                } else {
                    t!(
                        "Đang dùng nền đặc. \"Tự động\" theo mục Transparency effects của Windows.",
                        "The background is solid. \"Auto\" follows Transparency effects in Windows."
                    )
                },
            );
        });
    }

    fn window_card(&mut self, ui: &mut Ui) {
        let safe = self.sound_is_safe();
        let title = t!("Cửa sổ và khởi động", "Window and startup");
        card(ui, Icon::Window, title, |ui| {
            let s = &mut self.session.config.app;
            ui.label(t!(
                "Khi bấm nút đóng (X)",
                "When you press the close button (X)"
            ));
            segmented(
                ui,
                &mut s.on_close,
                &[
                    (OnClose::Ask, t!("Hỏi tôi", "Ask me")),
                    (OnClose::Tray, t!("Thu xuống tray", "Hide to tray")),
                    (OnClose::Exit, t!("Thoát hẳn", "Exit")),
                ],
            );
            toggle(
                ui,
                &mut s.status_sound,
                t!(
                    "Âm báo khi đổi trạng thái bằng phím tắt hoặc tray",
                    "Play a sound when a hotkey or the tray changes the status"
                ),
            );
            if s.status_sound && !safe {
                hint(
                    ui,
                    t!(
                        "Loa mặc định của Windows đang là cáp ảo, nên NineVox không phát âm báo để tiếng không lọt vào mic.",
                        "The default Windows speaker is a virtual cable, so NineVox plays no sound to keep it out of your mic."
                    ),
                );
            } else if s.status_sound {
                ui.horizontal_wrapped(|ui| {
                    if button(ui, Look::Normal, Icon::Play, t!("Nghe thử", "Preview")).clicked() {
                        sound::play(true);
                    }
                    hint(
                        ui,
                        t!(
                            "Phát ra loa mặc định của Windows, không đi vào mic.",
                            "Plays on the default Windows speaker, not into the mic."
                        ),
                    );
                });
            }
            ui.separator();
            let before = self.autostart;
            let label = t!("Khởi động cùng Windows", "Start with Windows");
            toggle(ui, &mut self.autostart.enabled, label);
            ui.add_enabled_ui(self.autostart.enabled, |ui| {
                toggle(
                    ui,
                    &mut self.autostart.to_tray,
                    t!(
                        "Mở thẳng xuống tray, không hiện cửa sổ",
                        "Start in the tray without showing the window"
                    ),
                );
            });
            hint(
                ui,
                t!(
                    "Chỉ áp dụng cho tài khoản Windows này. NineVox mở lên nhưng không tự bấm Start, nên \
                 mic không tự bật.",
                    "Applies only to this Windows account. NineVox opens but does not press Start, so \
                 the mic never turns on by itself."
                ),
            );
            if self.autostart != before
                && let Err(e) = self.autostart.write()
            {
                self.autostart = before;
                self.toast(e, true);
            }
        });
    }

    fn hotkey_card(&mut self, ui: &mut Ui) {
        self.capture_hotkey(ui);
        let title = t!("Phím tắt toàn cục", "Global hotkeys");
        card(ui, Icon::Keyboard, title, |ui| {
            let p = pal(ui.ctx());
            for action in HotkeyAction::ALL {
                let mut binding = *self.session.config.app.hotkeys.get(action);
                let capture = self.capturing.as_ref().filter(|c| c.action == action);
                let capturing = capture.is_some();
                let (look, value) = match (capture, binding.keys) {
                    (Some(capture), _) => {
                        let held = ui.input(|i| i.modifiers);
                        (Look::Primary, capture.prompt(held))
                    }
                    (None, Some(keys)) => (Look::Normal, keys.to_string()),
                    (None, None) => (Look::Quiet, t!("Đặt phím", "Set keys").to_owned()),
                };
                // Lúc đang chờ, nhường chỗ cho các phím đang giữ.
                let set = binding.keys.filter(|_| !capturing);
                let state = if binding.enabled {
                    t!("Đang bật", "On")
                } else {
                    t!("Đang tắt", "Off")
                };
                // Tổ hợp dài thì tên chức năng nằm dòng riêng thay vì bị rút gọn.
                let mut needed = text_width(ui, action.label()) + text_width(ui, &value) + 40.0;
                if set.is_some() {
                    needed += text_width(ui, state) + 80.0;
                }
                let wide = needed > ui.available_width();
                if wide {
                    ui.label(action.label());
                }
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(keys) = set {
                            let tip = tf!("Xóa {keys}", "Clear {keys}");
                            if icon_button(ui, Look::Quiet, Icon::Cross, &tip).clicked() {
                                self.session.config.app.hotkeys.clear(action);
                            }
                            let look = if binding.enabled {
                                Look::Normal
                            } else {
                                Look::Quiet
                            };
                            if button(ui, look, None, state)
                                .on_hover_text(t!(
                                    "Tắt tạm mà vẫn nhớ phím",
                                    "Turn off but keep the keys"
                                ))
                                .clicked()
                            {
                                binding.enabled = !binding.enabled;
                                *self.session.config.app.hotkeys.get_mut(action) = binding;
                            }
                        }
                        let clicked = button(ui, look, None, &value)
                            .on_hover_text(t!(
                                "Bấm, giữ Ctrl/Alt/Shift, nhấn một hoặc hai phím chính rồi thả hết",
                                "Click, hold Ctrl/Alt/Shift, press one or two main keys, then release all"
                            ))
                            .clicked();
                        if clicked {
                            self.capturing = (!capturing).then(|| Capture::new(action));
                        }
                        if !wide {
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                ui.add(egui::Label::new(action.label()).truncate())
                                    .on_hover_text(action.label());
                            });
                        }
                    });
                });
                if capturing {
                    hint(
                        ui,
                        t!(
                            "Giữ Ctrl/Alt/Shift, nhấn một hoặc hai phím chính, rồi thả hết để lưu. Esc để hủy.",
                            "Hold Ctrl/Alt/Shift, press one or two main keys, then release all to save. Esc cancels."
                        ),
                    );
                } else if let Some(keys) = binding
                    .keys
                    .filter(|k| k.second.is_some() && binding.enabled)
                {
                    let mut parts = keys.parts();
                    if let (Some(a), Some(b)) = (parts.next(), parts.next()) {
                        hint(
                            ui,
                            tf!(
                                "Khi phím tắt này bật, NineVox giữ lại cả {a} và {b}: ứng dụng khác không nhận được hai phím đó.",
                                "While this hotkey is on, NineVox also holds back {a} and {b}, so other apps do not receive them."
                            ),
                        );
                    }
                }
                if let Some((_, e)) = self.hotkey_errors.iter().find(|(a, _)| *a == action) {
                    ui.colored_label(
                        p.error,
                        small(tf!("Không đăng ký được: {e}", "Could not register: {e}")),
                    );
                }
            }
            hint(
                ui,
                t!(
                    "Dùng được cả khi cửa sổ đang ẩn. NineVox không chiếm phím nào cho tới khi bạn đặt. \
                 Chữ và số cần đi kèm Ctrl hoặc Alt.",
                    "Hotkeys work even when the window is hidden. NineVox takes no keys until you set \
                 them. Letters and numbers need Ctrl or Alt."
                ),
            );
            if self.shell.is_none() {
                ui.colored_label(
                    p.error,
                    t!(
                        "Không tạo được tray nên phím tắt không hoạt động.",
                        "The tray icon could not be created, so hotkeys do not work."
                    ),
                );
            }
        });
    }

    /// Khi đang chờ đặt phím: chỉ dừng khi lưu được hoặc bấm Esc. Tổ hợp bị từ chối thì chờ tiếp, và
    /// phím đã đặt trước đó chỉ mất khi có tổ hợp mới thay thế.
    fn capture_hotkey(&mut self, ui: &Ui) {
        let Some(mut capture) = self.capturing.take() else {
            return;
        };
        let mut cancelled = false;
        let mut error = None;
        let held = ui.input_mut(|i| {
            let alt_right = i.key_down(Key::AltRight);
            i.events
                .retain(|event| match capture.feed(event, alt_right) {
                    Step::Ignore => true,
                    step => {
                        match step {
                            Step::Cancel => cancelled = true,
                            Step::Refuse(e) => error = Some(e),
                            Step::Ignore | Step::Wait => {}
                        }
                        false
                    }
                });
            i.modifiers
        });
        if cancelled {
            return;
        }
        if let Some(keys) = capture.finish(held) {
            let hotkeys = &mut self.session.config.app.hotkeys;
            match hotkeys.assign(capture.action, keys) {
                Ok(()) => return,
                Err(e) => error = Some(e),
            }
        }
        if let Some(e) = error {
            self.toast(e, true);
        }
        self.capturing = Some(capture);
    }

    fn data_card(&mut self, ui: &mut Ui) {
        let title = t!("Dữ liệu và khôi phục", "Data and recovery");
        card(ui, Icon::Folder, title, |ui| {
            let name = t!("Cấu hình", "Configuration");
            fact(ui, name, config_path().display().to_string());
            fact(ui, "Log", logs_dir().display().to_string());
            hint(
                ui,
                t!(
                    "Mọi thay đổi tự lưu. NineVox giữ vài bản chụp cũ để quay lại khi cần:",
                    "Every change is saved automatically. NineVox keeps a few older snapshots you can return to:"
                ),
            );
            if self.snapshots.is_empty() {
                hint(
                    ui,
                    t!(
                        "Chưa có bản chụp nào. Bản đầu tiên được tạo khi bạn đổi cấu hình.",
                        "No snapshots yet. The first one is made when you change a setting."
                    ),
                );
            }
            let mut restore = None;
            ui.horizontal_wrapped(|ui| {
                for (i, snapshot) in self.snapshots.iter().enumerate() {
                    if button(ui, Look::Normal, Icon::Clock, &snapshot.label())
                        .on_hover_text(t!(
                            "Lấy lại thông số, profile và thiết bị của lúc đó",
                            "Bring back the settings, profiles, and devices from that time"
                        ))
                        .clicked()
                    {
                        restore = Some(i);
                    }
                }
            });
            if let Some(i) = restore {
                let snapshot = self.snapshots[i].clone();
                let result = self.session.restore(&snapshot);
                self.report(result.map(|()| {
                    text!(
                        "Đã khôi phục bản chụp {}.",
                        "Restored the snapshot from {}.",
                        snapshot.label()
                    )
                }));
                self.snapshots = self.session.snapshots();
            }
            ui.horizontal_wrapped(|ui| {
                let open = t!("Mở thư mục log", "Open log folder");
                if button(ui, Look::Normal, Icon::Folder, open).clicked()
                    && let Err(e) = system::open_folder(&logs_dir())
                {
                    self.toast(e, true);
                }
                let title = Page::Diagnostics.title();
                if button(ui, Look::Normal, Icon::Diagnostics, title).clicked() {
                    self.open_page(Page::Diagnostics);
                }
            });
            ui.separator();
            for (name, size) in super::library::size_rows(&self.session) {
                fact(ui, name, size);
            }
            hint(ui, super::library::local_files_note());
            ui.separator();
            hint(
                ui,
                t!(
                    "Tiếng, cài đặt và log của bạn chỉ nằm trên máy này. NineVox chỉ ra mạng để hỏi GitHub có bản mới không, và khi bạn bấm tải.",
                    "Your audio, settings, and logs stay on this PC. NineVox only goes online to ask GitHub for a new version, and when you press Download."
                ),
            );
        });
    }

    /// Thẻ cuối trang. Chưa chọn giấy phép cho mã của NineVox, nên thẻ không nêu tên giấy phép nào.
    fn about_card(&mut self, ui: &mut Ui) {
        card(ui, Icon::Info, t!("Giới thiệu", "About"), |ui| {
            about_ninevox(ui);
            hint(
                ui,
                t!(
                    "VB-CABLE không đi kèm NineVox: bạn tự cài từ trang của VB-Audio.",
                    "VB-CABLE is not included with NineVox. You install it yourself from the VB-Audio website."
                ),
            );
            hint(
                ui,
                t!(
                    "Engine và model giọng AI cũng không đi kèm. Chúng là của bên thứ ba và có điều khoản riêng.",
                    "The AI voice engine and models are not included either. They belong to third parties and have their own terms."
                ),
            );
            let open = t!("Giấy phép bên thứ ba", "Third-party licenses");
            if button(ui, Look::Normal, Icon::Open, open)
                .on_hover_text(t!(
                    "Mở THIRD-PARTY-NOTICES.md: giấy phép của các thư viện có trong NineVox",
                    "Opens THIRD-PARTY-NOTICES.md, the licenses of the libraries inside NineVox"
                ))
                .clicked()
                && let Err(e) = system::open_text_file(&notices_path())
            {
                self.toast(e, true);
            }
        });
    }
}

/// Logo, tên, phiên bản, tác giả và mô tả ngắn.
fn about_ninevox(ui: &mut Ui) {
    let p = pal(ui.ctx());
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
        icons::logo(ui.painter(), rect, LogoState::Running, 1.0, p.logo, p.error);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(strong("NineVox", 22.0));
            ui.label(tf!(
                "Phiên bản {} · Miễn phí, mã nguồn mở",
                "Version {} · Free and open source",
                env!("CARGO_PKG_VERSION")
            ));
            ui.label(tf!("Tác giả: {AUTHOR}", "Author: {AUTHOR}"));
        });
    });
    ui.add(
        egui::Label::new(t!(
            "Làm sạch tiếng mic trước khi gửi tới Discord, OBS hay ứng dụng khác: khử noise, EQ và đổi giọng.",
            "Cleans up your mic before it reaches Discord, OBS, or any other app: noise reduction, EQ, and a voice changer."
        ))
        .wrap(),
    );
}
