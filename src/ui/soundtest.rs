//! Thẻ Soundtest bàn phím ở trang Tổng quan. Chỉ hiện khi dùng profile soundtest, khi đang ghi, hoặc khi người dùng tự mở.

use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Margin, RawInput, Ui};

use super::NineVoxApp;
use super::icons::Icon;
use super::theme::pal;
use super::widgets::{
    Look, badge, button, card_with, fact, gauge, hint, icon_button, segmented, small, strong,
};
use crate::audio::engine;
use crate::config::recordings_dir;
use crate::dsp::settings::Stage;
use crate::i18n::{t, tf};
use crate::platform::system;
use crate::recording::RecordStatus;
use crate::soundtest::{BITS, Channels, Ending, LENGTHS, MAX_LABEL, Status, Take};

/// Đỉnh nên có của phím mạnh nhất, dBFS.
const AIM: std::ops::RangeInclusive<f32> = -12.0..=-6.0;
/// Đỉnh thấp hơn mức này thì trong file gần như chỉ có tiếng nền, tăng gain không giúp được.
const ONLY_NOISE: f32 = -40.0;
/// Hết giờ ghi khi tay còn đang gõ thì chờ ngừng gõ lâu chừng này mới nhận phím lại.
const TYPING_PAUSE: Duration = Duration::from_secs(1);

pub(super) struct SoundtestPanel {
    seconds: u32,
    label: String,
    /// Người dùng tự mở thẻ khi đang ở profile khác.
    pub open: bool,
    guide: bool,
    /// Không nhận phím gõ cho tới lúc này.
    quiet_until: Option<Instant>,
}

impl Default for SoundtestPanel {
    fn default() -> Self {
        Self {
            seconds: LENGTHS[0],
            label: String::new(),
            open: false,
            guide: true,
            quiet_until: None,
        }
    }
}

fn stage_names(stages: &[Stage]) -> String {
    let names: Vec<_> = stages.iter().map(|s| s.label()).collect();
    names.join(", ")
}

fn channel_text(channels: Channels) -> (&'static str, &'static str) {
    match channels {
        Channels::Mono => (
            "mono",
            t!(
                "Micro này chỉ thu một kênh. Windows có thể ghi là hai vì nhân đôi tiếng.",
                "This microphone records one channel. Windows may list two because it duplicates the sound."
            ),
        ),
        Channels::Duplicated => (
            "mono",
            t!(
                "Micro báo hai kênh nhưng hai kênh giống hệt nhau, nên chỉ ghi một.",
                "The microphone reports two channels, but they are identical, so only one is saved."
            ),
        ),
        Channels::Stereo => (
            "stereo",
            t!(
                "Giữ nguyên hai kênh của micro, không trộn.",
                "Both microphone channels are kept, not mixed."
            ),
        ),
        Channels::Processed => (
            "mono",
            t!(
                "Phần xử lý của NineVox chạy mono nên file là mono.",
                "NineVox processes in mono, so the file is mono."
            ),
        ),
        Channels::Mixed => (
            "mono",
            t!(
                "Micro nhiều hơn hai kênh nên được trộn thành mono.",
                "The microphone has more than two channels, so they are mixed to mono."
            ),
        ),
    }
}

/// Nhận xét về mức tiếng, và mức đó có tốt không.
fn advice(take: &Take) -> (String, bool) {
    let Some(level) = take.level else {
        let text = t!(
            "File im lặng tuyệt đối. Kiểm tra nút tắt tiếng trên micro.",
            "The file is completely silent. Check the mute switch on your microphone."
        );
        return (text.into(), false);
    };
    // Đỉnh trước khi limiter giữ lại, so với giữa khoảng nên có.
    let peak = level.peak_db + take.limited_db;
    let change = ((AIM.start() + AIM.end()) / 2.0 - peak).abs().round();
    if take.limited_db > 0.05 {
        let text = tf!(
            "Phím mạnh nhất chạm trần, limiter đã giảm tới {:.1} dB. Giảm Input gain khoảng {change:.0} dB rồi ghi lại.",
            "Your loudest key hit the ceiling and the limiter cut up to {:.1} dB. Lower Input gain by about \
             {change:.0} dB and record again.",
            take.limited_db
        );
        (text, false)
    } else if peak > *AIM.end() {
        let text = tf!(
            "Hơi lớn: nên giảm Input gain khoảng {change:.0} dB.",
            "A little loud: lower Input gain by about {change:.0} dB."
        );
        (text, false)
    } else if peak < ONLY_NOISE {
        let text = t!(
            "Rất nhỏ, gần như chỉ có tiếng nền. Kiểm tra đã chọn đúng micro và đặt micro gần bàn phím hơn.",
            "Very quiet, almost only background noise. Check that the right microphone is selected and move it closer to \
             the keyboard."
        );
        (text.into(), false)
    } else if peak < *AIM.start() {
        let text = tf!(
            "Hơi nhỏ: có thể tăng Input gain khoảng {change:.0} dB.",
            "A little quiet: you can raise Input gain by about {change:.0} dB."
        );
        (text, false)
    } else {
        let text = t!(
            "Mức tốt: đỉnh nằm trong khoảng -12 tới -6 dBFS.",
            "Good level: the peak is between -12 and -6 dBFS."
        );
        (text.into(), true)
    }
}

