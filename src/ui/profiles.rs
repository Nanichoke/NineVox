//! Trang Profile.

use eframe::egui::{Align, Frame, Label, Layout, Margin, Stroke, Ui};

use super::icons::Icon;
use super::overview::eq_summary;
use super::theme::pal;
use super::widgets::{Look, badge, button, card, hint, icon_button, small, strong};
use super::{Dialog, FileJob, NineVoxApp};
use crate::i18n::{t, text, tf};
use crate::platform::dialog::file_name;
use crate::profile::{self, Profile, ProfileList, ProfileSettings};
use crate::session::ProfileState;

fn describe(s: &ProfileSettings) -> String {
    let denoise = if s.dsp.denoise.enabled {
        format!("{:.0} %", s.dsp.denoise.amount)
    } else {
        t!("tắt", "off").into()
    };
    let voice = if s.dsp.voice.is_on() {
        format!("{} · ", s.dsp.voice.kind().label())
    } else {
        String::new()
    };
    tf!(
        "{voice}Khử noise {denoise} · EQ {} · Độ trễ {}",
        "{voice}Noise reduction {denoise} · EQ {} · Latency {}",
        eq_summary(&s.dsp.eq),
        s.latency_mode.label()
    )
}

enum Command {
    Apply(u32),
    Duplicate(u32),
    Export(Profile),
    Open(Dialog),
}

impl NineVoxApp {
    pub(super) fn profile_page(&mut self, ui: &mut Ui) {
        self.current_card(ui);
        card(
            ui,
            Icon::Profile,
            t!("Tất cả profile", "All profiles"),
            |ui| {
                let mut command = None;
                if self.session.config.profiles.is_empty() {
                    hint(ui, t!("Chưa có profile nào.", "No profiles yet."));
                }
                for profile in &self.session.config.profiles {
                    let active = self.session.config.active_profile == Some(profile.id);
                    if let Some(c) = row(ui, profile, active) {
                        command = Some(c);
                    }
                }
                if let Some(command) = command {
                    self.run_profile_command(ui, command);
                }
                ui.horizontal_wrapped(|ui| {
                    if button(
                        ui,
                        Look::Normal,
                        Icon::Import,
                        t!("Nhập từ file…", "Import from file…"),
                    )
                    .clicked()
                    {
                        let ctx = ui.ctx().clone();
                        self.open_file_dialog(&ctx, None, FileJob::Import);
                    }
                    let again = t!("Thêm lại profile khởi đầu", "Add back starter profiles");
                    if button(ui, Look::Quiet, Icon::Reset, again).clicked() {
                        let added = self.session.restore_starters();
                        let text = if added == 0 {
                            text!(
                                "Cả bốn profile khởi đầu đều đang có.",
                                "All four starter profiles are already there."
                            )
                        } else {
                            text!("Đã thêm {added} profile.", "Profiles added: {added}.")
                        };
                        self.toast(text, false);
                    }
                });
            },
        );
        let title = t!("Profile lưu những gì", "What a profile saves");
        card(ui, Icon::Eye, title, |ui| {
            hint(
                ui,
                t!(
                    "Có: Input/Output gain, khử noise, giảm ù, gate, đổi giọng (cả bật hay tắt), EQ, compressor, \
                 limiter, mức độ trễ và buffer. Profile dùng giọng AI còn nhớ đang dùng model nào trong thư viện. Không có: thiết bị, engine AI, file model, Mute và A/B. Nhờ vậy đổi profile giữa cuộc gọi không \
                 bao giờ đổi micro hay tự mở mic.",
                    "Saved: input/output gain, noise reduction, rumble reduction, gate, voice changer (including \
                 on or off), EQ, compressor, limiter, latency mode, and buffer. A profile that uses the AI voice also remembers which library model it uses. Not saved: devices, the AI engine, model files, Mute, and A/B. Switching \
                 profiles during a call never changes your microphone or unmutes it."
                ),
            );
            hint(
                ui,
                t!(
                    "Game, Họp, Stream là điểm khởi đầu để bạn chỉnh tiếp; NineVox không tự chuyển theo \
                 ứng dụng đang mở.",
                    "Game, Meeting, and Stream are starting points for your own settings. NineVox does \
                 not switch profiles based on which app is open."
                ),
            );
            hint(
                ui,
                t!(
                    "Soundtest bàn phím tắt khử noise, giảm ù, gate, EQ và compressor để thu tiếng phím trung thực. \
                 Không hợp cho cuộc gọi: người nghe sẽ nghe cả tiếng nền.",
                    "Keyboard Sound Test turns off noise reduction, rumble reduction, the gate, EQ, and the compressor \
                 to record keys as they really sound. It is not meant for calls: people would hear all the \
                 background noise."
                ),
            );
        });
    }

