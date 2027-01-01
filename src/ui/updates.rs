//! Thẻ Cập nhật trong Cài đặt và hộp xác nhận tải. Mất mạng hay chưa có bản phát hành là chuyện thường, nên không có gì ở
//! đây dùng màu lỗi hay thông báo nổi.

use eframe::egui::{self, Color32, Ui};

use super::icons::Icon;
use super::theme::pal;
use super::widgets::{Look, button, card, fact, gauge, hint, icon, strong};
use super::{Dialog, NineVoxApp, cancel_button};
use crate::i18n::{t, tf};
use crate::platform::system;
use crate::update::{self, Download, REPOSITORY, Status, Trouble, Version};

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

/// "vừa xong", "5 phút trước"…
fn ago(seconds: u64) -> String {
    let (minutes, hours, days) = (seconds / 60, seconds / 3600, seconds / 86_400);
    match (days, hours, minutes) {
        (0, 0, 0) => t!("vừa xong", "just now").into(),
        (0, 0, 1) => t!("1 phút trước", "1 minute ago").into(),
        (0, 0, n) => tf!("{n} phút trước", "{n} minutes ago"),
        (0, 1, _) => t!("1 giờ trước", "1 hour ago").into(),
        (0, n, _) => tf!("{n} giờ trước", "{n} hours ago"),
        (1, ..) => t!("1 ngày trước", "1 day ago").into(),
        (n, ..) => tf!("{n} ngày trước", "{n} days ago"),
    }
}

/// Dấu, chữ và màu của một trạng thái.
fn row(ui: &mut Ui, symbol: Icon, text: &str, color: Color32) {
    ui.horizontal(|ui| {
        icon(ui, symbol, 17.0, color);
        ui.add(egui::Label::new(text).wrap());
    });
}

impl NineVoxApp {
    pub(super) fn update_card(&mut self, ui: &mut Ui) {
        let title = t!("Cập nhật", "Updates");
        card(ui, Icon::Refresh, title, |ui| {
            let current = Version::current();
            fact(
                ui,
                t!("Đang dùng", "Installed"),
                tf!("NineVox {current}", "NineVox {current}"),
            );
            self.update_status(ui);
            let status = self.updates.status();
            let newer = self.updates.newer().cloned();
            if let Some(release) = &newer {
                ui.horizontal_wrapped(|ui| {
                    let open = t!("Mở trang phát hành", "Open release page");
                    if button(ui, Look::Primary, Icon::Open, open).clicked()
                        && let Err(e) = system::open_url(&release.page())
                    {
                        self.toast(e, true);
                    }
                    let idle = !matches!(self.updates.download(), Download::Running(_));
                    if release.package().is_some() && idle {
                        let download = t!("Tải về…", "Download…");
                        if button(ui, Look::Normal, Icon::Import, download).clicked() {
                            self.dialog = Some(Dialog::DownloadUpdate);
                        }
                    }
                });
            }
            self.download_status(ui);
            ui.add_enabled_ui(status != Status::Checking, |ui| {
                let look = if newer.is_some() {
                    Look::Normal
                } else {
                    Look::Primary
                };
                let check = t!("Kiểm tra cập nhật", "Check for update");
                if button(ui, look, Icon::Refresh, check).clicked() {
                    self.updates.check(update::now());
                }
            });
            hint(
                ui,
                t!(
                    "NineVox tự kiểm tra khi mở, nhiều nhất một lần mỗi 24 giờ. Chỉ tải khi bạn bấm, và không bao giờ tự cài.",
                    "NineVox checks when it opens, at most once every 24 hours. It only downloads when you ask, and never installs anything by itself."
                ),
            );
        });
    }

    fn update_status(&self, ui: &mut Ui) {
        let p = pal(ui.ctx());
        let status = self.updates.status();
        let newer = self.updates.newer();
        if let Some(release) = newer {
            let version = release.version();
            ui.horizontal(|ui| {
                icon(ui, Icon::Star, 17.0, p.accent_text);
                let text = tf!("Có bản mới {version}", "Version {version} is available");
                ui.label(strong(text, 15.0));
            });
        }
        match status {
            Status::Checking => row(ui, Icon::Clock, t!("Đang kiểm tra…", "Checking…"), p.weak),
            Status::Latest => row(
                ui,
                Icon::Check,
                t!("Đã là bản mới nhất", "You have the latest version"),
                p.good,
            ),
            Status::Newer => {}
            Status::Never => row(
                ui,
                Icon::Clock,
                t!("Chưa kiểm tra lần nào", "Not checked yet"),
                p.weak,
            ),
            Status::NoRelease => row(
                ui,
                Icon::Info,
                t!(
                    "Chưa có bản phát hành nào trên mạng",
                    "No release has been published yet"
                ),
                p.weak,
            ),
            Status::Unreachable => row(
                ui,
                Icon::Info,
                t!(
                    "Chưa hỏi được GitHub. Xem lại mạng rồi thử lại sau.",
                    "Could not reach GitHub. Check your connection and try again later."
                ),
                p.weak,
            ),
        }
        if status != Status::Checking
            && let Some(since) = self.updates.since_check(update::now())
        {
            let ago = ago(since);
            hint(ui, tf!("Kiểm tra lần cuối: {ago}", "Last checked: {ago}"));
        }
    }

