//! Thư viện giọng trên trang Đổi giọng: các model đã thêm, tình trạng từng cái, dung lượng, và hộp thoại sửa hay bỏ.
//!
//! Đường dẫn chỉ hiện khi rê chuột, để ảnh chụp màn hình không lộ tên người dùng.

use eframe::egui::{self, Align, Color32, Frame, Key, Label, Layout, Margin, Stroke, Ui};

use super::ai::{megabytes, warn};
use super::icons::Icon;
use super::theme::pal;
use super::widgets::{Look, badge, button, card_with, fact, hint, icon_button, strong};
use super::{Dialog, FileJob, NineVoxApp, cancel_button};
use crate::ai::library::{MAX_NAME, MAX_SOURCE, VoiceModel, unknown_source};
use crate::ai::model::ModelInfo;
use crate::ai::scout::Folder;
use crate::ai::{EngineChoice, Problem};
use crate::dsp::settings::VoiceKind;
use crate::i18n::{t, tf};
use crate::session::Session;

enum Command {
    Recheck,
    Add,
    Use(u32),
    Favorite(u32),
    /// Chọn lại thư mục bằng hộp thoại, hoặc dùng một gợi ý.
    Browse(u32),
    MoveTo(u32, String),
    Open(Dialog),
}

/// Dung lượng thật của cả thư mục; không cộng hết được thì là của các file NineVox đã kiểm tra.
fn model_bytes(folder: &Folder<ModelInfo>) -> Option<u64> {
    let info = folder.found.as_ref().ok()?;
    Some(folder.bytes.unwrap_or(info.bytes))
}

pub fn engine_bytes(session: &Session) -> Option<u64> {
    let folder = session.engine_folder()?;
    let plugin = folder.found.as_ref().ok()?;
    Some(folder.bytes.unwrap_or(plugin.bytes))
}

/// Dung lượng các phần của giọng AI trên máy này. Phần nào không đọc được thì nói là chưa có, không đoán.
pub fn size_rows(session: &Session) -> [(&'static str, String); 3] {
    let known = |bytes: Option<u64>| bytes.map_or_else(|| t!("chưa có", "none").into(), megabytes);
    let models = &session.config.library.models;
    let folders = models.iter().filter_map(|m| session.model_folder(m.id));
    let sizes: Vec<u64> = folders.filter_map(model_bytes).collect();
    let total = sizes.iter().sum();
    let models = match (sizes.len(), models.len()) {
        (0, _) => known(None),
        (read, all) if read == all => {
            tf!("{read} model, {}", "{read} models, {}", megabytes(total))
        }
        (read, all) => tf!(
            "{read}/{all} model đọc được, {}",
            "{read}/{all} models readable, {}",
            megabytes(total)
        ),
    };
    [
        (
            t!("Sidecar AI", "AI sidecar"),
            known(session.ai_view().survey.sidecar),
        ),
        (t!("Engine AI", "AI engine"), known(engine_bytes(session))),
        (t!("Model AI", "AI models"), models),
    ]
}

/// Vì sao các con số trên không nằm trong bản cài của NineVox.
pub fn local_files_note() -> &'static str {
    t!(
        "Engine và model là file thử nghiệm bạn tự tải về máy này, của bên thứ ba và có điều khoản riêng. NineVox chỉ nhớ đường dẫn: không chép, không đóng gói, không phân phối chúng.",
        "The engine and models are test files you downloaded to this PC. They belong to third parties and have their own terms. NineVox only remembers their paths: it does not copy, package, or distribute them."
    )
}

/// Tên ngắn cho một nơi gợi ý: ổ đĩa và thư mục cuối.
fn short_place(dir: &str) -> String {
    const MAX: usize = 28;
    let drive: String = dir.chars().take_while(|c| *c != ':').collect();
    let folder = dir.trim_end_matches('\\').rsplit('\\').next();
    let folder = folder.unwrap_or_default();
    let mut name: String = folder.chars().take(MAX).collect();
    if name.len() < folder.len() {
        name.push('…');
    }
    tf!("Ổ {drive}: {name}", "Drive {drive}: {name}")
}