    fn current_card(&mut self, ui: &mut Ui) {
        card(ui, Icon::Save, t!("Đang dùng", "In use"), |ui| {
            let p = pal(ui.ctx());
            let (title, note, modified) = match self.session.profile_state() {
                ProfileState::None => (
                    t!("Chưa lưu thành profile", "Not saved as a profile").to_owned(),
                    t!(
                        "Thông số vẫn tự lưu, nhưng chưa có tên để chọn lại.",
                        "Your settings are still saved automatically, but have no name to pick later."
                    ),
                    None,
                ),
                ProfileState::Saved(p) => {
                    let note = t!("Giống hệt bản đã lưu.", "Same as the saved version.");
                    (p.name.clone(), note, None)
                }
                ProfileState::Modified(p) => (
                    p.name.clone(),
                    t!(
                        "Bạn đã chỉnh khác bản đã lưu. Thay đổi vẫn tự lưu khi đóng app, nhưng profile \
                     giữ nguyên cho tới khi bạn bấm Lưu vào profile.",
                        "You have changed settings since saving. The changes are kept when you close the \
                     app, but the profile stays as it was until you press Save to profile."
                    ),
                    Some(p.id),
                ),
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(strong(title, 16.0));
                if modified.is_some() {
                    badge(ui, t!("Đã sửa, chưa lưu", "Edited, not saved"), p.warn);
                }
            });
            hint(ui, describe(&self.session.config.profile_settings()));
            hint(ui, note);
            ui.horizontal_wrapped(|ui| {
                if let Some(id) = modified {
                    let save = t!("Lưu vào profile", "Save to profile");
                    if button(ui, Look::Primary, Icon::Save, save).clicked() {
                        self.session.save_to_active();
                        let text = text!(
                            "Đã lưu vào profile. Ctrl+Z để quay lại.",
                            "Saved to the profile. Ctrl+Z to undo."
                        );
                        self.toast(text, false);
                    }
                    let revert = t!("Về bản đã lưu", "Revert to saved");
                    if button(ui, Look::Normal, Icon::Undo, revert).clicked() {
                        self.session.apply_profile(id);
                    }
                }
                let new = t!("Lưu thành profile mới…", "Save as new profile…");
                if button(ui, Look::Normal, Icon::Plus, new).clicked() {
                    self.dialog = Some(Dialog::NewProfile {
                        name: String::new(),
                    });
                }
            });
        });
    }

    fn run_profile_command(&mut self, ui: &Ui, command: Command) {
        match command {
            Command::Apply(id) => {
                if let Some(name) = self.session.apply_profile(id) {
                    self.profile_applied(&name);
                }
            }
            Command::Duplicate(id) => {
                self.session.config.profiles.duplicate(id);
            }
            Command::Export(profile) => {
                let json = profile::export(&profile);
                let name = file_name(&profile.name);
                self.open_file_dialog(ui.ctx(), Some(name), FileJob::Export { json });
            }
            Command::Open(dialog) => self.dialog = Some(dialog),
        }
    }
}

fn row(ui: &mut Ui, profile: &Profile, active: bool) -> Option<Command> {
    let p = pal(ui.ctx());
    let mut command = None;
    let line = if active {
        Stroke::new(1.5, p.mark)
    } else {
        Stroke::new(1.0, p.line)
    };
    Frame::new()
        .fill(p.sunken)
        .stroke(line)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (icon, tip, make) in [
                        (Icon::Trash, t!("Xóa", "Delete"), 0),
                        (
                            Icon::Export,
                            t!("Xuất ra file JSON", "Export to a JSON file"),
                            1,
                        ),
                        (Icon::Copy, t!("Nhân bản", "Duplicate"), 2),
                        (Icon::Edit, t!("Đổi tên", "Rename"), 3),
                    ] {
                        if icon_button(ui, Look::Quiet, icon, tip).clicked() {
                            let id = profile.id;
                            command = Some(match make {
                                0 => Command::Open(Dialog::Delete { id }),
                                1 => Command::Export(profile.clone()),
                                2 => Command::Duplicate(id),
                                _ => Command::Open(Dialog::Rename {
                                    id,
                                    name: profile.name.clone(),
                                }),
                            });
                        }
                    }
                    let (look, text) = if active {
                        (Look::Quiet, t!("Áp dụng lại", "Reapply"))
                    } else {
                        (Look::Primary, t!("Áp dụng", "Apply"))
                    };
                    if button(ui, look, None, text).clicked() {
                        command = Some(Command::Apply(profile.id));
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.add(Label::new(strong(&profile.name, 14.5)).truncate())
                            .on_hover_text(&profile.name);
                        let text = describe(&profile.settings);
                        ui.add(Label::new(small(&text).color(p.weak)).truncate())
                            .on_hover_text(&text);
                    });
                });
            });
        });
    command
}
