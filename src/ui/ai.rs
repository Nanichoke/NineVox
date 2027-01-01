//! Giọng nữ AI (thử nghiệm) trên trang Đổi giọng: trạng thái, engine, giọng và số đo. Danh sách model ở `super::library`.

use std::path::Path;

use eframe::egui::{self, Color32, Ui};

use super::icons::Icon;
use super::theme::{Palette, pal};
use super::widgets::{Look, badge, button, card, card_with, fact, hint, segmented, slider, small};
use super::{FileJob, NineVoxApp, library};
use crate::ai::engine::Info;
use crate::ai::host::{AiState, AiView, Survey};
use crate::ai::{EngineChoice, Problem, ipc};
use crate::audio::stats::{FrameTime, SAMPLE_RATE};
use crate::dsp::FRAME;
use crate::dsp::settings::{AiVoice, VoiceKind, VoiceMode, range};
use crate::i18n::{t, tf};
use crate::session::Session;

type Rows = Vec<(&'static str, String)>;

/// Độ trễ do chính NineVox đặt để chờ sidecar, ms.
pub fn wait_ms() -> f32 {
    (ipc::LEAD as usize * FRAME) as f32 * 1000.0 / SAMPLE_RATE as f32
}

pub fn not_connected() -> &'static str {
    t!("AI engine chưa kết nối", "AI engine not connected")
}

/// Tên engine để hiện ra. Chỉ Beatrice thật mới được gọi bằng tên của nó.
fn engine_name(info: &Info) -> String {
    if info.real {
        info.name.clone()
    } else {
        format!("{} ({})", not_connected(), info.name)
    }
}

/// Màu của nhãn trạng thái.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Good,
    Warn,
    Bad,
}

impl Mood {
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Idle => p.weak,
            Self::Good => p.good,
            Self::Warn => p.warn,
            Self::Bad => p.error,
        }
    }
}

/// Một dòng cảnh báo, tự xuống dòng.
pub fn warn(ui: &mut Ui, text: &str) {
    let color = pal(ui.ctx()).warn;
    ui.add(egui::Label::new(small(text).color(color)).wrap());
}

/// Nhãn trạng thái của giọng AI.
pub fn state(session: &Session, view: &AiView) -> (&'static str, Mood) {
    use Mood::{Bad, Good, Idle, Warn};
    let missing = view.survey.problem(session.config.ai.engine);
    let real = view.info.as_ref().is_none_or(|info| info.real);
    let voice = &session.config.dsp.voice.ai;
    let lacking = |problem: Problem| {
        if problem.is_choice() {
            (t!("chưa cấu hình", "not set up"), Warn)
        } else {
            (t!("thiếu hoặc hỏng file", "files missing or broken"), Bad)
        }
    };
    if let Some(problem) = missing.filter(|_| !matches!(view.state, AiState::Failed(_))) {
        return lacking(problem);
    }
    match view.state {
        AiState::Failed(_) => (t!("lỗi, đã dừng thử", "error, stopped trying"), Bad),
        AiState::NotConfigured(p) => lacking(p),
        AiState::Fallback(_) if voice.dsp_fallback => {
            (t!("dự phòng: giọng DSP", "fallback: DSP voice"), Warn)
        }
        AiState::Fallback(_) => (t!("dự phòng: giọng của bạn", "fallback: your voice"), Warn),
        AiState::Loading => (t!("đang nạp", "loading"), Warn),
        AiState::Ready if !real => (not_connected(), Warn),
        AiState::Ready if session.ai_is_heard() => (t!("đang chạy", "running"), Good),
        AiState::Ready => (t!("sẵn sàng", "ready"), Good),
        AiState::Off if voice.enabled => (t!("chờ Start", "waiting for Start"), Idle),
        AiState::Off => (t!("đủ file, đang tắt", "files found, off"), Idle),
    }
}

/// Vì sao giọng AI không chạy, nếu có gì cần nói.
pub fn problem(session: &Session, view: &AiView) -> Option<Problem> {
    match view.state {
        AiState::NotConfigured(p) | AiState::Fallback(p) | AiState::Failed(p) => Some(p),
        _ => view.survey.problem(session.config.ai.engine),
    }
}

pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// Số đo của giọng AI, cho trang Đổi giọng và trang Chẩn đoán. Không có đường dẫn.
pub fn rows(session: &Session) -> Rows {
    let view = session.ai_view();
    let mut rows = vec![(
        t!("Trạng thái", "Status"),
        state(session, &view).0.to_owned(),
    )];
    if let Some(problem) = problem(session, &view) {
        rows.push((t!("Lý do", "Reason"), problem.text().to_string()));
    }
    let Some(info) = &view.info else {
        return rows;
    };
    let ms = |samples: u32| samples as f32 * 1000.0 / SAMPLE_RATE as f32;
    let source = if info.latency_reported {
        t!("engine tự báo", "reported by the engine")
    } else {
        t!(
            "theo tài liệu, chưa đo",
            "from its documentation, not measured"
        )
    };
    rows.push(("Engine", engine_name(info)));
    rows.push((
        t!("Trễ thêm (ước tính)", "Added latency (estimate)"),
        tf!(
            "{:.0} ms = chờ sidecar {:.0} (NineVox đặt) + engine {:.1} ({source})",
            "{:.0} ms = waiting for the sidecar {:.0} (set by NineVox) + engine {:.1} ({source})",
            wait_ms() + ms(info.latency),
            wait_ms(),
            ms(info.latency)
        ),
    ));
    let controls = session.controls();
    if let Some(timing) = controls.ai.channel().map(|c| c.timing()) {
        let spread = |t: FrameTime| {
            let [a, b, c, d] = [t.p50, t.p95, t.p99, t.max].map(|us| us / 1000.0);
            format!("p50 {a:.2} · p95 {b:.2} · p99 {c:.2} · max {d:.2} ms")
        };
        rows.push((
            t!(
                "Engine mỗi khung 10 ms (đo)",
                "Engine per 10 ms frame (measured)"
            ),
            spread(timing.work.get()),
        ));
        rows.push((
            t!(
                "Đi và về sidecar (đo)",
                "Round trip to the sidecar (measured)"
            ),
            spread(timing.round_trip.get()),
        ));
    }
    let [sent, late, gaps, fallbacks] = controls.ai.counters();
    rows.push((
        t!("Khung tiếng", "Audio frames"),
        tf!(
            "gửi {sent}, trễ hẹn {late}, hụt tiếng {gaps}, chuyển fallback {fallbacks} lần",
            "sent {sent}, late {late}, gaps {gaps}, switched to fallback {fallbacks} times"
        ),
    ));
    rows.push((
        t!("Sidecar (đo)", "Sidecar (measured)"),
        tf!(
            "CPU {:.0} % của một nhân, RAM {:.0} MB, hỏng {} lần",
            "CPU {:.0} % of one core, RAM {:.0} MB, failed {} times",
            view.usage.cpu_percent,
            view.usage.working_set_mb,
            view.failures
        ),
    ));
    rows
}

/// Một thư mục người dùng chọn: tên, nút chọn, và kết quả kiểm tra. Đường dẫn đủ chỉ hiện khi rê chuột, để ảnh chụp
/// màn hình không lộ tên người dùng.
fn folder(ui: &mut Ui, label: &str, dir: &str, found: Result<String, Problem>) -> bool {
    ui.label(label);
    let mut choose = false;
    ui.horizontal_wrapped(|ui| {
        choose = button(ui, Look::Normal, Icon::Folder, t!("Chọn…", "Choose…")).clicked();
        let name = Path::new(dir).file_name().map(|n| n.to_string_lossy());
        let text = name.map_or_else(|| t!("chưa chọn", "not chosen").into(), String::from);
        let text = ui.add(egui::Label::new(text).wrap());
        if !dir.is_empty() {
            text.on_hover_text(dir);
        }
    });
    match found {
        Ok(text) => hint(ui, text),
        Err(problem) => warn(ui, problem.text().as_str()),
    }
    choose
}