/// Các nơi có thể là chỗ mới của một thư mục đã mất. Trả về nơi người dùng bấm.
pub fn suggestions(ui: &mut Ui, candidates: &[String]) -> Option<String> {
    if candidates.is_empty() {
        return None;
    }
    hint(
        ui,
        t!(
            "Có thể nó đã chuyển tới một trong các chỗ này. Rê chuột để xem đường dẫn, rồi chọn đúng chỗ:",
            "It may have moved to one of these places. Point at one to see its path, then pick the right one:"
        ),
    );
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        for dir in candidates {
            let place = button(ui, Look::Normal, Icon::Check, &short_place(dir));
            if place.on_hover_text(dir).clicked() {
                picked = Some(dir.clone());
            }
        }
    });
    picked
}

fn status(folder: Option<&Folder<ModelInfo>>, ui: &Ui) -> (&'static str, Color32) {
    let p = pal(ui.ctx());
    match folder.map(|f| &f.found) {
        None => (t!("đang kiểm tra", "checking"), p.weak),
        Some(Ok(_)) => (t!("dùng được", "ready to use"), p.good),
        Some(Err(Problem::ModelFolderMissing)) => (t!("mất thư mục", "folder missing"), p.error),
        Some(Err(_)) => (t!("lỗi file", "file error"), p.error),
    }
}

fn describe(info: &ModelInfo, folder: &Folder<ModelInfo>, title: &str) -> String {
    let own = if info.name == title {
        String::new()
    } else {
        format!("{} · ", info.name)
    };
    tf!(
        "{own}{} · {} giọng · {}",
        "{own}{} · {} voices · {}",
        info.version,
        info.voices.len(),
        megabytes(folder.bytes.unwrap_or(info.bytes))
    )
}

fn row(ui: &mut Ui, session: &Session, model: &VoiceModel) -> Option<Command> {
    let p = pal(ui.ctx());
    let id = model.id;
    let config = &session.config;
    let ai = config.dsp.voice.kind() == VoiceKind::Ai && config.ai.engine == EngineChoice::Beatrice;
    let active = ai && session.config.active_model().is_some_and(|m| m.id == id);
    let folder = session.model_folder(id);
    let title = session.model_title(model);
    let mut command = None;
    let line = if active {
        Stroke::new(1.5, p.mark)
    } else {
        Stroke::new(1.0, p.line)
    };
    let body = |ui: &mut Ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (star, tip) = if model.favorite {
                (Icon::StarFull, t!("Bỏ yêu thích", "Remove from favorites"))
            } else {
                (Icon::Star, t!("Yêu thích", "Add to favorites"))
            };
            if icon_button(ui, Look::Quiet, star, tip).clicked() {
                command = Some(Command::Favorite(id));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (label, color) = status(folder, ui);
                badge(ui, label, color);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.add(Label::new(strong(&title, 14.5)).wrap())
                        .on_hover_text(&model.dir);
                });
            });
        });
        if let Some(folder) = folder {
            match &folder.found {
                Ok(info) => hint(ui, describe(info, folder, &title)),
                Err(problem) => warn(ui, problem.text().as_str()),
            }
        }
        hint(
            ui,
            tf!(
                "Nguồn, giấy phép: {}",
                "Source, license: {}",
                model.source()
            ),
        );
        if let Some(twin) = session.twin_of(id) {
            let twin = session.model_title(twin);
            let text = tf!(
                "Trùng tên và dung lượng với \"{twin}\"; có thể là cùng một model.",
                "Same name and size as \"{twin}\"; it may be the same model."
            );
            warn(ui, &text);
        }
        let candidates = folder.map_or(&[][..], |f| &f.candidates);
        if let Some(dir) = suggestions(ui, candidates) {
            command = Some(Command::MoveTo(id, dir));
        }
        ui.horizontal_wrapped(|ui| {
            if active {
                badge(ui, t!("đang chọn", "selected"), p.accent_text);
            } else if button(ui, Look::Primary, None, t!("Dùng", "Use")).clicked() {
                command = Some(Command::Use(id));
            }
            if folder.is_some_and(|f| f.found.is_err()) {
                let again = t!("Chọn lại thư mục…", "Choose the folder again…");
                if button(ui, Look::Normal, Icon::Folder, again).clicked() {
                    command = Some(Command::Browse(id));
                }
            }
            let edit = t!(
                "Đổi tên và ghi chú nguồn",
                "Rename and edit the source note"
            );
            if icon_button(ui, Look::Quiet, Icon::Edit, edit).clicked() {
                command = Some(Command::Open(Dialog::EditModel {
                    id,
                    name: model.name.clone(),
                    source: model.source.clone(),
                }));
            }
            let remove = t!(
                "Bỏ khỏi thư viện, không xóa file",
                "Remove from the library; files are kept"
            );
            if icon_button(ui, Look::Quiet, Icon::Trash, remove).clicked() {
                command = Some(Command::Open(Dialog::RemoveModel { id }));
            }
        });
    };
    Frame::new()
        .fill(p.sunken)
        .stroke(line)
        .corner_radius(10)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, body);
    command
}

