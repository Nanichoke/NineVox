//! Phần thân của `ninevox-beatrice.exe`. Tiến trình này không mở micro, loa hay CABLE: tiếng chỉ đi qua bộ nhớ chung.
//!
//! Điều khiển đi qua stdin/stdout, mỗi dòng một JSON. Đây là pipe ẩn danh mà chỉ NineVox và tiến trình con này giữ, nên
//! không có tên để tiến trình khác chen vào như named pipe. NineVox đóng, hoặc chết, thì stdin đóng theo và sidecar thoát.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Console::{STD_OUTPUT_HANDLE, SetStdHandle};
use windows::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::core::w;

use super::engine::{self, Info};
use super::ipc::EngineEnd;
use super::{AiSetup, Problem};
use crate::audio::engine::ThreadPriority;
use crate::dsp::FRAME;
use crate::dsp::settings::AiVoice;

/// Dòng dài hơn mức này không phải của NineVox.
pub const MAX_LINE: u64 = 16 << 10;

/// Lệnh duy nhất, gửi một lần sau khi mở.
#[derive(Debug, Serialize, Deserialize)]
pub struct Load {
    pub setup: AiSetup,
    pub voice: AiVoice,
    /// Xem `engine::load`.
    pub test_plugin: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "event")]
pub enum Event {
    /// Kênh tiếng đã mở; đang chờ lệnh.
    Hello {
        version: String,
    },
    Ready {
        info: Info,
        /// Thời gian giữa của một khung lúc chạy thử, µs.
        rehearsal_us: f32,
    },
    Failed {
        problem: Problem,
    },
}

fn exit_now(code: u32) -> ! {
    // SAFETY: tự kết thúc chính mình. Không dùng `exit`: nó chờ các DLL dọn dẹp, và plugin bị treo sẽ giữ tiến trình lại.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), code) };
    std::process::abort()
}

fn say(out: &mut File, event: &Event) {
    let line = serde_json::to_string(event).unwrap_or_default() + "\n";
    // NineVox không còn ở đầu kia thì không còn việc gì để làm.
    if out.write_all(line.as_bytes()).is_err() {
        exit_now(0);
    }
}

/// `channel`: tên kênh tiếng do NineVox tạo.
pub fn run(channel: Option<String>) -> ! {
    // SAFETY: chỉ đặt cờ của chính tiến trình: khi crash thì chết ngay, không hiện hộp thoại chờ người bấm.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    let stdout = std::io::stdout().as_raw_handle();
    if stdout.is_null() {
        exit_now(2);
    }
    // SAFETY: handle stdout còn mở và từ đây chỉ `out` dùng. Gỡ nó khỏi tiến trình trước khi nạp plugin, để chữ mà plugin
    // tự in ra không lẫn vào đường điều khiển.
    let mut out = unsafe {
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, Default::default());
        File::from_raw_handle(stdout)
    };
    let Some(mut channel) = channel.and_then(|name| EngineEnd::open(&name).ok()) else {
        let problem = Problem::SidecarMismatch;
        say(&mut out, &Event::Failed { problem });
        exit_now(3);
    };
    let version = env!("CARGO_PKG_VERSION").into();
    say(&mut out, &Event::Hello { version });

    let mut stdin = BufReader::new(std::io::stdin());
    let mut line = String::new();
    let _ = stdin.by_ref().take(MAX_LINE).read_line(&mut line);
    let Ok(load) = serde_json::from_str::<Load>(&line) else {
        exit_now(4);
    };
    std::thread::spawn(move || {
        // Chỉ còn một việc: biết lúc nào NineVox buông đầu kia.
        let _ = std::io::copy(&mut stdin, &mut std::io::sink());
        exit_now(0);
    });

    // SAFETY: gọi một lần trên luồng này; plugin được tạo ở đây và COM không bao giờ bị đóng trước khi tiến trình kết thúc.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let loaded = engine::load(&load.setup, &load.voice, load.test_plugin);
    let (mut engine, info) = match loaded {
        Ok(loaded) => loaded,
        Err(problem) => {
            say(&mut out, &Event::Failed { problem });
            exit_now(5);
        }
    };
    let audio = std::thread::spawn(move || {
        let _priority = ThreadPriority::acquire(w!("Pro Audio"));
        match engine::rehearse(&mut *engine) {
            Ok(typical) => {
                let rehearsal_us = typical.as_secs_f32() * 1e6;
                say(&mut out, &Event::Ready { info, rehearsal_us });
            }
            Err(problem) => {
                say(&mut out, &Event::Failed { problem });
                exit_now(6);
            }
        }
        let mut frame = [0.0; FRAME];
        loop {
            if let Some(voice) = channel.voice() {
                engine.set_voice(&voice);
            }
            let Some(work) = channel.take(Duration::from_millis(100), &mut frame) else {
                continue;
            };
            let started = Instant::now();
            // Khung hỏng thì không trả: NineVox coi như trễ hẹn và tự chuyển sang tiếng dự phòng.
            if engine.process(&mut frame) {
                channel.give(work, &frame, started.elapsed());
            }
        }
    });
    let _: Result<(), _> = audio.join();
    // Luồng tiếng chỉ kết thúc khi panic.
    exit_now(7)
}
