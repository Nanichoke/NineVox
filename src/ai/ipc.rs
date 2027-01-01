//! Kênh tiếng giữa NineVox và sidecar: một vùng nhớ dùng chung chứa hai ring có giới hạn, và một event đánh thức.
//!
//! ```text
//! luồng capture của NineVox:  send(k)  ->  ring vào  -> [event] ->  sidecar
//!                             receive(k - LEAD)  <-  ring ra  <------'
//! ```
//!
//! Vì sao là bộ nhớ dùng chung: named pipe hay socket buộc luồng âm thanh gọi I/O, có thể chờ, và tự dồn hàng khi bên
//! kia chậm. Ở đây luồng âm thanh chỉ ghi/đọc atomic và gọi `SetEvent`; không lệnh nào trong đó chờ sidecar.
//!
//! Mỗi khung mang số thứ tự của nó. NineVox ở khung `k` chỉ hỏi đúng khung `k - LEAD`; khung chưa xong thì coi như mất
//! và không bao giờ được hỏi lại. Vì vậy ring đầy là bỏ khung cũ nhất, trễ không dồn lên được, và tiếng cũ không phát
//! lại sau khi sidecar hồi phục. Sidecar bị tụt lại thì cũng nhảy tới khung mới nhất.
//!
//! Tiến trình bên kia có thể chết giữa lúc ghi hoặc ghi bậy. Mọi ô nhớ đều là atomic, mỗi khung có seqlock, và bên đọc
//! tự kiểm tra lại số nhận được.

use std::sync::atomic::{
    AtomicU32, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
    fence,
};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    OpenFileMappingW, PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
    WaitForSingleObject,
};
use windows::core::PCWSTR;

use crate::audio::stats::TimeHistogram;
use crate::dsp::settings::AiVoice;
use crate::dsp::{FRAME, Frame};

/// Số khung NineVox chờ sidecar: gửi khung `k` thì nhận về khung `k - LEAD`. Micro thỉnh thoảng giao hai khung một lượt,
/// nên một khung là chưa đủ dù sidecar xong trong 1 ms.
pub const LEAD: u64 = 2;
/// Số khung mỗi ring giữ được.
pub const SLOTS: u64 = 16;
/// Mỗi lần gửi lại sau khi ngừng thì số thứ tự nhảy xa hơn cả ring, nên khung cũ còn sót không thể trùng số.
const JUMP: u64 = 4 * SLOTS;

const MAGIC: u32 = u32::from_le_bytes(*b"9VAI");
/// Đổi mỗi khi bố cục vùng nhớ đổi. NineVox và sidecar lệch bản thì không nói chuyện với nhau.
const LAYOUT: u32 = 1;
const BUSY: u64 = u64::MAX;

#[repr(C)]
struct Slot {
    /// Số thứ tự của khung đang chứa; `BUSY` khi đang ghi.
    seq: AtomicU64,
    /// Lúc NineVox gửi khung này đi, theo QPC. Ring ra chép lại để đo cả vòng.
    sent: AtomicU64,
    samples: [AtomicU32; FRAME],
}

#[repr(C)]
struct Ring {
    /// Số thứ tự của khung mới nhất đã ghi xong, cộng 1. 0: chưa có khung nào.
    end: AtomicU64,
    slots: [Slot; SLOTS as usize],
}

impl Ring {
    fn write(&self, seq: u64, sent: u64, frame: &Frame) {
        let slot = &self.slots[(seq % SLOTS) as usize];
        slot.seq.store(BUSY, Relaxed);
        fence(Release);
        slot.sent.store(sent, Relaxed);
        for (cell, x) in slot.samples.iter().zip(frame) {
            cell.store(x.to_bits(), Relaxed);
        }
        slot.seq.store(seq, Release);
        self.end.store(seq + 1, Release);
    }

    /// Lúc gửi của khung `seq`, hoặc `None` nếu ring không giữ đúng khung đó. `frame` có thể đã bị ghi dở khi trả `None`.
    fn read(&self, seq: u64, frame: &mut Frame) -> Option<u64> {
        let slot = &self.slots[(seq % SLOTS) as usize];
        if slot.seq.load(Acquire) != seq {
            return None;
        }
        let sent = slot.sent.load(Relaxed);
        for (x, cell) in frame.iter_mut().zip(&slot.samples) {
            *x = f32::from_bits(cell.load(Relaxed));
        }
        fence(Acquire);
        (slot.seq.load(Relaxed) == seq).then_some(sent)
    }
}