impl NineVoxApp {
    /// Trạng thái và engine. Model nằm ở thẻ Thư viện giọng.
    pub(super) fn ai_engine_card(&mut self, ui: &mut Ui) {
        let view = self.session.ai_view();
        let p = pal(ui.ctx());
        let (label, mood) = state(&self.session, &view);
        let color = mood.color(&p);
        let mut pick = false;
        card_with(
            ui,
            Icon::Settings,
            t!("Engine giọng AI", "AI voice engine"),
            self,
            |ui, _| {
                badge(ui, label, color);
            },
            |ui, app| {
                // Thiếu engine thì dòng dưới nút chọn đã nói.
                let below = view.survey.plugin.as_ref().err().copied();
                let reason = problem(&app.session, &view).filter(|p| Some(*p) != below);
                if let Some(problem) = reason {
                    warn(ui, problem.text().as_str());
                }
                let engines = [
                    (EngineChoice::Beatrice, "Beatrice VST3"),
                    (
                        EngineChoice::Passthrough,
                        t!("Thử đường truyền", "Connection test"),
                    ),
                ];
                segmented(ui, &mut app.session.config.ai.engine, &engines);
                if app.session.config.ai.engine == EngineChoice::Passthrough {
                    let text = tf!(
                        "{}: chế độ này gửi tiếng của bạn qua sidecar rồi trả lại y nguyên, để đo độ trễ và thử fallback. Giọng không đổi.",
                        "{}: this mode sends your voice through the sidecar and back unchanged, to measure latency and test the fallback. Your voice does not change.",
                        not_connected()
                    );
                    hint(ui, text);
                } else {
                    pick = app.engine_folder_row(ui, &view.survey);
                }
                let stopped = matches!(view.state, AiState::Failed(_));
                let text = if stopped {
                    t!("Thử lại", "Try again")
                } else {
                    t!("Kiểm tra lại", "Check again")
                };
                if button(ui, Look::Normal, Icon::Refresh, text).clicked() {
                    app.session.retry_ai();
                }
                hint(
                    ui,
                    t!(
                        "NineVox không kèm hay tải engine và model. Bạn tự tải từ trang chính thức và đọc điều khoản của họ. Model JVS chỉ dùng cá nhân, phi thương mại.",
                        "NineVox does not include or download an engine or model. Get them from the official site yourself and read their terms. The JVS model is for personal, non-commercial use."
                    ),
                );
            },
        );
        if pick {
            self.open_folder_dialog(ui.ctx(), FileJob::Engine);
        }
    }

    /// Thư mục engine, và các chỗ có thể là nơi mới của nó khi đã mất. Trả về `true` khi người dùng muốn chọn thư mục.
    fn engine_folder_row(&mut self, ui: &mut Ui, survey: &Survey) -> bool {
        let found = survey.plugin.as_ref().map_err(|e| *e).map(|f| {
            let whole = library::engine_bytes(&self.session).filter(|bytes| *bytes != f.bytes);
            match whole {
                Some(whole) => tf!(
                    "Đã thấy file .vst3, {}; cả thư mục {}",
                    "Found the .vst3 file, {}; the whole folder is {}",
                    megabytes(f.bytes),
                    megabytes(whole)
                ),
                None => tf!(
                    "Đã thấy file .vst3, {}",
                    "Found the .vst3 file, {}",
                    megabytes(f.bytes)
                ),
            }
        });
        let label = t!(
            "Thư mục engine (Beatrice VST3)",
            "Engine folder (Beatrice VST3)"
        );
        let choose = folder(ui, label, &self.session.config.ai.engine_dir, found);
        let places = self.session.engine_folder();
        let places = places.map_or(&[][..], |f| &f.candidates);
        if let Some(dir) = library::suggestions(ui, places) {
            self.session.config.ai.engine_dir = dir;
        }
        choose
    }

    /// Giọng, cao độ, formant và tiếng dự phòng.
    pub(super) fn ai_voice_card(&mut self, ui: &mut Ui) {
        let view = self.session.ai_view();
        card(ui, Icon::Voice, VoiceKind::Ai.label(), |ui| {
            let voice = &mut self.session.config.dsp.voice;
            speaker(ui, &mut voice.ai, &view.survey);
            slider(
                ui,
                t!("Cao độ (bán cung)", "Pitch (semitones)"),
                t!(
                    "Nâng cả câu lên bấy nhiêu bán cung. Giọng nam thường cần khoảng 8 tới 15",
                    "Raises your whole voice by this many semitones. Male voices usually need about 8 to 15"
                ),
                &mut voice.ai.pitch,
                range::AI_PITCH,
                "",
                1,
            );
            slider(
                ui,
                "Formant",
                t!(
                    "Cao hơn thì khoang miệng nghe nhỏ lại. Engine nhận từng bậc 0,5",
                    "Higher makes the vocal tract sound smaller. The engine uses steps of 0.5"
                ),
                &mut voice.ai.formant,
                range::AI_FORMANT,
                "",
                1,
            );
            egui::CollapsingHeader::new(t!("Nâng cao", "Advanced"))
                .id_salt("ai-advanced")
                .show(ui, |ui| {
                    slider(
                        ui,
                        t!("Ngữ điệu", "Intonation"),
                        t!(
                            "1 là lên xuống như bạn nói, 0 là đều đều. Khác 1 thì thanh điệu tiếng Việt sẽ sai",
                            "1 follows your own melody, 0 is flat. Anything but 1 distorts Vietnamese tones"
                        ),
                        &mut voice.ai.intonation,
                        range::AI_INTONATION,
                        "",
                        1,
                    );
                    let mut neighbors = f32::from(voice.ai.neighbors);
                    let (low, high) = range::AI_NEIGHBORS.into_inner();
                    slider(
                        ui,
                        "VQ neighbors",
                        t!(
                            "Kéo phát âm về phía giọng của model. 0 là tắt",
                            "Pulls pronunciation toward the model's voice. 0 is off"
                        ),
                        &mut neighbors,
                        f32::from(low)..=f32::from(high),
                        "",
                        0,
                    );
                    voice.ai.neighbors = neighbors.round() as u8;
                });
            hint(
                ui,
                t!(
                    "Giọng 1, cao độ +10 chỉ là điểm khởi đầu, chưa phải mức đã chốt cho giọng của bạn.",
                    "Voice 1 at +10 is only a starting point, not a setting tuned for your voice."
                ),
            );
            ui.label(t!(
                "Khi AI chưa chạy được, gửi",
                "While the AI cannot run, send"
            ));
            let mut fallback = voice.ai.dsp_fallback.then_some(voice.mode);
            let choices = [
                (None, t!("Giọng của bạn", "Your voice")),
                (Some(VoiceMode::Deep), t!("Trầm DSP", "Deep DSP")),
                (Some(VoiceMode::Female), t!("Nữ DSP", "Female DSP")),
            ];
            if segmented(ui, &mut fallback, &choices) {
                voice.ai.dsp_fallback = fallback.is_some();
                voice.mode = fallback.unwrap_or(voice.mode);
            }
        });
    }