impl NineVoxApp {
    pub(super) fn soundtest_visible(&self) -> bool {
        self.soundtest.open
            || self.session.uses_soundtest_profile()
            || self.session.soundtest_status().is_busy()
    }

    /// Lúc đang ghi, phím gõ là âm thanh chứ không phải lệnh. Nếu vẫn nhận, chỉ cần Tab rồi Space là có thể bấm nhầm
    /// Stop hay đổi thông số giữa file. Phím nhả vẫn được nhận để không phím nào bị coi là kẹt.
    pub(super) fn ignore_typing_while_recording(&mut self, input: &mut RawInput, now: Instant) {
        let typing = |event: &Event| match event {
            Event::Key { pressed, .. } => *pressed,
            Event::Text(_) | Event::Ime(_) | Event::Paste(_) | Event::Copy | Event::Cut => true,
            _ => false,
        };
        let quiet = self.soundtest.quiet_until.is_some_and(|t| now < t);
        let busy = self.session.soundtest_status().is_busy();
        if busy || (quiet && input.events.iter().any(typing)) {
            self.soundtest.quiet_until = Some(now + TYPING_PAUSE);
        }
        if busy || quiet {
            input.events.retain(|event| !typing(event));
        }
    }

    pub(super) fn soundtest_card(&mut self, ui: &mut Ui) {
        if !self.soundtest_visible() {
            return;
        }
        let status = self.session.soundtest_status();
        let title = t!("Soundtest bàn phím", "Keyboard sound test");
        let can_close = !status.is_busy() && !self.session.uses_soundtest_profile();
        card_with(
            ui,
            Icon::Keyboard,
            title,
            self,
            |ui, app| {
                if can_close
                    && icon_button(
                        ui,
                        Look::Quiet,
                        Icon::Cross,
                        t!("Đóng phần này", "Close this section"),
                    )
                    .clicked()
                {
                    app.soundtest.open = false;
                }
            },
            |ui, app| {
                match &status {
                    Status::Countdown { left } => app.counting_down(ui, *left),
                    Status::Recording {
                        seconds,
                        total,
                        peak_db,
                    } => app.recording_soundtest(ui, *seconds, *total, *peak_db),
                    Status::Idle => app.soundtest_form(ui),
                    Status::Done(take) => {
                        app.soundtest_form(ui);
                        ui.separator();
                        show_take(ui, take);
                    }
                    Status::Failed(e) => {
                        app.soundtest_form(ui);
                        ui.colored_label(pal(ui.ctx()).error, e.as_str());
                    }
                };
            },
        );
    }

    fn counting_down(&mut self, ui: &mut Ui, left: f32) {
        let left = left.ceil().max(1.0);
        ui.label(strong(
            tf!("Bắt đầu ghi sau {left:.0}…", "Recording in {left:.0}…"),
            20.0,
        ));
        hint(
            ui,
            t!(
                "Rời tay khỏi chuột và giữ yên một chút, để đầu file có đoạn nghe được tiếng nền.",
                "Let go of the mouse and stay still for a moment, so the file starts with the room's background noise."
            ),
        );
        if button(ui, Look::Normal, Icon::Cross, t!("Hủy", "Cancel")).clicked() {
            self.session.stop_soundtest();
        }
        typing_hint(ui);
    }

    fn recording_soundtest(&mut self, ui: &mut Ui, seconds: f32, total: u32, peak_db: f32) {
        let p = pal(ui.ctx());
        let left = total as f32 - seconds;
        let text = tf!(
            "{seconds:.1} / {total} giây · còn {left:.0}",
            "{seconds:.1} / {total} s · {left:.0} left"
        );
        let label = t!("● Đang ghi", "● Recording");
        gauge(ui, label, Some((seconds / total as f32, text)), p.error);
        if peak_db.is_finite() {
            ui.label(small(tf!(
                "Đỉnh tới lúc này: {peak_db:.1} dBFS",
                "Peak so far: {peak_db:.1} dBFS"
            )));
        }
        let stop = t!("Dừng và lưu", "Stop and save");
        if button(ui, Look::Filled(p.error), Icon::Stop, stop).clicked() {
            self.session.stop_soundtest();
        }
        typing_hint(ui);
    }