/// Số đo do sidecar ghi, cho cả khung về trễ mà NineVox không bao giờ thấy.
#[repr(C)]
#[derive(Default)]
pub struct Timing {
    /// Từ lúc NineVox gửi tới lúc sidecar bắt đầu làm khung đó.
    pub wake: TimeHistogram,
    /// Riêng phần engine xử lý một khung.
    pub work: TimeHistogram,
    /// Từ lúc NineVox gửi tới lúc khung đã xử lý nằm sẵn trong ring ra.
    pub round_trip: TimeHistogram,
    /// Khung sidecar đã bỏ vì tụt lại.
    pub skipped: AtomicU64,
}

/// Thông số giọng cho engine. Đi qua vùng nhớ chung thay vì pipe, nên kéo thanh trượt không bao giờ phải chờ sidecar.
#[repr(C)]
#[derive(Default)]
struct VoiceCell {
    /// Lẻ khi đang ghi.
    version: AtomicU32,
    words: [AtomicU32; 5],
}

impl VoiceCell {
    fn write(&self, v: &AiVoice) {
        let version = self.version.load(Relaxed);
        self.version.store(version.wrapping_add(1), Relaxed);
        fence(Release);
        let words = [
            v.speaker.into(),
            v.pitch.to_bits(),
            v.formant.to_bits(),
            v.intonation.to_bits(),
            v.neighbors.into(),
        ];
        for (cell, word) in self.words.iter().zip(words) {
            cell.store(word, Relaxed);
        }
        self.version.store(version.wrapping_add(2), Release);
    }

    /// Bản mới hơn `seen`, nếu có và không bị ghi dở.
    fn read(&self, seen: &mut u32) -> Option<AiVoice> {
        let version = self.version.load(Acquire);
        if version == *seen || version % 2 == 1 {
            return None;
        }
        let [speaker, pitch, formant, intonation, neighbors] =
            std::array::from_fn(|i| self.words[i].load(Relaxed));
        fence(Acquire);
        if self.version.load(Relaxed) != version {
            return None;
        }
        *seen = version;
        let mut voice = AiVoice {
            speaker: speaker as u8,
            pitch: f32::from_bits(pitch),
            formant: f32::from_bits(formant),
            intonation: f32::from_bits(intonation),
            neighbors: neighbors as u8,
            ..Default::default()
        };
        voice.sanitize();
        Some(voice)
    }
}

#[repr(C)]
struct Shared {
    magic: AtomicU32,
    layout: AtomicU32,
    /// Khung đầu của lượt gửi hiện tại.
    run: AtomicU64,
    voice: VoiceCell,
    to_engine: Ring,
    from_engine: Ring,
    timing: Timing,
}

/// Giờ QPC và chu kỳ của nó. Hai tiến trình cùng đọc một đồng hồ.
struct Clock(u64);

impl Clock {
    fn new() -> Self {
        let mut frequency = 0;
        // SAFETY: con trỏ tới biến cục bộ; hàm này không lỗi từ Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&raw mut frequency) };
        Self((frequency as u64).max(1))
    }

    fn now() -> u64 {
        let mut ticks = 0;
        // SAFETY: như trên.
        let _ = unsafe { QueryPerformanceCounter(&raw mut ticks) };
        ticks as u64
    }

    fn since(&self, ticks: u64) -> Duration {
        let passed = Self::now().saturating_sub(ticks);
        Duration::from_nanos((u128::from(passed) * 1_000_000_000 / u128::from(self.0)) as u64)
    }
}

/// Vùng nhớ và event. Đóng khi cả hai tiến trình đã buông.
struct Region {
    view: *const Shared,
    mapping: HANDLE,
    wake: HANDLE,
    clock: Clock,
}

// SAFETY: vùng nhớ chỉ chứa atomic và chỉ được đọc/ghi qua `&Shared`; handle của Windows dùng được từ mọi luồng.
unsafe impl Send for Region {}
// SAFETY: như trên.
unsafe impl Sync for Region {}

