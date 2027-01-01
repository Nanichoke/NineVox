//! Trang Đổi giọng: giọng trầm và giọng nữ nhanh bằng DSP, giọng nữ AI thử nghiệm (`super::ai`), thư viện giọng
//! (`super::library`).

use eframe::egui::{self, Ui};

use super::ai::warn;
use super::icons::Icon;
use super::monitor::latency_text;
use super::widgets::{card, columns, fact, hint, segmented, slider, toggle};
use super::{NineVoxApp, ai};
use crate::audio::engine::Status;
use crate::audio::stats::SAMPLE_RATE;
use crate::dsp::psola::DELAY;
use crate::dsp::settings::{DeepVoice, FemaleVoice, VoiceKind, VoiceMode, range};
use crate::i18n::{t, tf};
use crate::session::Session;

/// Độ trễ thêm vào khi bật, ms.
fn cost() -> f32 {
    DELAY as f32 * 1000.0 / SAMPLE_RATE as f32
}

/// Một dòng cho trang Tổng quan: đang tắt, hoặc giọng nào và trễ thêm bao nhiêu.
pub fn summary(session: &Session) -> String {
    let voice = &session.config.dsp.voice;
    if !voice.is_on() {
        return t!("tắt", "off").into();
    }
    let name = voice.kind().label();
    if voice.ai.enabled {
        // Độ trễ của AI chỉ biết khi engine đã chạy.
        return match session.ai_brief() {
            None => tf!("đang bật: {name}", "on: {name}"),
            Some(brief) => {
                let ms = session.stats().map_or(0.0, |s| s.latency().ai);
                tf!(
                    "đang bật: {name}, {brief}, trễ thêm {ms:.0} ms",
                    "on: {name}, {brief}, adds {ms:.0} ms"
                )
            }
        };
    }
    tf!(
        "đang bật: {name}, trễ thêm {:.0} ms",
        "on: {name}, adds {:.0} ms",
        cost()
    )
}

impl NineVoxApp {
    pub(super) fn voice_page(&mut self, ui: &mut Ui) {
        responsible_card(ui);
        self.voice_switch(ui);
        columns(ui, 2, 380.0, |cols| {
            let last = cols.len() - 1;
            match self.session.config.dsp.voice.kind() {
                VoiceKind::Dsp(VoiceMode::Deep) => self.deep_card(&mut cols[0]),
                VoiceKind::Dsp(VoiceMode::Female) => self.female_card(&mut cols[0]),
                VoiceKind::Ai => {
                    self.ai_voice_card(&mut cols[0]);
                    self.ai_engine_card(&mut cols[0]);
                }
            }
            self.library_card(&mut cols[last]);
            if self.session.config.dsp.voice.kind() == VoiceKind::Ai {
                self.ai_measure_card(&mut cols[last]);
                self.ai_discord_card(&mut cols[last]);
            }
        });
    }

    /// Công tắc, hướng đổi giọng và độ trễ.
    fn voice_switch(&mut self, ui: &mut Ui) {
        let title = t!("Đổi giọng khi nói", "Live voice changer");
        card(ui, Icon::Voice, title, |ui| {
            let voice = &mut self.session.config.dsp.voice;
            let mut on = voice.is_on();
            let text = t!("Bật đổi giọng", "Enable voice changer");
            if toggle(ui, &mut on, text).changed() {
                voice.set_on(on);
            }
            let kinds = [
                (
                    VoiceKind::Dsp(VoiceMode::Deep),
                    t!("Giọng trầm", "Deep voice"),
                ),
                (
                    VoiceKind::Dsp(VoiceMode::Female),
                    t!("Giọng nữ nhanh (DSP)", "Fast female voice (DSP)"),
                ),
                (VoiceKind::Ai, VoiceKind::Ai.label()),
            ];
            let mut kind = voice.kind();
            if segmented(ui, &mut kind, &kinds) {
                voice.choose(kind);
            }
            self.voice_latency(ui);
            self.voice_note(ui);
        });
    }

