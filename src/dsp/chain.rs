//! Ghép các module thành hai nửa: `VoiceChain` ở luồng capture, `OutputStage` ở luồng render.
//!
//! Output gain và limiter nằm ở luồng render, sau bộ bù drift: mute phản hồi ngay, và resampler
//! không thể đẩy đỉnh vượt trần sau khi limiter đã xử lý. Nhánh nghe thử có bộ bù drift riêng nên cũng có
//! `Loudness` riêng, chạy cùng thông số.

use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

use super::ai::AiStage;
use super::denoise::{Denoiser, FrameAdapter, RNNOISE_DELAY};
use super::dynamics::{Compressor, Gate, Limiter};
use super::filter::BandFilter;
use super::settings::{BANDS, Band, BandKind, DspSettings, HighPass, ParamReader};
use super::voice::VoiceChanger;
use super::{FRAME, Frame, Smoothed};
use crate::audio::stats::{Controls, Stats, db_to_linear};

fn high_pass_band(s: &HighPass) -> Band {
    Band {
        enabled: s.enabled,
        kind: BandKind::HighPass,
        freq: s.freq,
        gain_db: 0.0,
        q: std::f32::consts::FRAC_1_SQRT_2,
    }
}

fn eq_bands(s: &DspSettings) -> [Band; BANDS] {
    let mut bands = s.eq.bands();
    for b in &mut bands {
        b.enabled &= s.eq.enabled;
    }
    bands
}

/// Nửa xử lý giọng. Bypass là A/B giữa hai đường đã căn đúng cùng độ trễ:
/// tiếng gốc (chỉ qua Input gain) và tiếng đã xử lý, kể cả khi Voice changer đang bật và cộng thêm độ trễ.
pub struct VoiceChain {
    adapter: FrameAdapter,
    core: Core,
}

struct Core {
    reader: ParamReader,
    settings: DspSettings,
    bands: [Band; BANDS],
    input_gain: Smoothed,
    high_pass: BandFilter,
    denoiser: Denoiser,
    gate: Gate,
    ai: AiStage,
    voice: VoiceChanger,
    equalizer: [BandFilter; BANDS],
    compressor: Compressor,
    /// Tiếng gốc của khung trước, tức là đã trễ đúng `RNNOISE_DELAY`.
    dry: Frame,
    wet_amount: Smoothed,
}

const _: () = assert!(RNNOISE_DELAY == FRAME);

impl VoiceChain {
    /// Cấp phát và làm nóng mọi thứ. Gọi trên chính luồng sẽ xử lý, trước khi mở stream.
    pub fn new(controls: &Controls) -> Self {
        let mut settings = DspSettings::default();
        let mut reader = ParamReader::default();
        controls.params.load(&mut reader, &mut settings);
        let bands = eq_bands(&settings);
        let amount = f32::from(u8::from(settings.denoise.enabled)) * settings.denoise.amount * 0.01;
        let bypass = controls.bypass.load(Relaxed);
        Self {
            adapter: FrameAdapter::default(),
            core: Core {
                input_gain: Smoothed::new(db_to_linear(settings.input_gain_db), 10.0),
                high_pass: BandFilter::new(&high_pass_band(&settings.high_pass)),
                denoiser: Denoiser::new(amount),
                gate: Gate::default(),
                ai: AiStage::new(),
                voice: VoiceChanger::new(&settings.voice),
                equalizer: bands.map(|b| BandFilter::new(&b)),
                compressor: Compressor::default(),
                dry: [0.0; FRAME],
                wet_amount: Smoothed::new(if bypass { 0.0 } else { 1.0 }, 10.0),
                reader,
                settings,
                bands,
            },
        }
    }

    /// Xử lý tại chỗ block dài tùy ý. `tap` nhận (tiếng gốc, tiếng đã xử lý) của từng khung, đã
    /// căn thẳng nhau, trước khi áp Bypass.
    pub fn process(
        &mut self,
        block: &mut [f32],
        controls: &Controls,
        stats: &Stats,
        mut tap: impl FnMut(&Frame, &Frame),
    ) {
        let core = &mut self.core;
        self.adapter.process(block, |frame| {
            let started = Instant::now();
            core.process(frame, controls, stats, &mut tap);
            stats.dsp_time.add(started.elapsed());
        });
        stats
            .dsp_framing
            .store(self.adapter.latency() as u32, Relaxed);
    }
}

