# Bàn giao NineVox

Dành cho người hoặc AI tiếp tục dự án. Viết cho bản 0.6.1, ngày 01/01/2027. [README.md](README.md) có đủ cách dùng và các số đo; file này chỉ nói những gì cần biết
trước khi sửa mã.

*English: this is the maintainer's guide, in Vietnamese like the code comments. The code, `cargo test`, and the README tables are enough to get started.*

## Tổng quan

App Windows viết bằng Rust 2024, giao diện egui/eframe trên DirectX 12, âm thanh WASAPI:

```text
micro -> [luồng thu] -> DSP 48 kHz mono, khung 10 ms -> [luồng phát] -> CABLE Input -> Discord / OBS
                          |                                  \-> nhánh nghe thử -> tai nghe
                          \-> bộ nhớ chung -> ninevox-beatrice.exe -> plugin VST3 do người dùng tự tải
```

- `src/audio/`: luồng WASAPI, resampler bù lệch đồng hồ, nhánh nghe thử. Không được cấp phát, khóa, ghi file hay log trong luồng này; `tests/realtime.rs` kiểm tra.
- `src/dsp/`: khử noise, gate, EQ, compressor, limiter, đổi giọng. Mọi thay đổi thông số đều được làm mượt để không click.
- `src/ai/` và `src/bin/ninevox-beatrice.rs`: giọng nữ AI chạy trong tiến trình riêng. Engine treo hay hỏng thì đường tiếng vẫn chạy bằng tiếng dự phòng.
- `src/session.rs`: toàn bộ trạng thái app, không phụ thuộc giao diện. Muốn thêm chức năng thì bắt đầu ở đây.
- `src/config.rs`: cấu hình JSON có version (đang là 6), migration từ 0.1, 8 bản chụp để khôi phục.
- `src/update.rs`: hỏi GitHub Releases, tải và so SHA-256. Hằng số `REPOSITORY` là nơi phát hành.
- `src/ui.rs`, `src/ui/`: `desk.rs` là màn hình chính, `console.rs` là các nút ở mép bàn, mỗi trang một file, màu chỉ lấy từ `theme::Palette`.
- `src/platform/`: tray, phím tắt, kính mờ, HTTPS (WinHTTP), SHA-256 (CNG).

Bảng đầy đủ nằm ở mục [Cấu trúc](README.md#cấu-trúc) của README.

## Build và test

Cần Rust 1.95 trở lên, toolchain `x86_64-pc-windows-msvc`.

```powershell
cargo fmt --check
cargo test
cargo build --release
powershell -ExecutionPolicy Bypass -File package.ps1   # file zip và .sha256 trong target\dist
```

- NineVox đang mở thì khóa `target\release\ninevox.exe`. Thoát app, hoặc đặt `CARGO_TARGET_DIR` sang thư mục khác.
- App chạy từ `target\` dùng `data\` ở thư mục project. Đặt `NINEVOX_DATA_DIR` để thử mà không chạm vào cấu hình thật. Mỗi lúc chỉ chạy được một NineVox.
- Test giao diện (`src/ui/tests.rs`) chạy không cần cửa sổ: kiểm tra chữ không bị cắt hay đè ở nhiều cỡ cửa sổ, cả hai ngôn ngữ. Test không ra mạng.
- `cargo run --release --example screenshots -- desk` chụp giao diện; các chế độ khác ghi trong README. Các example còn lại đo trên thiết bị thật và phát tiếng ra thiết bị:
  đọc phần đầu file trước khi chạy.

## Quyết định quan trọng

| Quyết định | Lý do |
|---|---|
| Không kèm Beatrice, model hay VB-CABLE trong mã, test hay bản phát hành | Chưa được phép phân phối. Test dùng plugin giả `examples/fake_vst3.rs` |
| Giọng AI ở tiến trình riêng | Plugin của bên thứ ba hỏng thì không kéo sập đường tiếng |
| Không tự Start, không tự cài bản mới, không tự tick điều khoản của bên thứ ba | Người dùng quyết định khi nào mic chạy và cài gì |
| App chỉ ra mạng để hỏi bản mới, nhiều nhất một lần mỗi 24 giờ | Không có telemetry. Không dùng địa chỉ nào do máy chủ trả về |
| HTTPS và SHA-256 dùng API có sẵn của Windows | Không thêm thư viện mạng |
| Mọi câu chữ viết bằng `t!`, `tf!`, `text!` với cả hai ngôn ngữ | Thiếu một câu là không biên dịch được |
| `package.ps1` build riêng với `crt-static` và `remap-path-prefix` | Chạy được trên máy chưa có Visual C++ Redistributable, và exe không chứa đường dẫn máy build |

Đổi cấu trúc cấu hình thì phải tăng version, viết migration và thêm test với file cũ trong `tests/data`. Cấu hình của người dùng không được mất.

## Việc còn dở

- **Giấy phép Beatrice:** chưa có đồng ý nào. Trước khi có, không phân phối engine, model hay `beatrice.lib`, và không bỏ các câu nói rõ điều đó.
- **Chờ người nghe thật:** chất giọng đổi, tiếng Việt qua giọng AI, và cuộc gọi Discord dài. Danh sách nằm ở [Checklist kiểm tra](README.md#checklist-kiểm-tra).
- **Chữ ký số** cho file exe, để SmartScreen không cảnh báo.
- **Chưa thử:** Windows 10, Windows ARM. Mọi số đo đến từ một máy Windows 11.
- Chưa có CI, và chưa thử `cargo test` trên máy không có thiết bị âm thanh.

Giới hạn khi dùng nằm ở mục [Giới hạn đã biết](README.md#giới-hạn-đã-biết).

## Khi sửa

- Comment và log bằng tiếng Việt, tên trong mã bằng tiếng Anh, câu chữ trên giao diện ngắn và cả hai ngôn ngữ.
- Không commit `data\`, `logs\`, `recordings\`, ảnh có tên thiết bị, hay file của engine và model. `.gitignore` đã chặn sẵn.
- Đổi thư viện thì cập nhật `THIRD-PARTY-NOTICES.md` và chạy `python tools/third-party-licenses.py`.
- Phát hành theo mục [Phát hành một bản](README.md#phát-hành-một-bản).