    fn voice_latency(&self, ui: &mut Ui) {
        let voice = &self.session.config.dsp.voice;
        let (enabled, is_ai) = (voice.is_on(), voice.kind() == VoiceKind::Ai);
        let running = matches!(self.session.status(), Status::Running { .. });
        let latency = self
            .session
            .stats()
            .filter(|_| running)
            .map(|s| s.latency());
        let added = match latency {
            // Lúc vừa tắt, độ trễ còn đang trượt về 0.
            Some(l) if enabled || l.voice + l.ai > 0.0 => tf!(
                "{:.0} ms đang cộng vào cả A và B",
                "{:.0} ms, now added to both A and B",
                l.voice + l.ai
            ),
            _ if is_ai => tf!(
                "{:.0} ms chờ sidecar, cộng độ trễ của engine",
                "{:.0} ms for the sidecar, plus the engine's own latency",
                ai::wait_ms()
            ),
            None if enabled => tf!(
                "{:.0} ms khi đường tiếng chạy",
                "{:.0} ms once audio is running",
                cost()
            ),
            _ => tf!(
                "0 ms khi tắt, {:.0} ms khi bật",
                "0 ms when off, {:.0} ms when on",
                cost()
            ),
        };
        fact(ui, t!("Đổi giọng thêm", "Voice changer adds"), added);
        let total = latency.map_or_else(
            || t!("bấm Start để đo", "press Start to measure").to_owned(),
            |l| {
                tf!(
                    "~{:.0} ms từ micro tới đầu ra",
                    "~{:.0} ms from microphone to output",
                    l.total()
                )
            },
        );
        fact(ui, t!("Tổng hiện tại", "Current total"), total);
        if let Some(text) = latency_text(&self.session) {
            fact(ui, t!("Tới tai nghe", "To your headphones"), text);
        }
    }

    /// Vì sao người nghe có thể không nghe thấy giọng đã đổi.
    fn voice_note(&self, ui: &mut Ui) {
        let config = &self.session.config;
        let voice = &config.dsp.voice;
        if !voice.is_on() {
            let text = t!(
                "Đang tắt: giọng của bạn không bị đổi. Có thể chọn và chỉnh trước rồi mới bật.",
                "Off: your voice is not changed. You can choose and adjust a voice before turning it on."
            );
            hint(ui, text);
        } else if config.bypass {
            let text = t!(
                "Đang ở A · Gốc: người nghe vẫn nghe giọng gốc. Bấm B · Đã xử lý để gửi giọng đã đổi.",
                "You are on A · Original, so listeners hear your real voice. Press B · Processed to send the changed voice."
            );
            warn(ui, text);
        } else {
            let changed = !config.dsp.voice.ai.enabled || self.ai_note(ui);
            if changed {
                let text = t!(
                    "Discord/OBS và nghe thử đều nhận giọng đã đổi. Khi nghe thử, bạn nghe lại giọng mình hơi trễ, nên nói chậm một chút.",
                    "Discord/OBS and Listen both get the changed voice. Listen plays your voice back slightly late, so speak a little slower."
                );
                hint(ui, text);
            }
            if !self.session.voice_returns() {
                let text = t!(
                    "Lần mở app sau, đổi giọng sẽ tắt. Muốn bật sẵn thì lưu profile trong lúc đang bật.",
                    "The voice changer will be off the next time NineVox opens. To start with it on, save a profile while it is on."
                );
                hint(ui, text);
            }
        }
    }

    /// Nói rõ người nghe đang nhận gì khi đó chưa phải giọng AI. Trả về `true` khi đúng là giọng AI.
    fn ai_note(&self, ui: &mut Ui) -> bool {
        let instead = self.session.ai_fallback();
        let running = matches!(self.session.status(), Status::Running { .. });
        let info = self.session.ai_view().info;
        if !running {
            let text = tf!(
                "Engine được nạp khi đường tiếng chạy. Trong lúc nạp, người nghe nhận {instead}.",
                "The engine loads once audio is running. Until then, listeners get {instead}."
            );
            hint(ui, text);
        } else if !self.session.ai_is_heard() {
            let text = tf!(
                "Lúc này người nghe nhận {instead}, chưa phải giọng AI.",
                "Right now listeners get {instead}, not the AI voice."
            );
            warn(ui, &text);
        } else if info.is_some_and(|info| !info.real) {
            let text = tf!(
                "{}: người nghe nhận giọng thật của bạn đi qua sidecar.",
                "{}: listeners get your real voice, passed through the sidecar.",
                ai::not_connected()
            );
            warn(ui, &text);
        } else {
            return true;
        }
        false
    }