    pub(super) fn ai_measure_card(&self, ui: &mut Ui) {
        let title = t!("Độ trễ và tải của AI", "AI latency and load");
        card(ui, Icon::Clock, title, |ui| {
            let rows = rows(&self.session);
            let measured = rows.len() > 2;
            for (name, value) in rows {
                fact(ui, name, value);
            }
            if !measured {
                hint(
                    ui,
                    t!(
                        "Số đo hiện ra khi giọng AI chạy.",
                        "Measurements appear once the AI voice runs."
                    ),
                );
            }
        });
    }

    /// Discord nên đặt thế nào, vì khử ồn của nó hay cắt giọng đã đổi.
    pub(super) fn ai_discord_card(&self, ui: &mut Ui) {
        let title = t!(
            "Đặt Discord cho giọng AI",
            "Set up Discord for the AI voice"
        );
        card(ui, Icon::Chat, title, |ui| {
            hint(
                ui,
                t!(
                    "Trong Discord, mở Cài đặt > Giọng nói & Video, chọn Input Profile là Studio. Không dùng Voice Isolation: nó có thể cắt chữ hoặc làm méo giọng đã đổi. NineVox đã khử noise trước khi đổi giọng.",
                    "In Discord, open Settings > Voice & Video and set Input Profile to Studio. Avoid Voice Isolation: it can cut words or distort the changed voice. NineVox already reduces noise before the voice change."
                ),
            );
            hint(
                ui,
                t!(
                    "Nếu tiếng AI rè hoặc đuối chữ, thử hạ Khử noise xuống 75 % hoặc 50 % rồi nghe lại.",
                    "If the AI voice sounds rough or swallows words, try noise reduction at 75 % or 50 % and listen again."
                ),
            );
        });
    }
}

/// Chọn giọng trong model. Chưa có model thì vẫn giữ số giọng đã chọn.
fn speaker(ui: &mut Ui, voice: &mut AiVoice, survey: &Survey) {
    ui.label(t!("Giọng trong model", "Voice in the model"));
    let voices = survey.model.as_ref().map_or(&[][..], |m| &m.voices);
    let text = |v: &crate::ai::model::Voice| match v.hertz() {
        Some(hz) => format!("{}. {} · ~{hz:.0} Hz", v.index, v.name),
        None => format!("{}. {}", v.index, v.name),
    };
    let current = voices.iter().find(|v| v.index == voice.speaker);
    let shown = current.map_or_else(|| tf!("giọng số {}", "voice {}", voice.speaker), text);
    let width = ui.available_width().min(320.0);
    ui.add_enabled_ui(!voices.is_empty(), |ui| {
        egui::ComboBox::from_id_salt("ai-speaker")
            .width(width)
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for v in voices {
                    ui.selectable_value(&mut voice.speaker, v.index, text(v));
                }
            });
    });
    hint(
        ui,
        t!(
            "Số Hz là cao độ trung bình model ghi cho giọng đó; giọng nữ thường trên khoảng 180 Hz.",
            "The Hz value is the average pitch the model lists for that voice; female voices are usually above about 180 Hz."
        ),
    );
}