impl Region {
    fn open(name: &str, create: bool) -> windows::core::Result<Self> {
        let size = size_of::<Shared>();
        let wide = |suffix: &str| -> Vec<u16> {
            let name = format!("{name}{suffix}");
            name.encode_utf16().chain([0]).collect()
        };
        let (audio, wake) = (wide(".audio"), wide(".wake"));
        // SAFETY: hai tên kết thúc bằng NUL và sống suốt các lệnh gọi. `Region` nhận handle ngay khi có nên lỗi giữa
        // chừng vẫn đóng đủ. View dài đúng `size` byte và Windows xóa trắng vùng nhớ mới; mọi trường là atomic nên
        // toàn số 0 là giá trị hợp lệ.
        unsafe {
            let mapping = if create {
                CreateFileMappingW(
                    INVALID_HANDLE_VALUE,
                    None,
                    PAGE_READWRITE,
                    0,
                    size as u32,
                    PCWSTR(audio.as_ptr()),
                )?
            } else {
                OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, PCWSTR(audio.as_ptr()))?
            };
            let mut region = Self {
                view: std::ptr::null(),
                mapping,
                wake: HANDLE::default(),
                clock: Clock::new(),
            };
            region.wake = if create {
                CreateEventW(None, false, false, PCWSTR(wake.as_ptr()))?
            } else {
                let access = EVENT_MODIFY_STATE | SYNCHRONIZATION_SYNCHRONIZE;
                OpenEventW(access, false, PCWSTR(wake.as_ptr()))?
            };
            let view = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, size);
            if view.Value.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            region.view = view.Value.cast::<Shared>();
            Ok(region)
        }
    }

    fn shared(&self) -> &Shared {
        // SAFETY: `open` chỉ trả về khi `view` hợp lệ; nó sống tới `drop`.
        unsafe { &*self.view }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: mỗi thứ do `open` tạo và chỉ đóng một lần, view trước mapping.
        unsafe {
            if !self.view.is_null() {
                let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                    Value: self.view.cast_mut().cast(),
                });
            }
            for handle in [self.wake, self.mapping] {
                if !handle.is_invalid() {
                    let _ = CloseHandle(handle);
                }
            }
        }
    }
}

/// Đầu NineVox. Mọi hàm gọi được từ audio thread: không cấp phát, không khóa, không chờ.
pub struct AppEnd {
    region: Region,
    name: String,
}

impl AppEnd {
    /// Tên không đoán trước được và không trùng, để không dính vào vùng nhớ của ai khác. Quyền mặc định của Windows chỉ
    /// cho chính người dùng này mở.
    pub fn create() -> windows::core::Result<Self> {
        let unique = std::collections::hash_map::RandomState::new();
        let unique = std::hash::BuildHasher::hash_one(&unique, Clock::now());
        let name = format!("Local\\NineVox.AI.{}.{unique:016x}", std::process::id());
        let region = Region::open(&name, true)?;
        region.shared().layout.store(LAYOUT, Relaxed);
        region.shared().magic.store(MAGIC, Release);
        Ok(Self { region, name })
    }

    /// Tên để sidecar mở đúng kênh này.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Đổi thông số giọng. Chỉ một luồng được gọi.
    pub fn set_voice(&self, voice: &AiVoice) {
        self.region.shared().voice.write(voice);
    }

    /// Mở một lượt gửi mới, trả về số thứ tự cho khung đầu tiên của nó.
    pub fn begin_run(&self) -> u64 {
        let shared = self.region.shared();
        let first = shared.to_engine.end.load(Relaxed) + JUMP;
        shared.run.store(first, Relaxed);
        first
    }

    /// Gửi khung `seq` và đánh thức sidecar. Ring đầy thì khung cũ nhất bị ghi đè.
    pub fn send(&self, seq: u64, frame: &Frame) {
        let shared = self.region.shared();
        shared.to_engine.write(seq, Clock::now(), frame);
        // SAFETY: event còn mở. SetEvent không chờ ai.
        let _ = unsafe { SetEvent(self.region.wake) };
    }

    /// Khung `seq` đã xử lý, nếu đã xong. `false`: chưa xong, hoặc đã bị ghi đè; `frame` khi đó không dùng được.
    pub fn receive(&self, seq: u64, frame: &mut Frame) -> bool {
        self.region.shared().from_engine.read(seq, frame).is_some()
    }

    /// Số khung đã gửi và đã nhận, tính theo số thứ tự. Không đổi nghĩa là bên đó đang đứng.
    pub fn progress(&self) -> (u64, u64) {
        let shared = self.region.shared();
        (
            shared.to_engine.end.load(Relaxed),
            shared.from_engine.end.load(Relaxed),
        )
    }

    pub fn timing(&self) -> &Timing {
        &self.region.shared().timing
    }
}

/// Việc sidecar nhận được sau một lần chờ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub seq: u64,
    sent: u64,
    /// Số khung vừa bỏ qua để đuổi kịp.
    pub skipped: u64,
}

/// Đầu sidecar.
pub struct EngineEnd {
    region: Region,
    next: u64,
    voice: u32,
}