/// Ô sửa tên và ghi chú nguồn. `Some(true)` khi lưu, `Some(false)` khi hủy.
pub fn edit_form(ui: &mut Ui, own: &str, name: &mut String, source: &mut String) -> Option<bool> {
    let mut enter = false;
    let fields = [
        (t!("Tên hiển thị", "Display name"), name, own, MAX_NAME),
        (
            t!("Nguồn, giấy phép", "Source, license"),
            source,
            unknown_source(),
            MAX_SOURCE,
        ),
    ];
    for (label, text, empty, limit) in fields {
        ui.label(label);
        let edit = egui::TextEdit::singleline(text)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 7))
            .char_limit(limit)
            .hint_text(empty);
        enter |= ui.add(edit).lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    }
    hint(
        ui,
        t!(
            "Để trống tên thì dùng tên model tự ghi. Hãy ghi nơi bạn tải model và giấy phép của nó.",
            "Leave the name empty to use the model's own. Note where you got the model and its license."
        ),
    );
    let mut answer = None;
    ui.horizontal(|ui| {
        if button(ui, Look::Primary, None, t!("Lưu", "Save")).clicked() || enter {
            answer = Some(true);
        }
        if cancel_button(ui) {
            answer = Some(false);
        }
    });
    answer
}

impl NineVoxApp {
    pub(super) fn library_card(&mut self, ui: &mut Ui) {
        let session = &self.session;
        let mut command = None;
        let title = t!("Thư viện giọng", "Voice library");
        card_with(
            ui,
            Icon::Folder,
            title,
            &mut command,
            |ui, command| {
                let tip = t!("Kiểm tra lại mọi thư mục", "Check every folder again");
                if icon_button(ui, Look::Quiet, Icon::Refresh, tip).clicked() {
                    *command = Some(Command::Recheck);
                }
            },
            |ui, command| {
                let mut models: Vec<_> = session.config.library.models.iter().collect();
                models.sort_by_key(|m| !m.favorite);
                if models.is_empty() {
                    hint(
                        ui,
                        t!(
                            "Chưa có model nào. Thêm một thư mục model Beatrice 2 bạn đã tự tải và đọc điều khoản.",
                            "No models yet. Add a Beatrice 2 model folder that you downloaded yourself, after reading its terms."
                        ),
                    );
                    let add = t!("Thêm model…", "Add model…");
                    if button(ui, Look::Primary, Icon::Import, add).clicked() {
                        *command = Some(Command::Add);
                    }
                }
                for model in &models {
                    if let Some(c) = row(ui, session, model) {
                        *command = Some(c);
                    }
                }
                let add = t!("Thêm model…", "Add model…");
                if button(ui, Look::Primary, Icon::Import, add).clicked() {
                    *command = Some(Command::Add);
                }
                for (name, size) in size_rows(session) {
                    fact(ui, name, size);
                }
                hint(ui, local_files_note());
            },
        );
        if let Some(command) = command {
            self.run_library_command(ui, command);
        }
    }

    fn run_library_command(&mut self, ui: &Ui, command: Command) {
        match command {
            Command::Recheck => self.session.retry_ai(),
            Command::Add => self.open_folder_dialog(ui.ctx(), FileJob::AddModel),
            Command::Browse(id) => self.open_folder_dialog(ui.ctx(), FileJob::Relink(id)),
            Command::Use(id) => {
                self.session.select_model(id);
                self.session.config.ai.engine = EngineChoice::Beatrice;
                self.session.config.dsp.voice.choose(VoiceKind::Ai);
            }
            Command::Favorite(id) => self.session.toggle_favorite(id),
            Command::MoveTo(id, dir) => {
                let result = self.session.relink_model(id, &dir);
                self.report(result);
            }
            Command::Open(dialog) => self.dialog = Some(dialog),
        }
    }
}
