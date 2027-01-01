//! Chứng minh đường xử lý không cấp phát bộ nhớ sau khi khởi tạo, và chạy nhanh ở mọi trạng thái.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use ninevox::ai::ipc::EngineEnd;
use ninevox::ai::link::Phase;
use ninevox::audio::latency::QueueLimit;
use ninevox::audio::monitor::{Monitor, MonitorStage};
use ninevox::audio::stats::{Controls, Stats};
use ninevox::dsp::FRAME;
use ninevox::dsp::chain::{OutputStage, VoiceChain};
use ninevox::dsp::settings::{DspSettings, EqPreset, VoiceKind, VoiceMode};

struct Counting;

thread_local! {
    static HEAP_CALLS: Cell<u64> = const { Cell::new(0) };
}

// SAFETY: chuyển thẳng sang bộ cấp phát của hệ thống, chỉ đếm thêm.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HEAP_CALLS.with(|c| c.set(c.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        HEAP_CALLS.with(|c| c.set(c.get() + 1));
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn tone(i: usize, n: usize, amplitude: f32) -> Vec<f32> {
    (0..n)
        .map(|k| {
            let t = (i * n + k) as f32 / 48_000.0;
            amplitude * ((t * 1100.0).sin() + 0.5 * (t * 5300.0).sin())
        })
        .collect()
}

#[test]
fn audio_path_never_touches_the_heap() {
    let controls = Controls::new(&DspSettings::default(), false, false);
    let stats = Stats::default();
    // Khởi tạo trên luồng này như engine làm; đây là chỗ duy nhất được cấp phát.
    let mut chain = VoiceChain::new(&controls);
    let mut stage = OutputStage::new(&controls);
    let blocks: Vec<Vec<f32>> = (0..400)
        .map(|i| tone(i, [480, 441, 960, 7][i % 4], 0.3))
        .collect();
    let settings: Vec<DspSettings> = (0..400)
        .map(|i| {
            let mut s = DspSettings::default();
            s.eq.select(EqPreset::ALL[i % 7]);
            s.denoise.enabled = i % 3 != 0;
            s.output_gain_db = 12.0;
            // Đủ dài để đi hết quãng trượt bật và tắt, đổi hướng và kéo thanh ở giữa.
            s.voice.enabled = i % 200 > 20 && i % 200 < 130;
            s.voice.mode = VoiceMode::ALL[i / 17 % 2];
            s.voice.deep.depth = (i * 7 % 150) as f32;
            s.voice.female.pitch = (i % 12) as f32;
            s
        })
        .collect();
    let mut blocks = blocks;

    let before = HEAP_CALLS.with(Cell::get);
    for (i, (block, s)) in blocks.iter_mut().zip(&settings).enumerate() {
        controls.params.store(s);
        controls.bypass.store(i % 5 == 0, Relaxed);
        chain.process(block, &controls, &stats, |_, _| {});
        stage.process(block, &controls);
    }
    let calls = HEAP_CALLS.with(Cell::get) - before;
    assert_eq!(calls, 0, "đường realtime đã gọi bộ cấp phát {calls} lần");
}