impl EngineEnd {
    /// Mở kênh mà NineVox đã tạo. Lỗi nếu không có, hoặc thuộc phiên bản khác.
    pub fn open(name: &str) -> Result<Self, String> {
        let region = Region::open(name, false).map_err(|e| e.message())?;
        let shared = region.shared();
        if shared.magic.load(Acquire) != MAGIC || shared.layout.load(Relaxed) != LAYOUT {
            return Err("layout".into());
        }
        // Bắt đầu từ khung mới nhất: khung gửi trước khi sidecar sẵn sàng đã quá hạn.
        let next = shared.to_engine.end.load(Acquire);
        Ok(Self {
            region,
            next,
            voice: 0,
        })
    }

    /// Thông số giọng, nếu vừa đổi.
    pub fn voice(&mut self) -> Option<AiVoice> {
        self.region.shared().voice.read(&mut self.voice)
    }

    /// Khung kế tiếp cần xử lý. Chờ tối đa `timeout`; `None` nếu chưa có.
    pub fn take(&mut self, timeout: Duration, frame: &mut Frame) -> Option<Work> {
        let ring = &self.region.shared().to_engine;
        let mut end = ring.end.load(Acquire);
        if end <= self.next {
            let ms = timeout.as_millis() as u32;
            // SAFETY: event còn mở suốt đời `region`.
            if unsafe { WaitForSingleObject(self.region.wake, ms) } != WAIT_OBJECT_0 {
                return None;
            }
            end = ring.end.load(Acquire);
            if end <= self.next {
                return None;
            }
        }
        // Quãng nhảy giữa hai lượt gửi không phải là khung bị bỏ.
        let run = self.region.shared().run.load(Relaxed);
        self.next = self.next.max(run.min(end - 1));
        // Tụt lại tới mức kết quả sẽ quá hạn: làm khung mới nhất thay vì làm nốt những khung không ai còn chờ.
        let behind = end - self.next;
        let skipped = if behind > LEAD { behind - 1 } else { 0 };
        let seq = self.next + skipped;
        self.next = seq + 1;
        let sent = ring.read(seq, frame)?;
        let timing = &self.region.shared().timing;
        timing.skipped.fetch_add(skipped, Relaxed);
        timing.wake.add(self.region.clock.since(sent));
        Some(Work { seq, sent, skipped })
    }