impl Core {
    fn process(
        &mut self,
        frame: &mut Frame,
        controls: &Controls,
        stats: &Stats,
        tap: &mut impl FnMut(&Frame, &Frame),
    ) {
        if controls.params.load(&mut self.reader, &mut self.settings) {
            self.bands = eq_bands(&self.settings);
        }
        let s = &self.settings;

        let gain = db_to_linear(s.input_gain_db);
        for x in frame.iter_mut() {
            *x *= self.input_gain.next(gain);
        }
        stats.input_peak.update(frame);
        stats.input_rms.update(frame);
        let mut dry = std::mem::replace(&mut self.dry, *frame);

        self.high_pass.process(frame, &high_pass_band(&s.high_pass));
        let amount = if s.denoise.enabled {
            s.denoise.amount * 0.01
        } else {
            0.0
        };
        let vad = self.denoiser.process(frame, amount);
        stats.vad.store(vad);
        let reduction = self.gate.process(frame, &s.gate, vad);
        stats.gate_reduction.set_max(reduction);
        stats.gate_open.store(self.gate.is_open(), Relaxed);
        // Sau khử noise và gate để chỉ đổi giọng, không đổi tiếng nền; trước EQ và compressor để chúng chỉnh giọng mới.
        // Hai khâu này tự làm trễ tiếng gốc theo. Chúng không bao giờ cùng đổi một tiếng: AI chờ DSP trả hết độ trễ rồi
        // mới phát, và DSP chỉ chạy khi AI đã im hẳn.
        let started = Instant::now();
        let ai_on = s.voice.ai.enabled;
        let voice_rests = self.voice.delay() == 0.0;
        if self
            .ai
            .process(&controls.ai, ai_on, voice_rests, frame, &mut dry)
        {
            stats.ai_time.add(started.elapsed());
        }
        stats.ai_delay.store(self.ai.delay());
        let mut voice = s.voice;
        voice.enabled = self.ai.is_silent()
            && if ai_on {
                voice.ai.dsp_fallback && !self.ai.is_prepared()
            } else {
                voice.enabled
            };
        let started = Instant::now();
        if self.voice.process(&voice, frame, &mut dry) {
            stats.voice_time.add(started.elapsed());
        }
        stats.voice_delay.store(self.voice.delay());
        for (filter, band) in self.equalizer.iter_mut().zip(&self.bands) {
            filter.process(frame, band);
        }
        let reduction = self.compressor.process(frame, &s.compressor);
        stats.compressor_reduction.set_max(reduction);

        tap(&dry, frame);
        let target = if controls.bypass.load(Relaxed) {
            0.0
        } else {
            1.0
        };
        for (wet, dry) in frame.iter_mut().zip(dry) {
            *wet = dry + (*wet - dry) * self.wet_amount.next(target);
        }
        stats.scope.push(frame);
    }
}

/// Output gain -> limiter. Áp dụng cho cả tiếng Bypass, để A/B không lệch mức và Output gain lớn không làm
/// vỡ tiếng.
///
/// Đường gửi đi và nhánh nghe thử mỗi bên giữ một bản. Cả hai nhận cùng một tiếng, chỉ khác phần lẻ dưới một
/// mẫu do resampler. Với giọng bị đẩy vượt trần sâu, mức chung lệch dưới 0,05 dB và 10 ms xấu nhất dưới 1 dB; chỉ
/// nhiễu trắng toàn dải mới lệch 2-4 dB, vì lệch nửa mẫu là mọi đỉnh đổi độ cao (test `two_limiters_stay_alike`). Trần thì bên nào cũng giữ.
pub struct Loudness {
    reader: ParamReader,
    settings: DspSettings,
    gain: Smoothed,
    limiter: Limiter,
}

impl Loudness {
    pub fn new(controls: &Controls) -> Self {
        let mut settings = DspSettings::default();
        let mut reader = ParamReader::default();
        controls.params.load(&mut reader, &mut settings);
        Self {
            gain: Smoothed::new(db_to_linear(settings.output_gain_db), 5.0),
            limiter: Limiter::default(),
            reader,
            settings,
        }
    }