/// Như trên với giọng AI: bật tắt, kéo thanh, engine đến kịp, đến trễ, biến mất rồi quay lại, có và không có giọng DSP
/// dự phòng. Sidecar giả chạy xen giữa các khung, và phần của nó không được tính.
#[test]
fn ai_path_never_touches_the_heap() {
    let controls = Controls::new(&DspSettings::default(), false, false);
    let mut engine = EngineEnd::open(controls.ai.open().unwrap().name()).unwrap();
    let stats = Stats::default();
    let mut chain = VoiceChain::new(&controls);
    let (mut calls, mut heard, mut longest) = (0, 0, Duration::ZERO);
    // Bật AI phải đi hết quãng trượt độ trễ, hơn một giây, rồi mới nghe thấy nó.
    for i in 0..3000 {
        let mut s = DspSettings::default();
        s.voice.choose(VoiceKind::Ai);
        s.voice.set_on(i % 1000 > 20 && i % 1000 < 900);
        s.voice.ai.pitch = (i % 24) as f32;
        s.voice.ai.dsp_fallback = i > 1000;
        controls.params.store(&s);
        controls.bypass.store(i % 5 == 0, Relaxed);
        controls.ai.set_phase(match i % 500 {
            0..420 => Phase::Ready(1800),
            420..450 => Phase::Returning,
            _ => Phase::Off,
        });
        let mut block = tone(i, FRAME, 0.3);
        let (before, started) = (HEAP_CALLS.with(Cell::get), Instant::now());
        chain.process(&mut block, &controls, &stats, |_, _| {});
        longest = longest.max(started.elapsed());
        calls += HEAP_CALLS.with(Cell::get) - before;
        heard += usize::from(controls.ai.heard.load(Relaxed));
        let mut frame = [0.0; FRAME];
        while let Some(work) = engine.take(Duration::ZERO, &mut frame) {
            if i % 211 > 6 {
                engine.give(work, &frame, Duration::ZERO);
            }
        }
    }
    println!("nghe AI {heard} khung, khung lâu nhất {longest:?}");
    assert!(heard > 200, "test phải thật sự đi qua đường AI: {heard}");
    assert_eq!(calls, 0, "đường realtime đã gọi bộ cấp phát {calls} lần");
}

/// Điểm rẽ nằm trong luồng capture; Output gain, limiter và âm lượng nghe thử nằm trong luồng tai nghe.
#[test]
fn monitor_branch_never_touches_the_heap() {
    let controls = std::sync::Arc::new(Controls::new(&DspSettings::default(), false, false));
    let (_monitor, mut tap) = Monitor::new(controls.clone(), None);
    let stats = Stats::default();
    let mut chain = VoiceChain::new(&controls);
    let mut listen = MonitorStage::new(&controls);
    let mut limit = QueueLimit::new(10.0, 1056, 0);
    let mut blocks: Vec<Vec<f32>> = (0..200).map(|i| tone(i, 480, 0.3)).collect();
    let started = Instant::now();
    let before = HEAP_CALLS.with(Cell::get);
    for (i, block) in blocks.iter_mut().enumerate() {
        controls.set_monitor_db(i as f32 % 53.0 - 40.0);
        controls.muted.store(i % 3 == 0, Relaxed);
        chain.process(block, &controls, &stats, |_, _| {});
        tap.push(block);
        limit.watch(i as u64 / 50, started);
        listen.process(block, &controls, i % 7 != 0);
    }
    assert_eq!(HEAP_CALLS.with(Cell::get) - before, 0);
}

/// Sau khi có tiếng rồi im lặng tuyệt đối, các bộ lọc đệ quy không được rơi vào vùng denormal làm
/// CPU tăng vọt.
#[test]
fn silence_after_speech_is_not_slower() {
    for voice in [false, true] {
        check_silence(voice);
    }
}

fn check_silence(voice: bool) {
    let mut settings = DspSettings::default();
    settings.eq.select(EqPreset::Podcast);
    settings.voice.enabled = voice;
    let controls = Controls::new(&settings, false, false);
    let stats = Stats::default();
    let mut chain = VoiceChain::new(&controls);
    let mut stage = OutputStage::new(&controls);
    // Trung vị của từng cụm 100 khung, để tiến trình khác chen ngang không ảnh hưởng.
    let mut median = |amplitude: f32, start: usize| {
        let mut times: Vec<u128> = (0..100)
            .map(|i| {
                let mut block = tone(start + i, 480, amplitude);
                let t = Instant::now();
                chain.process(&mut block, &controls, &stats, |_, _| {});
                stage.process(&mut block, &controls);
                t.elapsed().as_nanos()
            })
            .collect();
        times.sort_unstable();
        times[50]
    };
    let speech = median(0.3, 0);
    let silence: Vec<u128> = (1..60).map(|k| median(0.0, k * 100)).collect();
    let worst = *silence.iter().max().unwrap();
    println!("đổi giọng: {voice}, khung có tiếng {speech} ns, im lặng chậm nhất {worst} ns");
    assert!(
        worst < speech * 3,
        "im lặng {worst} ns, có tiếng {speech} ns"
    );
}