    /// Trả khung đã xử lý. `spent` là phần engine chạy.
    pub fn give(&self, work: Work, frame: &Frame, spent: Duration) {
        let shared = self.region.shared();
        shared.from_engine.write(work.seq, work.sent, frame);
        shared.timing.work.add(spent);
        shared
            .timing
            .round_trip
            .add(self.region.clock.since(work.sent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::ZERO;

    fn pair() -> (AppEnd, EngineEnd) {
        let app = AppEnd::create().unwrap();
        let engine = EngineEnd::open(app.name()).unwrap();
        (app, engine)
    }

    fn frame(v: u64) -> Frame {
        std::array::from_fn(|n| v as f32 + n as f32 / 1000.0)
    }

    /// Một bước của sidecar: nhận, đổi dấu, trả.
    fn step(engine: &mut EngineEnd) -> Option<u64> {
        let mut x = [0.0; FRAME];
        let work = engine.take(SOON, &mut x)?;
        engine.give(work, &x.map(|v| -v), Duration::from_micros(10));
        Some(work.seq)
    }

    #[test]
    fn frames_come_back_in_order_with_their_own_number() {
        let (app, mut engine) = pair();
        let start = app.begin_run();
        let mut out = [0.0; FRAME];
        for k in 0..100 {
            app.send(start + k, &frame(k));
            assert_eq!(step(&mut engine), Some(start + k));
            if k >= LEAD {
                assert!(app.receive(start + k - LEAD, &mut out));
                assert_eq!(out, frame(k - LEAD).map(|v| -v));
            }
        }
        assert_eq!(
            step(&mut engine),
            None,
            "hết việc thì không làm lại khung cũ"
        );
        assert_eq!(app.timing().skipped.load(Relaxed), 0);
        assert_eq!(app.timing().work.count(), 100);
    }

    /// Ring rỗng: chưa có gì thì không nhận được gì, kể cả khung số 0 khi vùng nhớ còn toàn số 0.
    #[test]
    fn an_empty_ring_gives_nothing() {
        let (app, mut engine) = pair();
        let mut out = [0.0; FRAME];
        assert!(!app.receive(app.begin_run(), &mut out));
        assert_eq!(engine.take(SOON, &mut out), None);
        let t = std::time::Instant::now();
        assert_eq!(engine.take(Duration::from_millis(30), &mut out), None);
        assert!(
            t.elapsed() >= Duration::from_millis(25),
            "chờ, không quay vòng"
        );
    }

    /// Ring đầy: sidecar ngủ quên thì khi dậy nhảy tới khung mới nhất, và NineVox không bao giờ nhận tiếng cũ.
    #[test]
    fn a_full_ring_drops_the_oldest_frames() {
        let (app, mut engine) = pair();
        let start = app.begin_run();
        let mut out = [0.0; FRAME];
        for k in 0..1000 {
            app.send(start + k, &frame(k));
            assert!(k < LEAD || !app.receive(start + k - LEAD, &mut out));
        }
        assert_eq!(step(&mut engine), Some(start + 999));
        assert_eq!(app.timing().skipped.load(Relaxed), 999);
        assert_eq!(step(&mut engine), None);
        app.send(start + 1000, &frame(1000));
        assert_eq!(step(&mut engine), Some(start + 1000), "nối tiếp ngay");
        assert!(app.receive(start + 999, &mut out));
        assert!(!app.receive(start + 998, &mut out), "khung bỏ là mất hẳn");
    }

    /// Chậm đều đều hơn nhịp: số khung chờ luôn bị chặn, nên trễ không dồn lên.
    #[test]
    fn a_slow_engine_never_builds_up_latency() {
        let (app, mut engine) = pair();
        let start = app.begin_run();
        for k in 0..500 {
            app.send(start + k, &frame(k));
            if k % 3 == 2 {
                let seq = step(&mut engine).unwrap();
                assert!(start + k - seq <= LEAD, "{}", start + k - seq);
            }
        }
        assert!(app.timing().skipped.load(Relaxed) > 300);
    }

    /// Ngừng gửi rồi gửi lại: khung của lượt trước không lọt vào lượt sau, và không bị tính là khung mất.
    #[test]
    fn a_new_run_never_matches_old_frames() {
        let (app, mut engine) = pair();
        let start = app.begin_run();
        for k in 0..20 {
            app.send(start + k, &frame(k));
            step(&mut engine);
        }
        let again = app.begin_run();
        let mut out = [0.0; FRAME];
        for k in 0..SLOTS {
            assert!(!app.receive(again + k, &mut out));
        }
        app.send(again, &frame(7));
        assert_eq!(step(&mut engine), Some(again));
        assert_eq!(app.timing().skipped.load(Relaxed), 0);
    }

    /// Hai luồng cùng chạy hết tốc lực: khung nào nhận được cũng nguyên vẹn.
    #[test]
    fn a_reader_never_sees_a_half_written_frame() {
        let (app, mut engine) = pair();
        let start = app.begin_run();
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut x = [0.0; FRAME];
                while !stop.load(Relaxed) {
                    if let Some(work) = engine.take(Duration::from_millis(1), &mut x) {
                        assert!(x.iter().all(|v| *v == x[0]), "khung vào bị xé");
                        engine.give(work, &x, Duration::ZERO);
                    }
                }
            });
            let (mut out, mut got) = ([0.0; FRAME], 0);
            for k in 0..50_000 {
                app.send(start + k, &[(k % 1000) as f32; FRAME]);
                for back in 0..SLOTS.min(k) {
                    if app.receive(start + k - back, &mut out) {
                        assert!(out.iter().all(|v| *v == ((k - back) % 1000) as f32));
                        got += 1;
                    }
                }
            }
            stop.store(true, Relaxed);
            assert!(got > 0);
        });
    }

    #[test]
    fn voice_settings_arrive_once_and_checked() {
        let (app, mut engine) = pair();
        assert_eq!(engine.voice(), None);
        let voice = AiVoice {
            speaker: 200,
            pitch: 12.5,
            formant: -1.5,
            intonation: 0.5,
            neighbors: 4,
            ..Default::default()
        };
        app.set_voice(&voice);
        assert_eq!(engine.voice(), Some(voice));
        assert_eq!(engine.voice(), None, "không đổi thì không báo lại");
        app.set_voice(&AiVoice {
            pitch: f32::NAN,
            ..voice
        });
        assert_eq!(engine.voice().unwrap().pitch, 0.0);
    }

    #[test]
    fn channels_are_private_and_checked() {
        assert!(EngineEnd::open("Local\\NineVox.AI.khong-co").is_err());
        let (a, b) = (AppEnd::create().unwrap(), AppEnd::create().unwrap());
        assert_ne!(a.name(), b.name());
        a.region.shared().layout.store(LAYOUT + 1, Relaxed);
        assert!(EngineEnd::open(a.name()).is_err(), "khác phiên bản");
        assert!(EngineEnd::open(b.name()).is_ok());
    }
}