    fn download_status(&mut self, ui: &mut Ui) {
        let p = pal(ui.ctx());
        match self.updates.download() {
            Download::None => {}
            Download::Running(part) => {
                let percent = format!("{:.0} %", part * 100.0);
                let label = t!("Đang tải…", "Downloading…");
                gauge(ui, label, Some((part, percent)), p.accent);
                if cancel_button(ui) {
                    self.updates.stop_download();
                }
                ui.ctx().request_repaint();
            }
            Download::Done(saved) => {
                let name = saved.path.file_name().unwrap_or_default().to_string_lossy();
                let (symbol, color, text) = if saved.verified {
                    (
                        Icon::Check,
                        p.good,
                        tf!(
                            "Đã tải {name}, khớp mã SHA-256",
                            "Downloaded {name}; its SHA-256 matches"
                        ),
                    )
                } else {
                    (
                        Icon::Warning,
                        p.warn,
                        tf!(
                            "Đã tải {name}. Bản phát hành không kèm mã SHA-256 nên chưa kiểm tra được file.",
                            "Downloaded {name}. The release has no SHA-256 file, so the download could not be verified."
                        ),
                    )
                };
                row(ui, symbol, &text, color);
                hint(
                    ui,
                    t!(
                        "Để cài: thoát NineVox rồi giải nén đè lên thư mục đang dùng. Cấu hình của bạn được giữ nguyên.",
                        "To install: exit NineVox, then extract the file over your current folder. Your settings are kept."
                    ),
                );
                let folder = saved.path.parent().map(Into::into);
                let folder: std::path::PathBuf = folder.unwrap_or_default();
                let open = t!("Mở thư mục", "Open folder");
                if button(ui, Look::Normal, Icon::Folder, open).clicked()
                    && let Err(e) = system::open_folder(&folder)
                {
                    self.toast(e, true);
                }
            }
            Download::Failed(trouble) => {
                let text = match trouble {
                    Trouble::Mismatch => t!(
                        "File tải về không khớp mã SHA-256 nên đã bị xóa. Hãy thử tải lại.",
                        "The download did not match its SHA-256, so it was deleted. Try again."
                    )
                    .to_owned(),
                    Trouble::BadChecksum => t!(
                        "Không đọc được file .sha256 của bản phát hành nên chưa tải gì.",
                        "The release's .sha256 file could not be read, so nothing was downloaded."
                    )
                    .to_owned(),
                    Trouble::Disk(e) => {
                        tf!("Không ghi được file: {e}", "Could not save the file: {e}")
                    }
                    Trouble::Unreachable | Trouble::Stopped => t!(
                        "Chưa tải được. Xem lại mạng rồi thử lại sau.",
                        "The download did not finish. Check your connection and try again later."
                    )
                    .to_owned(),
                };
                row(ui, Icon::Warning, &text, p.warn);
            }
        }
    }

    /// Trả về `true` khi hộp thoại đã xong.
    pub(super) fn confirm_download(&mut self, ui: &mut Ui) -> bool {
        let Some(release) = self.updates.newer() else {
            return true;
        };
        let Some(package) = release.package() else {
            return true;
        };
        let version = release.version();
        let title = tf!("Tải NineVox {version}?", "Download NineVox {version}?");
        ui.label(strong(title, 17.0));
        fact(ui, "File", package.name.as_str());
        fact(ui, t!("Dung lượng", "Size"), megabytes(package.bytes));
        fact(ui, t!("Từ", "From"), format!("github.com/{REPOSITORY}"));
        fact(
            ui,
            "SHA-256",
            if package.has_checksum {
                t!(
                    "có, kiểm tra ngay khi tải xong",
                    "included, checked after the download"
                )
            } else {
                t!("bản phát hành không kèm", "not included in this release")
            },
        );
        hint(
            ui,
            t!(
                "File được để trong thư mục updates của NineVox. NineVox không tự cài.",
                "The file goes into NineVox's updates folder. NineVox does not install it for you."
            ),
        );
        ui.horizontal(|ui| {
            let download = t!("Tải về", "Download");
            let download = button(ui, Look::Primary, Icon::Import, download).clicked();
            if download {
                self.updates.start_download();
            }
            cancel_button(ui) || download
        })
        .inner
    }
}