    fn deep_card(&mut self, ui: &mut Ui) {
        let title = t!("Giọng trầm (DSP)", "Deep voice (DSP)");
        card(ui, Icon::Rumble, title, |ui| {
            let deep = &mut self.session.config.dsp.voice.deep;
            let presets = DeepVoice::presets().map(|(name, voice)| (voice, name));
            segmented(ui, deep, &presets);
            slider(
                ui,
                t!("Độ trầm", "Depth"),
                t!(
                    "Hạ cao độ, formant và chỉnh EQ cùng lúc",
                    "Lowers pitch and formants and adjusts EQ together"
                ),
                &mut deep.depth,
                range::VOICE_DEPTH,
                " %",
                0,
            );
            slider(
                ui,
                t!("Độ rõ", "Clarity"),
                t!(
                    "Nâng vùng phụ âm và bớt vùng ù, để lời không bị đục",
                    "Lifts consonants and cuts the muddy range so words stay clear"
                ),
                &mut deep.clarity,
                range::PERCENT,
                " %",
                0,
            );
            slider(
                ui,
                t!("Độ dày ngực", "Chest resonance"),
                t!(
                    "Nâng vùng quanh 130 Hz cho giọng dày hơn",
                    "Lifts the range around 130 Hz for a fuller voice"
                ),
                &mut deep.chest,
                range::PERCENT,
                " %",
                0,
            );
            shift_hint(ui, deep.pitch_semitones(), deep.formant_semitones());
            if deep.depth > DeepVoice::MODERATE_DEPTH {
                warn(
                    ui,
                    t!(
                        "Trên 100 là khoảng mở rộng: dấu dễ méo và tiếng dễ ù. Nên nghe thử trước khi dùng.",
                        "Above 100 is the extended range: tones may distort and the voice may get muddy. Listen before using it."
                    ),
                );
            }
        });
    }

    fn female_card(&mut self, ui: &mut Ui) {
        let title = t!("Giọng nữ nhanh (DSP)", "Fast female voice (DSP)");
        card(ui, Icon::Voice, title, |ui| {
            let female = &mut self.session.config.dsp.voice.female;
            let presets = FemaleVoice::presets().map(|(name, voice)| (voice, name));
            segmented(ui, female, &presets);
            slider(
                ui,
                t!("Cao độ (bán cung)", "Pitch (semitones)"),
                t!(
                    "Nâng cả câu lên bấy nhiêu bán cung, thanh điệu giữ nguyên",
                    "Raises your whole voice by this many semitones and keeps its melody"
                ),
                &mut female.pitch,
                range::VOICE_PITCH,
                "",
                1,
            );
            slider(
                ui,
                t!("Độ nữ (formant)", "Formant (female)"),
                t!(
                    "Làm khoang miệng nghe nhỏ lại, không đổi cao độ",
                    "Makes the vocal tract sound smaller without changing the pitch"
                ),
                &mut female.formant,
                range::PERCENT,
                " %",
                0,
            );
            slider(
                ui,
                t!("Độ sáng", "Brightness"),
                t!("Nâng vùng trên 3 kHz", "Lifts the range above 3 kHz"),
                &mut female.brightness,
                range::PERCENT,
                " %",
                0,
            );
            shift_hint(ui, female.pitch, female.formant_semitones());
            if female.pitch > FemaleVoice::MODERATE_PITCH {
                warn(
                    ui,
                    t!(
                        "Trên 9 bán cung là khoảng mở rộng: dễ thành giọng sóc chuột.",
                        "Above 9 semitones is the extended range: it easily turns into a chipmunk voice."
                    ),
                );
            }
            hint(
                ui,
                t!(
                    "Đây là DSP nhanh, độ trễ thấp, nên có thể nghe giả hoặc giống sóc chuột. Giọng nữ AI ở trên tự nhiên hơn nhưng đang thử nghiệm và cần engine riêng.",
                    "This is fast, low-latency DSP, so it can sound fake or like a chipmunk. The AI female voice above can sound more natural, but it is experimental and needs its own engine."
                ),
            );
        });
    }
}

fn shift_hint(ui: &mut Ui, pitch: f32, formant: f32) {
    let text = tf!(
        "Cao độ {pitch:+.1} bán cung, formant {formant:+.1} bán cung.",
        "Pitch {pitch:+.1} semitones, formants {formant:+.1} semitones."
    );
    hint(ui, text);
}

fn responsible_card(ui: &mut Ui) {
    let title = t!("Dùng có trách nhiệm", "Use responsibly");
    card(ui, Icon::Warning, title, |ui| {
        for text in [
            t!(
                "Không dùng để giả làm người khác hoặc lừa dối người nghe.",
                "Do not use it to impersonate someone or deceive listeners."
            ),
            t!(
                "Chỉ dùng model có giấy phép rõ ràng và được người có giọng đồng ý.",
                "Only use models with a clear license and the speaker's consent."
            ),
            t!(
                "File .pth lạ có thể chứa mã độc. NineVox sẽ không tự chạy chúng.",
                "Unknown .pth files can contain malicious code. NineVox will never run them on its own."
            ),
        ] {
            ui.horizontal_top(|ui| {
                ui.label("•");
                ui.add(egui::Label::new(text).wrap());
            });
        }
    });
}