    fn soundtest_form(&mut self, ui: &mut Ui) {
        let p = pal(ui.ctx());
        let running = matches!(self.session.status(), engine::Status::Running { .. });
        let other = matches!(self.session.record_status(), RecordStatus::Recording { .. });
        let stages = self.session.soundtest_stages();
        if stages.is_empty() {
            let ceiling = self.session.config.dsp.limiter.ceiling_db;
            hint(
                ui,
                tf!(
                    "Ghi trung thực: bỏ qua hiệu ứng micro của Windows, chỉ qua Input gain và limiter an toàn \
                     {ceiling:.1} dBFS. Không tự chỉnh mức, không cắt khoảng lặng.",
                    "Unprocessed: skips Windows microphone effects and only applies Input gain and a \
                     {ceiling:.1} dBFS safety limiter. No automatic leveling and no trimming."
                ),
            );
        } else {
            let names = stage_names(&stages);
            ui.colored_label(
                p.warn,
                tf!(
                    "Đang bật {names}. File sẽ có cả phần xử lý này nên không còn là bản trung thực.",
                    "{names} is on. The file will include this processing, so it is not an unprocessed recording."
                ),
            );
            let profile = self.session.soundtest_profile();
            if let Some((id, name)) = profile.map(|p| (p.id, p.name.clone())) {
                let text = t!("Áp profile soundtest", "Apply sound test profile");
                if button(ui, Look::Normal, Icon::Profile, text)
                    .on_hover_text(&name)
                    .clicked()
                    && self.session.apply_profile(id).is_some()
                {
                    self.profile_applied(&name);
                }
            }
        }
        let lengths = LENGTHS.map(|s| (s, tf!("{s} giây", "{s} s")));
        let lengths = lengths.each_ref().map(|(s, text)| (*s, text.as_str()));
        segmented(ui, &mut self.soundtest.seconds, &lengths);
        ui.add(
            egui::TextEdit::singleline(&mut self.soundtest.label)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(10, 7))
                .char_limit(MAX_LABEL)
                .hint_text(t!(
                    "Nhãn trong tên file (tùy chọn)",
                    "File name label (optional)"
                )),
        )
        .on_hover_text(t!(
            "Ví dụ tên bàn phím hoặc switch: Q1 HMX Violet",
            "For example the keyboard or switch: Q1 HMX Violet"
        ));
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(running && !other, |ui| {
                let disabled = if running {
                    t!("Đang ghi thử", "A test recording is in progress")
                } else {
                    t!("Bấm Start trước", "Press Start first")
                };
                let record = t!("Ghi soundtest", "Record sound test");
                if button(ui, Look::Primary, Icon::Record, record)
                    .on_hover_text(t!(
                        "Đếm ngược 3 giây rồi ghi",
                        "Counts down 3 seconds, then records"
                    ))
                    .on_disabled_hover_text(disabled)
                    .clicked()
                {
                    // Không để ô nào giữ bàn phím khi bắt đầu gõ thử.
                    ui.memory_mut(egui::Memory::stop_text_input);
                    self.soundtest.open = true;
                    let panel = &self.soundtest;
                    self.session.record_soundtest(panel.seconds, &panel.label);
                }
            });
            let tip = t!("Mở thư mục ghi âm", "Open the recordings folder");
            if icon_button(ui, Look::Quiet, Icon::Folder, tip).clicked()
                && let Err(e) = system::open_folder(&recordings_dir())
            {
                self.toast(e, true);
            }
            let guide = &mut self.soundtest.guide;
            let text = if *guide {
                t!("Ẩn hướng dẫn", "Hide tips")
            } else {
                t!("Hướng dẫn", "Tips")
            };
            if button(ui, Look::Quiet, None, text).clicked() {
                *guide = !*guide;
            }
        });
        if running {
            let text = if self.session.config.muted {
                t!(
                    "Đang Mute: Discord/OBS không nghe thấy, còn file vẫn có tiếng.",
                    "You are muted: Discord/OBS hear nothing, but the file still gets the sound."
                )
            } else {
                t!(
                    "Discord/OBS cũng nhận tiếng phím này. Bấm Mute nếu không muốn; file vẫn có tiếng.",
                    "Discord/OBS also get these key sounds. Press Mute to stop that; the file still gets the sound."
                )
            };
            hint(ui, text);
        }
        if self.soundtest.guide {
            for tip in [
                t!(
                    "• Giữ nguyên vị trí, góc và khoảng cách của micro, cùng Input gain, giữa các file muốn so sánh.",
                    "• Keep the microphone position, angle, and distance, and Input gain, the same for every file you compare."
                ),
                t!(
                    "• Tắt quạt và điều hòa nếu được: profile soundtest không khử noise.",
                    "• Turn off fans and air conditioning if you can: the sound test profile does not remove noise."
                ),
                t!(
                    "• Để yên vài giây đầu, rồi gõ vài phím đơn, một hàng phím, spacebar và một đoạn gõ đều.",
                    "• Stay quiet for the first few seconds, then try single keys, a full row, the spacebar, and steady typing."
                ),
                t!(
                    "• Phím mạnh nhất nên có đỉnh -12 tới -6 dBFS. Ghi thử một lần rồi chỉnh Input gain theo đỉnh trong \
                     kết quả: đồng hồ mức đo tiếng Windows đã khử noise nên có thể thấp hơn file.",
                    "• Aim for -12 to -6 dBFS on your loudest key. Do a test take and set Input gain from the peak in the \
                     result: the level meter sees audio after Windows effects, so it can read lower than the file."
                ),
            ] {
                hint(ui, tip);
            }
        }
    }
}

