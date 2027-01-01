//! NineVox: micro thật -> khử noise, EQ, dynamics -> CABLE Input.

pub mod ai;
pub mod audio;
pub mod chords;
pub mod config;
pub mod dsp;
pub mod hotkey;
pub mod i18n;
pub mod logging;
pub mod logo;
pub mod meters;
pub mod platform;
pub mod profile;
pub mod recording;
pub mod renderer;
pub mod session;
pub mod setup;
pub mod soundtest;
pub mod ui;
pub mod undo;
pub mod update;

#[cfg(test)]
mod test_util {
    use std::path::PathBuf;

    /// Thư mục tạm riêng cho một test, nằm trong `target/` và tự xóa khi xong.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new(name: &str) -> Self {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("test-tmp")
                .join(format!("{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
