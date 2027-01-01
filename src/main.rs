// Bản release không mở kèm cửa sổ console.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::Cell;
use std::process::ExitCode;
use std::sync::Arc;

use eframe::egui;
use ninevox::i18n::{self, t, tf};
use ninevox::logo::{self, LogoState, rasterize};
use ninevox::platform::dialog::show_error;
use ninevox::platform::http::Internet;
use ninevox::platform::instance::InstanceLock;
use ninevox::platform::shell::show_running_instance;
use ninevox::platform::system::{SystemLook, TRAY_ARG};
use ninevox::renderer::Attempt;
use ninevox::ui::{Launch, MIN_WINDOW_SIZE, NineVoxApp, WINDOW_SIZE};
use ninevox::{config, logging};

/// Bản release không có console, nên một panic ở luồng chính sẽ làm app biến mất không lời nào.
fn report_panics() {
    let main = std::thread::current().id();
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        logging::log(&format!("Lỗi nội bộ: {info}"));
        if std::thread::current().id() == main {
            let _ = show_error(&tf!(
                "NineVox gặp lỗi và phải đóng.\n\n{info}\n\n{}",
                "NineVox ran into an error and has to close.\n\n{info}\n\n{}",
                try_opaque()
            ))
            .join();
        }
        default(info);
    }));
}

fn try_opaque() -> &'static str {
    t!(
        "Nếu lỗi lặp lại, hãy đóng hộp thoại này rồi mở app không dùng nền trong suốt:\n\
         ninevox.exe --opaque\n\n\
         Chi tiết nằm trong logs\\ninevox.log.",
        "If this keeps happening, close this dialog and open the app without transparency:\n\
         ninevox.exe --opaque\n\n\
         Details are in logs\\ninevox.log."
    )
}

fn main() -> ExitCode {
    // Phải đứng trước mọi thứ khác: instance thứ hai không được chạm vào log, cấu hình hay mic.
    let Some(lock) = InstanceLock::acquire(InstanceLock::NAME) else {
        show_running_instance();
        return ExitCode::SUCCESS;
    };
    // Không ghi được log thì app vẫn chạy.
    let _ = logging::init(&config::logs_dir());
    logging::log(&format!("Mở NineVox {}", env!("CARGO_PKG_VERSION")));
    report_panics();

    let has_arg = |name: &str| std::env::args().any(|arg| arg == name);
    let opaque = has_arg("--opaque");
    const ICON: usize = 64;
    let look = SystemLook::read();
    let app = config::Config::peek_app(&config::config_path());
    i18n::set_lang(app.language.resolve());
    let bars = logo::bars(app.accent, look.light_taskbar);
    let icon = egui::IconData {
        rgba: rasterize(LogoState::Running, ICON, &bars, [0; 3]),
        width: ICON as u32,
        height: ICON as u32,
    };
    // App chỉ được tạo sau khi đồ họa đã sẵn sàng, nên thử lại không mở thiết bị âm thanh hai lần.
    let created = Cell::new(false);
    let mut failure = String::new();
    for attempt in Attempt::plan(opaque) {
        let mut options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size(WINDOW_SIZE)
                .with_min_inner_size(MIN_WINDOW_SIZE)
                .with_icon(icon.clone()),
            centered: true,
            ..Default::default()
        };
        let launch = Launch {
            config_path: config::config_path(),
            shell: true,
            hidden: has_arg(TRAY_ARG),
            opaque,
            alpha: attempt.apply(&mut options),
            web: Some(Arc::new(Internet)),
        };
        let result = eframe::run_native(
            "NineVox",
            options,
            Box::new(|cc| {
                created.set(true);
                Ok(Box::new(NineVoxApp::new(cc, launch)))
            }),
        );
        let Err(e) = result else {
            return ExitCode::SUCCESS;
        };
        logging::log(&format!("Đồ họa lỗi ({}): {e}", attempt.describe()));
        failure = e.to_string();
        if created.get() {
            break;
        }
    }
    // Trả khóa trước, để mở lại được trong lúc hộp thoại còn hiện.
    drop(lock);
    let _ = show_error(&tf!(
        "NineVox không mở được cửa sổ bằng DirectX 12.\n\n{failure}\n\n{}",
        "NineVox could not open its window with DirectX 12.\n\n{failure}\n\n{}",
        try_opaque()
    ))
    .join();
    ExitCode::FAILURE
}