fn typing_hint(ui: &mut Ui) {
    hint(
        ui,
        t!(
            "Trong lúc này cửa sổ NineVox không nhận phím, nên cứ gõ thoải mái. Dừng bằng chuột.",
            "The NineVox window ignores the keyboard for now, so type freely. Stop with the mouse."
        ),
    );
}

fn show_take(ui: &mut Ui, take: &Take) {
    let p = pal(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        let title = tf!("Đã ghi {:.1} giây", "Recorded {:.1} s", take.seconds);
        ui.label(strong(title, 14.5));
        match &take.ending {
            Ending::Complete => {}
            Ending::Stopped => {
                badge(ui, t!("Dừng sớm", "Stopped early"), p.weak);
            }
            Ending::Interrupted(_) => {
                badge(ui, t!("Bị ngắt giữa chừng", "Interrupted"), p.warn);
            }
        }
    });
    if let Ending::Interrupted(why) = &take.ending {
        ui.colored_label(
            p.warn,
            tf!(
                "Ghi dừng vì {why}. File giữ phần đã ghi được.",
                "Recording ended because of this: {why}. The file keeps what was recorded."
            ),
        );
    }
    let name = egui::Label::new(small(take.file_name()).color(p.weak)).wrap();
    ui.add(name).on_hover_text(take.path.display().to_string());
    let (channels, why) = channel_text(take.channels);
    fact(
        ui,
        t!("Định dạng", "Format"),
        format!("WAV 48 kHz · {BITS}-bit · {channels}"),
    );
    hint(ui, why);
    if let Some(level) = take.level {
        fact(
            ui,
            t!("Mức tiếng", "Level"),
            tf!(
                "đỉnh {:.1} · RMS {:.1} dBFS",
                "peak {:.1} · RMS {:.1} dBFS",
                level.peak_db,
                level.rms_db
            ),
        );
    }
    let (text, good) = advice(take);
    ui.colored_label(if good { p.good } else { p.warn }, text);
    if take.gaps > 0 {
        ui.colored_label(
            p.warn,
            tf!(
                "Mất mẫu ở {} chỗ trong lúc ghi. Nên ghi lại.",
                "Audio was lost in {} places while recording. Record it again.",
                take.gaps
            ),
        );
    }
    if take.stages.is_empty() && !take.bypasses_windows {
        ui.colored_label(
            p.warn,
            t!(
                "Micro không cho bỏ qua hiệu ứng của Windows, nên tiếng có thể đã bị khử noise hoặc tự chỉnh mức. Tắt \
                 Audio enhancements của micro trong Windows rồi ghi lại.",
                "This microphone does not allow skipping Windows effects, so the sound may already have noise \
                 suppression or automatic leveling. Turn off the microphone's Audio enhancements in Windows and record \
                 again."
            ),
        );
    }
    if !take.stages.is_empty() {
        ui.colored_label(
            p.warn,
            tf!(
                "Không phải bản trung thực: tiếng đã qua {}.",
                "Not an unprocessed recording: it went through {}.",
                stage_names(&take.stages)
            ),
        );
    }
}