    /// Trả về mức giảm lớn nhất của limiter trong block, dB dương.
    pub fn process(&mut self, block: &mut [f32], controls: &Controls) -> f32 {
        controls.params.load(&mut self.reader, &mut self.settings);
        let gain = db_to_linear(self.settings.output_gain_db);
        for x in block.iter_mut() {
            *x *= self.gain.next(gain);
        }
        self.limiter.process(block, &self.settings.limiter)
    }
}

/// `Loudness` -> mute -> chặn an toàn ở ±1.0.
pub struct OutputStage {
    loudness: Loudness,
    mute: Smoothed,
}

/// Kết quả của một block: số mẫu bị chặn cứng và mức giảm của limiter (dB).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OutputReport {
    pub clipped: u64,
    pub limiter_db: f32,
}

impl OutputStage {
    pub fn new(controls: &Controls) -> Self {
        let muted = controls.muted.load(Relaxed);
        Self {
            loudness: Loudness::new(controls),
            mute: Smoothed::new(if muted { 0.0 } else { 1.0 }, 5.0),
        }
    }

    pub fn process(&mut self, block: &mut [f32], controls: &Controls) -> OutputReport {
        let limiter_db = self.loudness.process(block, controls);
        let target = if controls.muted.load(Relaxed) {
            0.0
        } else {
            1.0
        };
        let mut clipped = 0;
        for x in block {
            let v = *x * self.mute.next(target);
            clipped += u64::from(v.abs() > 1.0);
            // NaN (nếu có) thành im lặng thay vì lọt sang ứng dụng khác.
            *x = if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
        OutputReport {
            clipped,
            limiter_db,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::psola::DELAY;
    use super::super::settings::{DeepVoice, EqPreset, FemaleVoice, VoiceMode};
    use super::super::signals::{frequency, max_step, noise, peak, rms_db, sine, sung, voice};
    use super::*;
    use crate::audio::drift::Resampler;

    fn chain_run(
        input: &[f32],
        controls: &Controls,
        block: usize,
        mut each: impl FnMut(usize),
    ) -> Vec<f32> {
        let stats = Stats::default();
        let mut chain = VoiceChain::new(controls);
        let mut out = input.to_vec();
        for (i, part) in out.chunks_mut(block).enumerate() {
            each(i);
            chain.process(part, controls, &stats, |_, _| {});
        }
        out
    }

    /// Mọi module bật nhưng trung tính, để đường xử lý chỉ còn là độ trễ.
    fn neutral() -> DspSettings {
        let mut s = DspSettings::default();
        s.high_pass.enabled = false;
        s.denoise.enabled = false;
        s.gate.enabled = false;
        s.compressor.enabled = false;
        s
    }

    #[test]
    fn dry_and_wet_paths_are_sample_aligned() {
        let mut impulse = vec![0.0; 4800];
        impulse[1000] = 0.5;
        for bypass in [false, true] {
            let c = Controls::new(&neutral(), false, bypass);
            let out = chain_run(&impulse, &c, 480, |_| {});
            assert_eq!(out[1000 + RNNOISE_DELAY], 0.5, "bypass={bypass}");
            assert_eq!(out.iter().filter(|v| v.abs() > 1e-6).count(), 1);
        }
    }

    /// Nếu hai đường lệch nhau, lúc đang crossfade nhiễu trắng sẽ bị lọc lược và tụt mức.
    #[test]
    fn toggling_bypass_never_combs_or_clicks() {
        let input = noise(0.3, 480 * 200);
        let c = Controls::new(&neutral(), false, false);
        let out = chain_run(&input, &c, 480, |i| c.bypass.store(i % 4 < 2, Relaxed));
        let expected = &input[..input.len() - RNNOISE_DELAY];
        for (a, b) in out[RNNOISE_DELAY..].iter().zip(expected) {
            assert!((a - b).abs() < 1e-6);
        }

        // Với chuỗi mặc định đầy đủ trên sine, chuyển A/B không tạo bước nhảy.
        let input = sine(300.0, 0.3, 480 * 200);
        let c = Controls::new(&DspSettings::default(), false, false);
        let out = chain_run(&input, &c, 480, |i| c.bypass.store(i % 20 < 10, Relaxed));
        assert!(max_step(&out[9600..]) < max_step(&input) * 1.2);
    }

    fn changer(mode: VoiceMode) -> DspSettings {
        let mut s = DspSettings::default();
        (s.voice.enabled, s.voice.mode) = (true, mode);
        s
    }

    /// Voice changer bật nhưng không đổi gì: hai đường vẫn khớp từng mẫu ở độ trễ mới, và độ trễ đó được báo đúng.
    #[test]
    fn dry_follows_the_voice_changer_delay() {
        let mut s = neutral();
        s.voice.enabled = true;
        s.voice.deep = DeepVoice {
            depth: 0.0,
            clarity: 0.0,
            chest: 0.0,
        };
        let input = noise(0.3, 480 * 100);
        for bypass in [false, true] {
            let c = Controls::new(&s, false, bypass);
            let stats = Stats::default();
            let mut chain = VoiceChain::new(&c);
            let mut out = input.clone();
            for frame in out.chunks_mut(480) {
                chain.process(frame, &c, &stats, |dry, wet| {
                    let apart = dry.iter().zip(wet).map(|(a, b)| (a - b).abs());
                    assert!(apart.fold(0.0, f32::max) < 1e-4);
                });
            }
            let late = RNNOISE_DELAY + DELAY;
            for (a, b) in out[late..].iter().zip(&input) {
                assert!((a - b).abs() < 1e-4, "bypass={bypass}");
            }
            assert_eq!(stats.latency().voice, 15.0);
            assert_eq!(stats.latency().dsp(), 26.0);
        }
    }

    /// Bật rồi tắt: chuỗi trở lại đúng như chưa từng bật, cả tiếng lẫn độ trễ.
    #[test]
    fn turning_the_voice_changer_off_restores_the_old_path() {
        let input = voice(0.3, 480 * 600);
        let reference = chain_run(
            &input,
            &Controls::new(&DspSettings::default(), false, false),
            480,
            |_| {},
        );
        let c = Controls::new(&DspSettings::default(), false, false);
        let out = chain_run(&input, &c, 480, |i| match i {
            50 => c.params.store(&changer(VoiceMode::Deep)),
            150 => c.params.store(&changer(VoiceMode::Female)),
            250 => c.params.store(&DspSettings::default()),
            _ => {}
        });
        assert_eq!(out[..480 * 50], reference[..480 * 50], "chưa bật");
        assert_ne!(out[480 * 200..480 * 201], reference[480 * 200..480 * 201]);
        for (a, b) in out[480 * 500..].iter().zip(&reference[480 * 500..]) {
            assert!((a - b).abs() < 1e-4, "{a} thay vì {b}");
        }
    }

    /// Chuyển qua lại giữa DSP và AI, có và không có giọng dự phòng, kể cả lúc AI chết. Ở mỗi khung hoặc AI im hẳn, hoặc
    /// DSP không đụng gì tới tiếng.
    #[test]
    fn ai_and_dsp_never_change_the_same_sound() {
        use crate::ai::ipc::EngineEnd;
        use crate::ai::link::Phase;
        use crate::dsp::settings::VoiceKind;

        let input = sung(0.2, 480 * 2600, |_| 130.0);
        let c = Controls::new(&DspSettings::default(), false, false);
        let mut engine = EngineEnd::open(c.ai.open().unwrap().name()).unwrap();
        c.ai.set_phase(Phase::Ready(1800));
        let stats = Stats::default();
        let mut chain = VoiceChain::new(&c);
        let mut s = DspSettings::default();
        let (mut ai_frames, mut dsp_frames) = (0, 0);
        let mut dsp_after_death = None;
        for (i, frame) in input.clone().chunks_mut(480).enumerate() {
            match i {
                50 => {
                    s.voice.choose(VoiceKind::Dsp(VoiceMode::Female));
                    s.voice.set_on(true);
                }
                200 => s.voice.choose(VoiceKind::Ai),
                1700 => s.voice.choose(VoiceKind::Dsp(VoiceMode::Deep)),
                1900 => s.voice.choose(VoiceKind::Ai),
                2450 => s.voice.set_on(false),
                _ => {}
            }
            c.params.store(&s);
            chain.process(frame, &c, &stats, |_, _| {});
            let (ai, dsp) = (!chain.core.ai.is_silent(), stats.voice_delay.load() > 0.0);
            assert!(!(ai && dsp), "khung {i}");
            ai_frames += usize::from(ai);
            dsp_frames += usize::from(dsp);
            // Sidecar chết ở khung 800, sống lại ở khung 1000.
            if !(800..1000).contains(&i) {
                let mut x = [0.0; 480];
                while let Some(work) = engine.take(std::time::Duration::ZERO, &mut x) {
                    engine.give(work, &x, std::time::Duration::ZERO);
                }
            } else if dsp && dsp_after_death.is_none() {
                dsp_after_death = Some(i - 800);
            }
        }
        assert!(
            ai_frames > 700 && dsp_frames > 300,
            "{ai_frames} {dsp_frames}"
        );
        let after = dsp_after_death.unwrap();
        assert!(after < 20, "giọng dự phòng vào sau {after} khung");
        assert_eq!(stats.latency().ai, 0.0, "tắt hẳn thì hết trễ");
        assert_eq!(stats.latency().voice, 0.0);
    }

    /// File và A/B lấy từ `tap`: B là giọng đã đổi, A là giọng gốc.
    #[test]
    fn recordings_get_the_changed_voice_and_the_original() {
        let input = sung(0.2, 480 * 150, |_| 130.0);
        let c = Controls::new(&changer(VoiceMode::Female), false, false);
        let (mut dry, mut wet) = (Vec::new(), Vec::new());
        let stats = Stats::default();
        let mut chain = VoiceChain::new(&c);
        for frame in input.clone().chunks_mut(480) {
            chain.process(frame, &c, &stats, |a, b| {
                dry.extend_from_slice(a);
                wet.extend_from_slice(b);
            });
        }
        let pitch = |x: &[f32]| frequency(&x[48_000..52_800]).unwrap();
        assert!((pitch(&dry) - 130.0).abs() < 1.0, "{}", pitch(&dry));
        let semitones = 12.0 * (pitch(&wet) / 130.0).log2();
        assert!((semitones - 5.0).abs() < 0.2, "{semitones}");
    }

    /// Mic trả về số vô lý hoặc mất tiếng lâu khi đang đổi giọng: không lọt ra ngoài và không kẹt lại. NaN/Inf đã bị
    /// thay bằng 0 từ lúc đọc mẫu, trong `audio::signal`.
    #[test]
    fn the_voice_changer_recovers_from_a_broken_microphone() {
        for mode in VoiceMode::ALL {
            let mut input = voice(0.2, 480 * 500);
            input[480 * 100..480 * 101].fill(1e30);
            input[480 * 150] = -1e30;
            input[480 * 200..480 * 300].fill(0.0);
            let c = Controls::new(&changer(mode), false, false);
            let mut out = chain_run(&input, &c, 480, |_| {});
            OutputStage::new(&c).process(&mut out, &c);
            assert!(out.iter().all(|v| v.is_finite()));
            assert!(peak(&out[480 * 220..480 * 295]) < 1e-3, "im lặng thì im");
            let clean = chain_run(&voice(0.2, 480 * 500), &c, 480, |_| {});
            let tail = 480 * 400..480 * 500;
            let change = rms_db(&out[tail.clone()]) - rms_db(&clean[tail]);
            assert!(change.abs() < 1.5, "{mode:?}: {change:.1} dB");
        }
    }

    #[test]
    fn changed_voices_respect_the_ceiling_and_never_clip() {
        for mode in VoiceMode::ALL {
            let mut s = changer(mode);
            (s.input_gain_db, s.output_gain_db) = (24.0, 12.0);
            s.voice.deep = DeepVoice {
                depth: 150.0,
                clarity: 100.0,
                chest: 100.0,
            };
            s.voice.female = FemaleVoice {
                pitch: 12.0,
                formant: 100.0,
                brightness: 100.0,
            };
            let c = Controls::new(&s, false, false);
            let mut out = chain_run(&voice(0.9, 96_000), &c, 480, |_| {});
            let report = OutputStage::new(&c).process(&mut out, &c);
            assert_eq!(report.clipped, 0);
            assert!(peak(&out) <= db_to_linear(-1.0) + 1e-4, "{}", peak(&out));
        }
    }

    #[test]
    fn result_does_not_depend_on_block_size() {
        let input = voice(0.3, 48_000);
        for s in [DspSettings::default(), changer(VoiceMode::Deep)] {
            let c = Controls::new(&s, false, false);
            let reference = chain_run(&input, &c, 480, |_| {});
            for (block, latency) in [(960, 0), (160, 320), (441, 477)] {
                let out = chain_run(&input, &c, block, |_| {});
                let start = 9600;
                let same = out[start + latency..] == reference[start..reference.len() - latency];
                assert!(same, "block {block}");
            }
        }
    }

    #[test]
    fn toggling_modules_live_does_not_click() {
        let input = sine(250.0, 0.3, 480 * 300);
        let c = Controls::new(&DspSettings::default(), false, false);
        let out = chain_run(&input, &c, 480, |i| {
            let mut s = DspSettings::default();
            let on = i / 7 % 2 == 0;
            match i / 50 {
                0 => s.denoise.enabled = on,
                1 => s.gate.enabled = on,
                2 => s.eq.enabled = on,
                3 => s.compressor.enabled = on,
                4 => s.high_pass.enabled = on,
                _ => s.eq.select(EqPreset::ALL[i % 6]),
            }
            c.params.store(&s);
        });
        assert!(
            max_step(&out[9600..]) < max_step(&input) * 1.6,
            "{} / {}",
            max_step(&out[9600..]),
            max_step(&input)
        );
    }

    /// Kéo núm RNNoise rồi một cần gạt EQ trong lúc đang có tiếng, mỗi 30 ms một mức mới như cửa sổ gửi xuống: không có bước
    /// nhảy nào lớn hơn chính sóng đang phát, và không hụt đoạn nào.
    #[test]
    fn dragging_noise_and_eq_live_does_not_click() {
        let (freq, blocks) = (250.0, 480);
        let input = sine(freq, 0.1, 480 * blocks);
        let mut s = DspSettings::default();
        s.compressor.enabled = false;
        s.eq.edit_bands(crate::dsp::settings::FLAT_BANDS);
        let c = Controls::new(&s, false, false);
        let out = chain_run(&input, &c, 480, |block| {
            let t = (block / 3 * 3) as f32 / blocks as f32;
            // 100 → 50 → 75 %, rồi band 320 Hz lên 12 dB, xuống -12 dB, về 0.
            s.denoise.amount = match t {
                t if t < 0.2 => 100.0 - 250.0 * t,
                t if t < 0.4 => 50.0 + 125.0 * (t - 0.2),
                _ => 75.0,
            };
            let drag = ((t - 0.4) / 0.6).max(0.0) * std::f32::consts::TAU;
            let mut bands = s.eq.bands();
            bands[2].gain_db = (drag.sin() * 120.0).round() / 10.0;
            s.eq.edit_bands(bands);
            c.params.store(&s);
        });
        let slope = std::f32::consts::TAU * freq as f32 / 48_000.0;
        let heard = &out[9600..];
        for (i, part) in heard.windows(1440).step_by(480).enumerate() {
            let (loudest, step) = (peak(part), max_step(&part[480..960]));
            assert!(
                step < loudest * slope * 1.15,
                "khung {i}: {step} / {loudest}"
            );
            assert!(loudest > 0.005, "khung {i} mất tiếng: {loudest}");
        }
    }

    /// Giọng to, mọi thứ đẩy hết cỡ, Output gain +12 dB: không vượt trần, không chặn cứng.
    #[test]
    fn full_chain_respects_ceiling_at_maximum_gain() {
        let mut s = DspSettings {
            input_gain_db: 24.0,
            output_gain_db: 12.0,
            ..Default::default()
        };
        s.eq.tone.presence = 100.0;
        s.eq.tone.air = 100.0;
        s.compressor.makeup_db = 12.0;
        let mut input = voice(0.9, 96_000);
        for (x, n) in input.iter_mut().zip(noise(0.05, 96_000)) {
            *x += n;
        }
        let (mut clean, mut processed) = (0, Vec::new());
        for bypass in [false, true] {
            let c = Controls::new(&s, false, bypass);
            let mut out = chain_run(&input, &c, 480, |_| {});
            let mut stage = OutputStage::new(&c);
            for part in out.chunks_mut(211) {
                let report = stage.process(part, &c);
                assert_eq!(report.clipped, 0);
                clean += 1;
            }
            assert!(out.iter().all(|v| v.is_finite()));
            assert!(peak(&out) <= db_to_linear(-1.0) * 1.0001, "{}", peak(&out));
            processed = out;
        }
        assert!(clean > 0 && rms_db(&processed) > -20.0);
    }

    #[test]
    fn defaults_keep_normal_speech_and_lower_the_background() {
        let mut input = voice(0.2, 48_000 * 4);
        input.extend(vec![0.0; 48_000 * 3]);
        let hiss = noise(0.003, input.len());
        for (x, n) in input.iter_mut().zip(hiss) {
            *x += n;
        }
        let c = Controls::new(&DspSettings::default(), false, false);
        let out = chain_run(&input, &c, 480, |_| {});
        let change = |r: std::ops::Range<usize>| rms_db(&out[r.clone()]) - rms_db(&input[r]);
        let speech = change(48_000..48_000 * 4);
        let background = change(48_000 * 6..48_000 * 7);
        assert!((-3.5..0.5).contains(&speech), "giọng đổi {speech:.1} dB");
        assert!(background < -18.0, "nền chỉ giảm {background:.1} dB");
    }

    /// Hai limiter nhận cùng một tiếng nhưng lệch nhau phần lẻ của một mẫu và khác cỡ block, như đường gửi đi và
    /// nhánh nghe thử. Tiếng được đẩy vượt trần rất sâu, là lúc chúng dễ khác nhau nhất.
    #[test]
    fn two_limiters_stay_alike() {
        const WINDOW: usize = 480;
        let mut s = DspSettings::default();
        s.output_gain_db = 12.0;
        let mut loud = voice(0.8, 96_000);
        for (x, n) in loud.iter_mut().zip(noise(0.05, 96_000)) {
            *x += n;
        }
        // Nhiễu trắng toàn dải là trường hợp xấu nhất: lệch nửa mẫu là mọi đỉnh đổi độ cao.
        for (name, input, limits) in [
            ("giọng", loud, (0.05, 0.2, 1.0)),
            ("nhiễu trắng", noise(0.6, 96_000), (3.0, 3.0, 4.5)),
        ] {
            let shifted = |fraction: f64, block: usize| {
                let mut resampler = Resampler::new();
                let mut source = input.iter().copied();
                resampler.next(fraction, || source.next());
                let mut out = Vec::new();
                while let Some(v) = resampler.next(1.0, || source.next()) {
                    out.push(v);
                }
                let c = Controls::new(&s, false, false);
                let mut loudness = Loudness::new(&c);
                let mut deepest = 0.0f32;
                for part in out.chunks_mut(block) {
                    deepest = deepest.max(loudness.process(part, &c));
                }
                assert!(deepest > 6.0, "{name}: limiter phải làm việc, {deepest} dB");
                assert!(
                    peak(&out) <= db_to_linear(-1.0) * 1.0001,
                    "{name}: vượt trần"
                );
                out
            };
            let sent = shifted(1.0, 240);
            for fraction in [1.25, 1.5, 1.75] {
                let heard = shifted(fraction, 480);
                let pairs = sent.chunks_exact(WINDOW).zip(heard.chunks_exact(WINDOW));
                let mut differences: Vec<f32> = pairs
                    .filter(|(a, _)| rms_db(a) > -30.0)
                    .map(|(a, b)| (rms_db(a) - rms_db(b)).abs())
                    .collect();
                differences.sort_by(f32::total_cmp);
                let (typical, worst) = (
                    differences[differences.len() / 2],
                    differences[differences.len() - 1],
                );
                let overall = (rms_db(&sent) - rms_db(&heard)).abs();
                println!(
                    "{name}, lệch {fraction}: cả đoạn {overall:.3} dB, mỗi 10 ms trung vị {typical:.3}, lớn nhất {worst:.3}"
                );
                assert!(
                    overall < limits.0 && typical < limits.1 && worst < limits.2,
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn mute_ramps_to_exact_zero_and_gain_is_smooth() {
        let c = Controls::new(&DspSettings::default(), false, false);
        let mut stage = OutputStage::new(&c);
        stage.process(&mut [0.5; 480], &c);
        c.muted.store(true, Relaxed);
        let mut block = [0.5; 4800];
        stage.process(&mut block, &c);
        assert!(block[0] > 0.49 && max_step(&block) < 0.005);
        assert!(block[1440] < 0.0016, "-50 dB sau 30 ms");
        assert_eq!(block[4799], 0.0);
    }

    #[test]
    fn safety_clamp_counts_and_blocks_nan() {
        let c = Controls::new(&DspSettings::default(), false, false);
        let mut stage = OutputStage::new(&c);
        let mut block = [0.1; 480];
        block[10] = f32::NAN;
        stage.process(&mut block, &c);
        assert!(block.iter().all(|v| v.is_finite()));
    }
}
