# NineVox 0.6

**Tiếng Việt** · [English](README.en.md)

Khử noise và chỉnh giọng thời gian thực cho micro trên Windows:

```text
Micro thật -> NineVox -> CABLE Input  ~~(VB-CABLE)~~>  CABLE Output -> Discord / OBS / app họp
```

**NineVox xuất tới `CABLE Input` (hoặc `CABLE In 16 Ch`). Trong Discord/OBS, chọn `CABLE Output` làm
microphone.**

![Màn hình chính của NineVox](docs/desk-vi.png)

**[Tải bản mới nhất](https://github.com/Nanichoke/NineVox/releases/latest)** · Windows 11 64-bit · miễn phí, mã nguồn mở theo [giấy phép MIT](LICENSE)

- Khử noise RNNoise, giảm ù, gate, EQ 10 band, compressor và limiter, chạy ngay trên máy của bạn.
- Đổi giọng bằng DSP: giọng trầm và giọng nữ. Giọng nữ AI là phần thử nghiệm, **không kèm engine hay model**; bạn tự tải và tự cấu hình.
- Nghe thử trực tiếp, so sánh A/B, profile, phím tắt, tray, tiếng Việt và tiếng Anh.

### Cài đặt

1. Cài [VB-CABLE](https://vb-audio.com/Cable/) rồi khởi động lại máy. NineVox không kèm và không tự cài VB-CABLE.
2. Tải file `NineVox-…-windows-x64.zip` ở [trang phát hành](https://github.com/Nanichoke/NineVox/releases/latest), giải nén vào một thư mục riêng mà bạn ghi
   được, ví dụ `D:\NineVox`. Đừng để trong `Program Files`: NineVox lưu cấu hình ngay cạnh file exe.
3. Mở `ninevox.exe`, rồi làm theo [Dùng nhanh](#dùng-nhanh).
4. Trong **Discord**: Cài đặt người dùng > Giọng nói & Video > Thiết bị đầu vào, chọn **CABLE Output** và tắt khử noise của Discord (Krisp). Trong **OBS**: thêm nguồn
   Audio Input Capture và chọn **CABLE Output**.

File exe chưa có chữ ký số nên Windows SmartScreen có thể cảnh báo ở lần mở đầu. Hãy chỉ tải từ trang phát hành ở trên, và so mã SHA-256 với file `.sha256` đi kèm nếu muốn
chắc chắn: `Get-FileHash NineVox-0.6.1-windows-x64.zip`.

## Các bản

Bản 0.2 làm lại toàn bộ giao diện, thêm profile, tray và phím tắt. Đường âm thanh, DSP và các giá trị
mặc định giữ nguyên như 0.1. Bản 0.2.1 chuyển phần vẽ cửa sổ sang DirectX 12 để cửa sổ không còn trắng khi
điều khiển từ xa; đường tiếng, cấu hình, profile và phím tắt không đổi. Bản 0.2.2 thêm bảng màu hồng lửa.
Bản 0.2.3 thêm giao diện **tiếng Anh** và gộp màu còn hai lựa chọn: **Theo Windows** và **NineVox**; đường tiếng
và cách vẽ cửa sổ giữ nguyên. Bản 0.2.4 sửa lỗi đặt phím tắt: giữ Ctrl, Alt hoặc Shift trước rồi mới nhấn phím chính.
Bản 0.2.5 cho phép phím tắt có **hai phím chính**, như `Ctrl+U+I`.

Bản 0.3.0 thêm [**nghe thử trực tiếp**](#nghe-thử-trực-tiếp): nghe ngay trong tai nghe đúng tiếng NineVox gửi đi, trong
lúc chỉnh EQ và khử noise. DSP, giá trị mặc định, profile và phím tắt không đổi.

Bản 0.3.1 giảm [độ trễ nghe thử](#độ-trễ-nghe-thử), từ khoảng 80 ms xuống khoảng 65 ms trên máy đã đo. Đường gửi
Discord/OBS không đổi.

Bản 0.3.2 làm [các preset và thanh EQ đơn giản](#eq) mạnh và khác nhau rõ hơn. Thanh bạn đã tự kéo giữ nguyên tiếng khi
[nâng cấp](#nâng-cấp-từ-031), PEQ chỉnh tay (Custom) không đổi. Các phần DSP khác, thiết bị và nghe thử cũng không đổi.

Bản 0.3.3 thêm profile và chỗ ghi [**soundtest bàn phím**](#soundtest-bàn-phím): file WAV 48 kHz 24-bit, không qua khử noise
của NineVox hay của Windows. Tiếng gửi Discord/OBS, EQ, nghe thử và các profile cũ không đổi.

Bản 0.4.0 thêm [**đổi giọng**](#đổi-giọng) bằng DSP: giọng trầm và giọng nữ nhanh, trong trang **Đổi giọng**. Mặc định tắt;
khi tắt, tiếng và độ trễ giống hệt 0.3.3. Thư viện giọng lúc đó chưa có.

Bản 0.4.1 cho **Âm lượng nghe** lên tới **+12 dB** khi [nghe thử](#nghe-thử-trực-tiếp) quá nhỏ. Phần tăng chỉ có ở tai nghe;
tiếng gửi Discord/OBS, bản ghi, Output gain và độ trễ không đổi. Âm lượng bạn đang đặt được giữ nguyên.

Bản 0.5.0 thêm phần nối cho [**giọng nữ AI (thử nghiệm)**](#giọng-nữ-ai-thử-nghiệm): một tiến trình phụ `ninevox-beatrice.exe` chạy
engine tách hẳn khỏi đường tiếng, kèm fallback và số đo. **NineVox không kèm engine hay model.** Khi giọng AI tắt, tiếng và độ trễ
giống 0.4.1.

Bản 0.5.1 mở [**Thư viện giọng**](#thư-viện-giọng) cho giọng nữ AI: giữ nhiều model, mỗi model nhớ giọng và các thanh của riêng nó, đổi
model khi đang nói, và tự tìm lại engine hay model khi ổ đĩa đổi chữ. Thư viện chỉ nhớ đường dẫn, không chép và không xóa model.
Khử noise, EQ, giọng DSP, nghe thử và soundtest không đổi.

Bản 0.6.0 đổi màn hình chính thành [**bàn phòng thu**](#bàn-phòng-thu): bấm vào màn hình, mic, mixer hay bảng giảm tiếng ồn để chỉnh món đó.
Bản này chỉ đổi giao diện: tiếng, độ trễ, profile, thư viện giọng, cấu hình và bốn tổ hợp màu giữ nguyên.

Bản 0.6.1 cho [chỉnh ngay trên bàn](#chỉnh-ngay-trên-bàn): nút tròn trên mic bật tắt đổi giọng, kéo vòng tròn để chỉnh RNNoise, kéo cần gạt để
chỉnh EQ. Mục **Màu** giờ có ba tông [NineVox, Xanh lá và Xanh dương](#bảng-màu), không còn Theo Windows; cuối trang Cài đặt có thẻ [Giới thiệu](#giấy-phép) và [Cập nhật](#cập-nhật). **Start/Stop** nằm ngay trên màn hình của bàn, **Profile** ở góc dưới bên
trái, **Chẩn đoán** ở góc dưới bên phải. Cách xử lý tiếng không đổi.

## Chạy

Bản tải về: mở thẳng `ninevox.exe`. Chạy từ mã nguồn thì cần [Rust](https://rustup.rs/) 1.95 trở lên với MSVC; thoát bản NineVox đang chạy trước (chuột phải
icon tray > **Thoát**), vì Windows khóa file exe đang dùng.

```powershell
cd "<thư mục NineVox>"
cargo run --release
```

Sau khi build, file nằm ở `target\release\ninevox.exe`.

| Tham số | Tác dụng |
|---|---|
| `--tray` | Mở thẳng xuống tray, không hiện cửa sổ |
| `--opaque` | Cửa sổ đặc, không bật kính của Windows. Dùng khi cửa sổ hiện sai: `ninevox.exe --opaque` |

Cài VB-CABLE khi NineVox đang mở thì bấm **Làm mới** ở trang Thiết bị.

## Dùng nhanh

1. Vào **Thiết bị** ở hàng trên cùng, chọn micro và đầu ra. Bấm **Về bàn**, rồi bấm **Start** ở phần dưới của màn hình.
2. Bấm vào chỗ khác trên màn hình để mở **Tổng quan**. Nói bình thường và chỉnh **Input gain** để đỉnh đầu vào ở khoảng -20 tới -6 dB.
3. Bấm **A · Gốc** và **B · Đã xử lý** ở mép bàn, bên trái nút Mute, để so sánh. Hai đường trễ bằng nhau nên không lệch tiếng.
4. **Ghi A/B 10 giây** lưu cùng một đoạn thành hai file `-goc.wav` và `-daxuly.wav`.
5. Chỉnh sai thì bấm nút hoàn tác ở góc trên bên phải hoặc Ctrl+Z. Mỗi lần kéo thanh trượt là một bước.

Nếu Discord đang bật khử noise riêng (Krisp), hãy tắt nó khi đánh giá NineVox: hai bộ khử noise chồng
nhau dễ làm méo giọng.

## Bàn phòng thu

App mở ra ở bàn. Mỗi món trên bàn cho thấy trạng thái thật. Bấm nhãn có dấu **›** của món nào thì mở trang của món đó.

| Món | Cho thấy | Nhãn mở trang |
|---|---|---|
| **Màn hình** ở giữa phía sau | Đang chạy hay đã dừng, mức vào/ra, đường tiếng Mic → Noise → Giọng → EQ → CABLE Output, độ trễ, tải DSP, cảnh báo | **Tổng quan** |
| **Mic** bên trái | Giọng đang chọn và tình trạng của nó | **Đổi giọng** và thư viện giọng |
| **Mixer** ở giữa | Preset, mức của từng band, và đường mờ là đường EQ tổng | **EQ** |
| **Bảng** bên phải mixer | Mức RNNoise, gate và giảm ù | **Giảm tiếng ồn** |

### Chỉnh ngay trên bàn

- **Nút tròn trên mic** bật tắt đổi giọng ngay, với đúng giọng, engine và model đang chọn. Nút tô màu khi giọng đó thật sự đang được gửi đi; đang
  chờ, đang nạp hay có lỗi thì chỉ có viền màu. Bật giọng AI mà còn thiếu engine hoặc model thì bàn báo ngay lý do và người nghe đang nhận
  gì thay vào. Muốn chọn giọng hay sửa lỗi, bấm thẻ **Đổi giọng** dưới mic.
- **Kéo quanh vòng tròn** ở bảng giảm tiếng ồn để chỉnh RNNoise từ 0 tới 100 %. Gate và Giảm ù không đổi. RNNoise đang tắt thì vòng
  khóa; bật lại ở trang **Giảm tiếng ồn**.
- **Kéo cần gạt** lên xuống để chỉnh band EQ, tối đa ±18 dB như trên trang EQ. **Bấm đúp** đưa riêng band đó về 0 dB.

| Cách tinh chỉnh | Vòng RNNoise | Cần gạt EQ |
|---|---|---|
| Lăn chuột khi đang rê ở trên | 2 % mỗi nấc | 0,5 dB mỗi nấc |
| Phím mũi tên, sau khi bấm hoặc Tab tới | 1 % | 0,1 dB (lên, xuống); trái, phải để sang cần bên cạnh |

Mỗi cần gạt là một band thật của PEQ, nên số trên bàn và ở trang EQ luôn bằng nhau. Số dưới cần là tần số gần đúng; rê chuột để xem cần đó
đang chỉnh band nào. Với PEQ mặc định:

| Cần gạt | 63 | 125 | 250 | 500 | 1k | 2k | 4k | 8k | 16k |
|---|---|---|---|---|---|---|---|---|---|
| Band | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 9 | 10 |
| Tần số (Hz) | 80 | 160 | 320 | 640 | 1250 | 2500 | 4000 | 9000 | 12000 |

- Band 8 (6300 Hz) chỉ chỉnh ở trang EQ. Mức của nó vẫn thấy được trên đường mờ.
- Kéo cần khi đang dùng preset đơn giản thì preset chuyển thành **Custom**, bắt đầu từ đúng tiếng đang nghe. Bộ Custom trước đó bị thay, như khi sửa
  trong PEQ; hoàn tác để lấy lại.
- Preset đơn giản không có band ở gần 125 Hz và 1 kHz. Kéo hai cần đó thì một band đang trống của PEQ được đặt vào đúng tần số này.

Mọi thay đổi trên bàn tự lưu, hiện dấu `*` ở profile và hoàn tác được. Một lần kéo, hay một loạt lăn chuột liền nhau, là một bước hoàn tác.

### Start và Stop

Nút nằm ở phần dưới của màn hình, dưới sơ đồ đường tiếng. Đang dừng thì nút ghi **Start** và tô màu nhấn; đang chạy thì nút ghi **Stop**.
Bấm nút chỉ bật tắt đường tiếng, không mở trang Tổng quan. Chưa chọn đủ micro và đầu ra thì nút mờ đi.

Trang mở ra che mất màn hình, nên ở đó nút này nằm cuối hàng **Về bàn**.

### Nút ở mép bàn

Các nút này có ở mọi trang, luôn cùng một chỗ:

- **Nghe thử** nằm ở giữa, trên cùng. Bên trái nút là trạng thái: đang tắt, hay đang nghe A hoặc B. Nghe thử khi đang Mute thì bên phải hiện
  **Discord đang Mute, chỉ bạn nghe**.
- **Mute** là nút lớn nhất, ngay dưới Nghe thử. Khi tắt mic, nút đổi màu và ghi **Đang tắt mic**.
- **A · Gốc** và **B · Đã xử lý** nằm sát bên trái Mute. Bên đang gửi đi là bên sáng.
- **Profile** ở góc trái, ghi tên profile đang dùng. Bấm để chọn profile khác hoặc mở **Quản lý profile…**. Dấu `*` là đã sửa
  mà chưa lưu vào profile.
- **Chẩn đoán** ở góc phải, mở trang số liệu đường tiếng.

Trang mở ra trong cùng cửa sổ. Bấm **Về bàn** ở góc trên bên trái để quay lại, hoặc sang thẳng ba món kia bằng các nút cùng hàng.
**Thiết bị**, **Profile**, **Cài đặt**, hoàn tác và độ trễ luôn ở hàng trên cùng. Cửa sổ hẹp thì các nút mở trang chỉ còn icon; rê
chuột để xem tên.

- **Mic chỉ ghi "đang chạy" khi giọng đó thật sự đang được gửi đi.** Giọng AI đang nạp, thiếu file, lỗi hay đang dùng tiếng dự phòng thì mic ghi
  đúng như vậy. Đang ở A thì mic ghi **đang gửi giọng gốc (A)**.
- Chưa Start thì màn hình không có số đo nào.
- Dùng được bằng bàn phím: Tab để đi qua từng món, Enter hoặc Space để bấm, mũi tên để chỉnh vòng RNNoise và cần gạt.

## Nghe thử trực tiếp

Nghe chính giọng mình qua tai nghe, đúng như tiếng NineVox gửi đi, để chỉnh EQ và khử noise bằng tai.

1. **Đeo tai nghe trước.** Nghe qua loa thì micro thu lại tiếng loa, gây vang hoặc hú.
2. Ở **Tổng quan**, thẻ **Nghe thử trực tiếp**, chọn **Tai nghe để nghe thử**. Chọn ở trang **Thiết bị** cũng được.
3. Bấm **Nghe thử** ở đó hoặc ở mép bàn. Nếu đường tiếng đang dừng, NineVox tự Start.
4. Để **Âm lượng nghe** ở mức vừa phải rồi tăng dần. Mặc định là -12 dB, khoảng chỉnh từ -40 tới +12 dB. Vạch nhỏ trên thanh
   là 0 dB, đúng mức gửi đi.
5. Chỉnh EQ, khử noise hoặc bấm A/B: nghe thấy thay đổi ngay. Nút **Nghe thử** ở mép bàn có ở mọi trang.

- **Mute không tắt nghe thử.** Mute chỉ làm im tiếng gửi Discord/OBS; bạn vẫn nghe được mình. Muốn thôi nghe thì tắt
  nghe thử.
- Tiếng nghe được lấy sau A/B, Output gain và limiter. Âm lượng nghe là riêng, không đổi mức gửi đi.
- **Trên 0 dB là phần tăng thêm, chỉ ở tai nghe.** Limiter riêng của nhánh nghe giữ đỉnh dưới trần của **Limiter** (mặc định
  -1 dBFS), nên tiếng to không bị vỡ. Giọng đã to sẵn thì limiter ghìm lại, nên nghe tăng ít hơn số dB ghi trên thanh.
- **Tăng từ từ và đeo tai nghe.** Ở +12 dB, một tiếng gõ hay tiếng hét có thể rất lớn. Với loa ngoài, mỗi dB tăng thêm làm dễ
  hú hơn; limiter chỉ giữ tiếng hú không vỡ, không ngăn được hú.
- Nghe thử nhỏ hơn mic test của Discord không có nghĩa là NineVox gửi sai mức: Discord có thể tự tăng âm lượng micro. Xem
  đỉnh đầu ra ở **Tổng quan** để biết mức gửi thật.
- Mỗi lần mở app, nghe thử luôn tắt. App chỉ nhớ tai nghe và âm lượng, và hai thứ này không nằm trong profile.
- Bấm Stop thì nghe thử tắt theo. Tắt nghe thử hoặc đổi tai nghe không làm gián đoạn tiếng gửi đi.
- Không chọn được CABLE hay đầu ra chính làm tai nghe, vì tiếng sẽ bị gửi hai lần hoặc quay vòng. App ghi lý do ở đó.
- Rút tai nghe khi đang nghe: nghe thử báo lỗi và dừng, Discord vẫn nhận tiếng bình thường. Cắm lại rồi bấm **Nghe thử**.
- Bạn nghe mình **hơi trễ**, như có tiếng vọng rất ngắn: khoảng 65 ms trên máy đã đo, máy khác có thể khác. Số của máy
  bạn hiện ngay dưới nút. Độ trễ này không cộng vào tiếng gửi đi.
- Menu tray cũng có mục **Nghe thử qua tai nghe**.

## Soundtest bàn phím

Ghi tiếng phím để so sánh bàn phím, switch hay keycap. Đây là để ghi file, không phải để gửi tiếng phím qua Discord.

1. Chọn profile **Soundtest bàn phím** (cấu hình tạo bằng tiếng Anh thì tên là **Keyboard Sound Test**). Thẻ soundtest hiện
   ở đầu cột phải trang **Tổng quan**.
2. Bấm **Start**. Bấm **Mute** nếu không muốn Discord/OBS nghe tiếng phím; file vẫn có tiếng.
3. Chọn **10**, **30** hoặc **60 giây**, gõ nhãn nếu muốn, ví dụ `Q1 HMX Violet`.
4. Bấm **Ghi soundtest** và rời tay khỏi chuột. App đếm ngược 3 giây rồi ghi; bấm **Hủy** trong lúc đó thì không có file nào.
5. Để yên vài giây đầu cho có tiếng nền, rồi gõ. Lúc này cửa sổ NineVox không nhận phím gõ.
6. App dừng khi đủ giờ, hoặc khi bạn bấm **Dừng và lưu**. Kết quả có tên file, định dạng, đỉnh và RMS tính trên chính các mẫu
   trong file.

Đỉnh của phím mạnh nhất nên ở khoảng -12 tới -6 dBFS. Ghi thử một lần, chỉnh **Input gain** theo đỉnh trong kết quả rồi ghi
lại. Giữ nguyên gain và vị trí micro giữa các file muốn so sánh.

**Tiếng trong file đi qua đâu.** Với profile soundtest, chỉ có Input gain và limiter trần -1 dBFS. Không normalize, không
dither, không cắt khoảng lặng, không khử noise. Dưới trần thì limiter không đổi mẫu nào. Output gain, Mute và nghe thử không ảnh
hưởng tới file. Đổi gain hay profile giữa chừng cũng không, vì thông số được chốt lúc bấm ghi.

**Hiệu ứng của Windows.** Windows 11 có thể tự khử noise micro trước khi tiếng tới bất kỳ ứng dụng nào. Trên máy đã đo, luồng
micro thường có tiếng nền tụt dần từ -89 xuống dưới -170 dBFS; luồng RAW giữ nguyên quanh -68 dBFS. Vì vậy khi ghi bản trung
thực, NineVox mở thêm một luồng RAW của micro để bỏ qua các hiệu ứng đó, và đóng lại khi ghi xong. Đồng hồ mức trên Tổng quan
vẫn đo luồng thường, nên có thể thấp hơn đỉnh trong file. Micro không hỗ trợ RAW thì app vẫn ghi từ luồng thường và báo rõ
trong kết quả.

**Số kênh.** File theo đúng số kênh của micro: một kênh thì mono, hai kênh khác nhau thì stereo. Hai kênh giống hệt nhau thì
chỉ ghi một. Kết quả luôn ghi mono hay stereo và lý do.

**Tên file.** `recordings\ninevox-YYYYMMDD-HHMMSS-keyboard.wav`, thêm `-<nhãn>` nếu có. Ký tự Windows không cho dùng được thay
bằng `-`, nhãn dài tối đa 40 ký tự, và không bao giờ ghi đè file cũ.

- Bật lại khử noise, gate, EQ, compressor hoặc giảm ù thì thẻ báo file không còn là bản trung thực. Khi đó tiếng lấy sau phần
  xử lý và luôn là mono.
- Bấm Stop, rút micro hay ổ đĩa đầy giữa chừng: file giữ phần đã ghi, và kết quả ghi **Bị ngắt giữa chừng** kèm lý do.
- Muốn ghi mà không đổi profile: bấm **Soundtest bàn phím** trong thẻ **Ghi thử**.
- **Ghi A/B 10 giây** và ghi thử 10 giây vẫn như trước: mono, 16-bit.

## Đổi giọng

Đổi giọng ngay khi đang nói. Discord/OBS, nghe thử và bản ghi đều nhận đúng giọng đã đổi.

1. Đeo tai nghe, bấm thẻ **Đổi giọng** dưới mic trên bàn, bấm **Nghe thử**.
2. Bật **Bật đổi giọng**, chọn **Giọng trầm** hoặc **Giọng nữ nhanh (DSP)**, rồi chọn một preset.
3. Vừa nói vừa kéo thanh; bấm **A · Gốc** và **B · Đã xử lý** để so sánh. A là giọng thật của bạn.

Khi đang đổi giọng, header ghi thêm **giọng trầm** hoặc **giọng nữ DSP** cạnh "đang chạy". Nút tròn trên mic và mục **Đổi giọng** ở tray
bật tắt nhanh giọng đang chọn. Hoàn tác dùng được như với các thông số khác.

| Giọng trầm | Độ trầm | Độ rõ | Độ dày ngực | Cao độ | Formant |
|---|---|---|---|---|---|
| **Trầm tự nhiên** | 45 | 35 | 15 | -2,25 bán cung | -1,1 bán cung |
| **Trầm ấm** | 60 | 20 | 60 | -3,0 | -1,4 |
| **Trầm radio** | 75 | 70 | 40 | -3,75 | -1,8 |

| Giọng nữ nhanh | Cao độ | Độ nữ (formant) | Độ sáng | Formant |
|---|---|---|---|---|
| **Nữ nhẹ** | +5 bán cung | 40 | 30 | +1,6 bán cung |
| **Nữ sáng** | +7 | 60 | 55 | +2,4 |
| **Anime/vui** | +10 | 85 | 70 | +3,4 |

- **Độ trầm** hạ cao độ, formant và chỉnh EQ cùng lúc. Trên 100 (tối đa 150, tức -7,5 bán cung) là khoảng mở rộng: dấu dễ méo,
  tiếng dễ ù. Cao độ giọng nữ trên 9 bán cung cũng vậy, và dễ thành giọng sóc chuột. App hiện cảnh báo ở cả hai khoảng này.
- **Giọng nữ nhanh là DSP, không phải AI**: nó nâng cao độ và làm khoang miệng nghe nhỏ lại, nên có thể nghe giả.
- **Độ trễ**: thêm 15 ms khi bật, 0 ms khi tắt. A và B cùng trễ như nhau nên bấm qua lại không lệch tiếng.
- Lúc bật và lúc tắt, giọng chuyển êm trong chưa tới nửa giây. Nếu đang ngân một nốt, bạn có thể nghe cao độ hơi uốn.
- Profile nhớ cả việc bật hay tắt. **Game**, **Họp**, **Stream** và **Soundtest bàn phím** luôn tắt. Muốn có profile giọng riêng: bật,
  chỉnh xong rồi tạo profile mới.
- Mở app thì đổi giọng luôn tắt, trừ khi profile đang dùng đã lưu nó bật. Các thanh vẫn giữ như lúc bạn đóng app.
- **Dùng có trách nhiệm**: không giả làm người khác hay lừa người nghe.

Đổi giọng nghe rõ nhất khi chỉ có một người nói và ít tiếng nền. Xem thêm [Giới hạn đã biết](#giới-hạn-đã-biết).

## Giọng nữ AI (thử nghiệm)

NineVox gửi giọng đã khử noise sang `ninevox-beatrice.exe`; tiến trình này nạp engine và model **do bạn tự tải**, rồi trả giọng mới về.
Trạng thái ở bản 0.5.1: **Beatrice VST3 2.0.0-rc.3 với model JVS đã chạy được trong NineVox trên một máy thử**, xem [số đo](#độ-trễ-và-tải).
Đó là số đo máy, không phải nhận xét về giọng: chất giọng, độ rõ chữ và dấu tiếng Việt thì chính bạn phải nghe.

### Cần có gì

| Phần | Ở đâu | Lưu ý |
|---|---|---|
| `ninevox-beatrice.exe` | Build cùng NineVox, nằm cạnh `ninevox.exe` | Code của NineVox, không chứa Beatrice |
| Engine: **Beatrice VST3** cho Windows 64-bit | Bạn tự tải từ trang chính thức <https://prj-beatrice.com/> | NineVox chỉ nạp plugin tên Beatrice của Project Beatrice, không chạy VST khác |
| Model Beatrice 2, ví dụ JVS | Bạn tự tải và tự đọc điều khoản | Model JVS chỉ dùng cá nhân, phi thương mại |

NineVox không tải, không chép và không đóng gói engine hay model. `beatrice.lib` và beatrice-client **không** được dùng: quyền dùng thư viện
đó chỉ dành cho chính beatrice-client không sửa đổi.

### Bật lên

1. Giải nén Beatrice VST3 và model ra hai thư mục trên ổ đĩa của máy. Không cần cài vào thư mục VST của Windows.
2. Mở **Đổi giọng**, chọn **Giọng nữ AI (thử nghiệm)**.
3. Ở thẻ **Engine giọng AI**, chọn **Beatrice VST3**, rồi chọn **Thư mục engine**. Thẻ này báo ngay nếu thiếu file.
4. Ở thẻ **Thư viện giọng**, bấm **Thêm model…**, chọn thư mục model, rồi bấm **Dùng**.
5. Bấm **Nghe thử**, rồi bật **Bật đổi giọng**. Engine nạp khi đường tiếng chạy.
6. Chọn giọng trong model, chỉnh **Cao độ** và **Formant** khi đang nói.

Chưa có engine thì chọn **Thử đường truyền**: tiếng của bạn đi qua sidecar rồi về y nguyên. Chế độ này luôn ghi **AI engine chưa kết nối**.

Giọng số 1 và cao độ +10 chỉ là điểm khởi đầu, chưa phải mức đã chốt.

### Thư viện giọng

Thẻ **Thư viện giọng** nằm trong trang **Đổi giọng**. Mỗi mục là một thư mục model trên máy bạn.

| Việc | Cách làm |
|---|---|
| Thêm | **Thêm model…** rồi chọn thư mục. Phải có đúng một file `.toml` và đủ file trọng số thì mới thêm được |
| Dùng | **Dùng**. Đổi được khi đang nói: người nghe nhận tiếng dự phòng trong lúc model mới nạp, trên máy thử là dưới một giây |
| Đổi tên, ghi nguồn | Nút bút chì. Chưa ghi nguồn thì thẻ hiện **chưa rõ — chỉ dùng cá nhân** |
| Yêu thích | Nút ngôi sao, đưa model lên đầu danh sách |
| Bỏ | Nút thùng rác. **File trên đĩa còn nguyên**, và Ctrl+Z lấy lại được mục đó |

- **Mỗi model nhớ riêng** giọng, cao độ, formant và phần nâng cao. Chuyển đi rồi quay lại thì các thanh về đúng chỗ cũ.
- Cùng một thư mục chỉ có một mục. Hai bản giống nhau ở hai chỗ vẫn thêm được, và app nhắc rằng chúng trùng tên và dung lượng.
- Mỗi mục có số giọng, dung lượng và trạng thái **dùng được**, **mất thư mục** hoặc **lỗi file**. Cuối thẻ có dung lượng của sidecar, engine và tổng
  các model.

**Khi thư mục đổi chỗ**, chẳng hạn ổ `E:` thành `D:`, NineVox tìm cùng đường dẫn đó trên các ổ cố định khác, và quanh thư mục NineVox.
Có đúng một nơi khớp thì app tự cập nhật rồi báo đường dẫn mới. Có nhiều nơi, hoặc chưa đủ chắc, thì app chỉ gợi ý để bạn chọn. App không quét
cả ổ đĩa, không tìm ở ổ mạng hay USB, và việc tìm không làm chậm tiếng.

### Khi AI chậm, hỏng hoặc bị tắt

- Người nghe nhận **giọng của bạn đã xử lý** (khử noise, EQ), hoặc **giọng DSP** nếu bạn chọn ở mục **Khi AI chưa chạy được, gửi**. Đang dùng
  giọng DSP mà chuyển sang AI thì giọng DSP đó tự thành tiếng dự phòng.
- Đo thật: kết thúc sidecar giữa lúc chạy, hoặc làm hỏng đường dẫn engine, thì về tiếng dự phòng trong dưới 0,2 giây. Lúc kết thúc sidecar, đầu ra không
  có khoảng câm nào.
- NineVox mở lại sidecar sau 0,5, 1 rồi 2 giây. Hỏng quá ba lần trong một phút thì thôi, tới khi bạn bấm **Thử lại** hoặc tắt rồi bật.
- Mic trên bàn, header, tray và Tổng quan nói rõ người nghe đang nhận gì; chữ trên header chuyển màu cam khi AI không chạy. Discord/OBS không bị ngắt.
- **Stop** hoặc tắt giọng AI thì sidecar đóng. NineVox thoát, kể cả bị kết thúc đột ngột, thì sidecar cũng thoát.

### Độ trễ và tải

| Phần | Trễ |
|---|---|
| Chờ sidecar: hai khung 10 ms | 20 ms |
| Beatrice 2.0.0-rc.3 | 38,2 ms, do engine tự báo |

Đo thật ngày 31/12/2026 với model JVS, bật tắt xen kẽ trong cùng một phiên: 79,2–79,5 ms khi tắt, 136,9–137,7 ms khi bật, tức thêm khoảng **58 ms**.
Phiên không có giọng AI là 81,6–81,9 ms, nên khi tắt không còn độ trễ nào của AI sót lại.

Chạy liền 11 phút với micro và tai nghe thật, Mute bật: 69.757 khung, không khung nào trễ hẹn hay hụt tiếng, đầu ra và tai nghe không ngắt lần nào.
Mỗi khung 10 ms engine cần 0,56 ms (p99 0,79 ms, lâu nhất 1,56 ms); sidecar dùng khoảng 6 % **một** nhân CPU và 165 MB RAM.

Lúc bật và tắt, độ trễ trượt dần trong hơn một giây nên cao độ có thể uốn nhẹ. Máy khác sẽ cho số khác; thẻ **Độ trễ và tải của AI** hiện số của máy bạn.

### Discord

Vào **Cài đặt > Giọng nói & Video**, đặt **Input Profile** là **Studio**. Đừng dùng **Voice Isolation**: nó có thể cắt chữ hoặc làm méo giọng đã đổi.

### Điều nên biết

- Mở app thì giọng AI luôn tắt, trừ khi profile đang dùng đã lưu nó bật **và** engine, model còn đủ file. Thiếu file thì app để tắt và nói lý do.
- Profile nhớ model nào trong thư viện, giọng, cao độ, formant và tiếng dự phòng. Thư mục engine, thư viện và ghi chú nguồn chỉ nằm trong cấu hình máy
  này; file profile xuất ra không có chúng.
- Giọng AI và giọng DSP không bao giờ chạy cùng lúc trên một tiếng.
- Plugin là chương trình của bên thứ ba. Nó chạy trong tiến trình riêng nên hỏng thì không kéo NineVox theo, nhưng vẫn có quyền của tài khoản
  Windows của bạn. Chỉ dùng file tải từ trang chính thức.

## Các trang

Bốn trang đầu mở từ [bàn phòng thu](#bàn-phòng-thu), ba trang sau mở từ hàng trên cùng, **Chẩn đoán** mở từ góc dưới bên phải.

| Trang | Có gì |
|---|---|
| **Tổng quan** | Sơ đồ đường tiếng, meter vào/ra, VAD, mức giảm của gate/compressor/limiter, gain, nghe thử trực tiếp, ghi thử, soundtest bàn phím, cảnh báo kèm nút tới chỗ sửa |
| **Đổi giọng** | Bật/tắt đổi giọng, giọng trầm, giọng nữ nhanh (DSP), giọng nữ AI thử nghiệm và thư viện giọng của nó, độ trễ |
| **EQ** | Lớp Đơn giản và Nâng cao (PEQ 10 band), compressor, limiter |
| **Giảm tiếng ồn** | RNNoise, giảm ù, gate |
| **Thiết bị** | Micro, đầu ra, tai nghe nghe thử, độ trễ, buffer, kiểm tra thiết lập từng bước, thông số WASAPI |
| **Profile** | Tạo, đổi tên, nhân bản, xóa, áp dụng, xuất/nhập file |
| **Cài đặt** | Ngôn ngữ, giao diện, đóng cửa sổ, khởi động cùng Windows, phím tắt, khôi phục bản chụp, [kiểm tra cập nhật](#cập-nhật), giới thiệu và giấy phép |
| **Chẩn đoán** | Toàn bộ số liệu đường tiếng, nút chép báo cáo dạng text |

Trong PEQ: kéo điểm trên biểu đồ hoặc cần Gain ở cột của band, hoặc bấm vào ô số để gõ. Mỗi band là một cột như trên mixer: số band và công tắc,
cần Gain, rồi loại, tần số, gain, Q và nút đưa band về mặc định. Bấm đúp cần Gain để về 0 dB; bấm vào cần rồi dùng phím mũi tên để đổi 0,1 dB.
Cửa sổ hẹp thì mười cột xếp thành hai dãy. Ô số cạnh mọi thanh trượt cũng gõ được.

NineVox không thể biết Discord/OBS đang chọn mic nào, nên bước đó luôn ghi "Bạn tự kiểm tra".

## Profile

- Profile **có lưu**: Input/Output gain, mọi thông số DSP gồm cả đổi giọng, mức độ trễ và buffer.
- Profile dùng giọng AI nhớ thêm model đang chọn. Model đó đã bị bỏ khỏi thư viện thì app giữ model hiện tại và báo cho bạn.
- Profile **không lưu**: thiết bị, tai nghe và âm lượng nghe thử, thư mục engine và thư viện giọng, Mute và A/B. Nhờ vậy đổi profile giữa cuộc gọi không bao giờ đổi micro
  hay tự mở mic, và file xuất ra không chứa thông tin máy của bạn.
- Chỉnh thông số sau khi áp dụng thì tên profile có dấu `*`. Thay đổi vẫn tự lưu khi đóng app, nhưng
  profile giữ nguyên cho tới khi bấm **Lưu vào profile**. **Về bản đã lưu** để bỏ thay đổi.
- Đổi profile khi đang chạy: DSP đổi ngay. Nếu độ trễ khác, app báo cần khởi động lại đường tiếng.
- **Game**, **Họp**, **Stream** là điểm khởi đầu, lấy gain và limiter hiện có của bạn. App không tự chuyển
  theo ứng dụng đang mở.
- **Soundtest bàn phím** cũng là điểm khởi đầu: khử noise, gate, giảm ù, EQ và compressor tắt, limiter -1 dBFS, Output gain 0 dB,
  độ trễ An toàn, buffer Tự động. Input gain lấy theo cấu hình của bạn lúc profile được tạo.
- Phím tắt **profile kế tiếp** đi lần lượt qua mọi profile, gồm cả profile soundtest. Ở profile đó Discord nghe tiếng chưa khử
  noise. Không cần thì xóa profile này; app không tự thêm lại.

## Tray và phím tắt

- Icon tray đổi theo trạng thái: đang chạy, đã dừng, mute, tiếng gốc (A), lỗi. Bấm trái để mở cửa sổ,
  bấm phải để có menu Start/Stop, Mute, A/B, nghe thử, đổi giọng, profile và Thoát.
- Lần đầu bấm nút X, app hỏi thu xuống tray hay thoát hẳn. Đổi lại trong **Cài đặt**.
- Mỗi lần chỉ chạy một NineVox. Mở lần hai sẽ đưa cửa sổ đang có lên trước.
- Phím tắt toàn cục: Mute, A/B, mở/ẩn cửa sổ, profile kế tiếp. Mặc định chưa đặt phím nào. Phím bị ứng dụng
  khác chiếm thì lỗi hiện ngay dưới dòng đó.
- Đặt phím: bấm **Đặt phím**, giữ Ctrl/Alt/Shift bên trái hoặc phải, nhấn một hoặc hai phím chính, rồi **thả hết** để
  lưu. Nút hiện các phím đã nhận, ví dụ `Ctrl+U+…` rồi `Ctrl+U+I`. Tổ hợp bị từ chối thì app báo lý do và chờ tiếp;
  Esc để hủy và giữ phím cũ. Rời cửa sổ cũng hủy.
- Chữ, số và phím điều hướng cần Ctrl hoặc Alt; F1–F24 (trừ F12) và Pause dùng một mình được. Không phân biệt bên
  trái hay bên phải.
- Âm báo khi đổi trạng thái mặc định tắt. App không phát âm báo nếu loa mặc định của Windows là cáp ảo.
- Khởi động cùng Windows mặc định tắt. App mở lên nhưng không tự bấm Start.

### Phím tắt hai phím chính

Để đặt `Ctrl+U+I`: giữ Ctrl, nhấn U, giữ nguyên U rồi nhấn I, sau đó thả tất cả. Khi dùng, nhấn U trước hay I trước
đều được. Giữ lâu chỉ chạy một lần; muốn chạy lại thì thả ít nhất một trong hai phím rồi nhấn lại.

- Tối đa hai phím chính, và cả hai đều phải theo luật của phím tắt một phím. `Ctrl+U+C` bị từ chối vì sẽ làm mất Ctrl+C.
- Tổ hợp hai phím có Alt phải kèm Ctrl, như `Ctrl+Alt+1+2`. `Alt+1+2` bị từ chối vì khi thả Alt, thanh menu của ứng dụng
  đang dùng sẽ mở ra và nhận nhầm phím bạn gõ tiếp.
- **Khi phím tắt đang bật, NineVox giữ lại cả Ctrl+U và Ctrl+I**, kể cả khi bạn chỉ nhấn một trong hai: ứng dụng khác
  không nhận được. Nếu không giữ, mỗi lần bấm Ctrl+U+I trong trình duyệt sẽ mở trang xem mã nguồn. Chỉ đúng nhóm
  Ctrl/Alt/Shift đã đặt mới bị giữ: gõ U, I, hay Ctrl+Shift+U vẫn bình thường. Hãy chọn hai phím mà bạn không dùng
  riêng với Ctrl hay Alt đó.
- Vì vậy `Ctrl+U` hoặc `Ctrl+I` không thể đặt cho chức năng khác khi đã có `Ctrl+U+I`. Hai tổ hợp chung một phím, như
  `Ctrl+U+I` và `Ctrl+U+O`, thì được.
- Phím tắt một phím vẫn do Windows xử lý như trước. Chỉ khi có tổ hợp hai phím **đang bật**, app mới cài bộ theo dõi
  bàn phím của Windows; tắt hoặc xóa tổ hợp cuối cùng là gỡ ngay. Bộ theo dõi chỉ so phím với các tổ hợp đã đặt, không
  lưu, không ghi log và không gửi phím nào đi.
- Có những lúc tổ hợp hai phím không chạy: xem [Giới hạn đã biết](#giới-hạn-đã-biết).

## Giao diện

Vào **Cài đặt > Giao diện**. Bốn lựa chọn độc lập với nhau, có hiệu lực ngay và tự lưu:

- **Ngôn ngữ**: Theo hệ thống, Tiếng Việt, English.
- **Theme**: Theo Windows, Sáng, Tối.
- **Màu**: NineVox, Xanh lá, Xanh dương. Mỗi tông đổi cả nền, thẻ, viền, chữ, biểu đồ, kính và logo, ở cả Sáng và Tối.
- **Kính mờ**: Tự động, Bật, Tắt.

Kính mờ cần Windows 11 22H2 trở
lên; ở chế độ Tự động, nó theo mục Transparency effects của Windows. Không dùng được kính thì app tự vẽ nền
đặc. App cũng tắt chuyển động khi Windows tắt Animation effects.

### Ngôn ngữ

- **Theo hệ thống**: Windows hiển thị tiếng Việt thì dùng tiếng Việt; ngôn ngữ khác, hoặc không đọc được, thì dùng
  tiếng Anh. NineVox đọc ngôn ngữ Windows một lần khi mở, nên đổi ngôn ngữ Windows thì cần mở lại app.
- Cả giao diện, tray, hộp thoại, thông báo lỗi và **Chép báo cáo** đều đổi theo.
- Không dịch: tên thiết bị, tên profile đã có, đường dẫn, và câu lỗi nguyên văn của Windows (trong ngoặc vuông).
- Cài mới thì bốn profile khởi đầu mang tên theo ngôn ngữ lúc đó (Họp hoặc Meeting). Đổi ngôn ngữ sau này không đổi
  tên chúng.
- `logs\ninevox.log` luôn bằng tiếng Việt.

### Bảng màu

**NineVox**

| Vai trò | Tối | Sáng |
|---|---|---|
| Header | mận đen `#120A10` | hồng phấn `#FADFE7` |
| Nền nội dung | `#1A1017` | trắng hồng `#FFF3F6` |
| Thẻ | `#2A1C26` | trắng ngọc `#FFFCFB` |
| Chữ chính / chữ phụ | `#FFF4F1` / `#CDB0BC` | `#2A0E1A` / `#663D4D` |
| Màu nhấn: nút chính, mục đang chọn, thanh trượt, đường EQ | lửa hồng `#FF5A78`, chữ mận đen | hồng đậm `#D81B60`, chữ trắng |
| Vạch trang đang mở, viền focus, viền profile đang dùng | crimson `#E4002B` | `#D4002A` |
| Phổ âm thanh sau đường EQ | cam lửa `#FFB052` | `#C2500A` |
| Tốt / cảnh báo / lỗi | `#5AD6A0` / `#FFD166` / `#FF6F1F` | `#0F6B45` / `#6E5600` / `#A43C00` |

**Xanh lá**

| Vai trò | Tối | Sáng |
|---|---|---|
| Header / nền nội dung / thẻ | `#08100C` / `#0D1812` / `#192A21` | `#D7EFE0` / `#F0FAF3` / `#FCFFFC` |
| Chữ chính / chữ phụ | `#F0FCF4` / `#ACCCB9` | `#0A2416` / `#305440` |
| Màu nhấn / vạch và viền đang dùng | `#40D678` / `#00B85C` | `#0E7A40` / `#008A42` |
| Phổ âm thanh | vàng chanh `#CCE85C` | `#627400` |
| Tốt / cảnh báo / lỗi | ngọc lam `#6EE8DE` / `#FFD166` / `#FF7A62` | `#005460` / `#764E00` / `#B02818` |

**Xanh dương**

| Vai trò | Tối | Sáng |
|---|---|---|
| Header / nền nội dung / thẻ | `#080D17` / `#0D1421` / `#182338` | `#D8E6FC` / `#F1F6FF` / `#FCFDFF` |
| Chữ chính / chữ phụ | `#F0F6FF` / `#AEC0DD` | `#0C1832` / `#364A70` |
| Màu nhấn / vạch và viền đang dùng | `#5CA8FF` / `#307CFF` | `#1860D4` / `#005CE0` |
| Phổ âm thanh | lam ngọc `#5CE2E8` | `#007A8E` |
| Tốt / cảnh báo / lỗi | `#5AD6A0` / `#FFD166` / `#FF7A6A` | `#0F6B45` / `#745200` / `#B2261E` |

- Mặt bàn và các món trên bàn không có màu riêng: chúng pha từ nền, viền, thẻ và nút của bảng màu đang dùng, nên tông nào cũng
  đồng bộ.
- Logo chín thanh chuyển màu từ giữa ra ngoài: NineVox cam, hồng, crimson; Xanh lá vàng chanh, lá, ngọc; Xanh dương lam ngọc, lam, chàm. Khi mute hoặc lỗi, logo thành xám kèm vạch chéo
  hoặc chấm; khi gửi tiếng gốc (A), logo có một màu trung tính.
- Icon cửa sổ và taskbar cũng đổi theo. Icon tray chỉ mang màu của tông khi đang chạy; các trạng thái khác giữ màu xám
  như trước để dễ phân biệt.
- Màu trạng thái luôn tách khỏi màu nhấn: ở NineVox, lỗi ngả cam để không lẫn với hồng và crimson; ở Xanh lá, trạng thái tốt là ngọc lam.
- `--opaque` hoặc Kính mờ Tắt vẫn hiện đủ bảng màu của tông, chỉ khác là nền đặc.

### Cách vẽ cửa sổ

NineVox vẽ bằng wgpu trên DirectX 12 và không dùng OpenGL hay Vulkan. Khi mở, app thử lần lượt:

1. Card đồ họa, cửa sổ trong suốt (bỏ qua nếu có `--opaque`).
2. Card đồ họa, cửa sổ đặc.
3. WARP, bộ vẽ DirectX 12 bằng CPU có sẵn trong Windows.

Cả ba đều lỗi thì hiện hộp thoại Windows kèm lý do. Nếu Windows ngắt card đồ họa giữa chừng, app báo và ngừng
vẽ cửa sổ, còn đường tiếng và tray vẫn chạy; thoát rồi mở lại để có lại cửa sổ.

`logs\ninevox.log` ghi cách đang dùng ở mỗi lần mở:

```text
Đồ họa: renderer wgpu, backend Dx12, adapter NVIDIA GeForce RTX 4070 SUPER (DiscreteGpu, ...), bề mặt có alpha: true, --opaque: false
Nền cửa sổ: kính mờ (chọn Auto, Transparency effects của Windows: true, bề mặt có alpha: true)
```

## Chuỗi xử lý

```text
Luồng micro:   Input gain -> High-pass -> RNNoise -> Gate -> Giọng AI hoặc Đổi giọng DSP -> PEQ 10 band -> Compressor -> A/B
                        \-> tiếng gốc, trễ 10 ms cho khớp, thêm đúng độ trễ của khâu đổi giọng đang bật -----------------^
Luồng đầu ra:  bù lệch clock -> Output gain -> Limiter -> Mute -> chặn an toàn ±1.0
Luồng nghe thử: (rẽ ngay sau A/B) bù lệch clock riêng -> phần tăng trên 0 dB -> Output gain -> Limiter
                -> phần giảm dưới 0 dB -> tai nghe
Soundtest:      luồng RAW riêng của micro -> Input gain -> Limiter -> WAV 24-bit (chỉ mở trong lúc ghi)
```

Nhánh nghe thử lấy một bản sao ngay sau A/B, nên không chạy RNNoise, EQ hay compressor lần hai và không phải chờ bộ đệm
của đường gửi đi. Nó có luồng, bộ đệm, số đếm, Output gain và limiter riêng, cùng thông số với đường gửi đi. Nhánh này
chậm hoặc lỗi thì chỉ mất tiếng ở tai nghe; đường chính không bao giờ chờ nó.

**Âm lượng nghe** tách làm hai ở nhánh đó. Phần trên 0 dB đứng trước limiter, nên limiter sẵn có giữ được đỉnh mà không cần
thêm khâu nào và không thêm độ trễ. Phần dưới 0 dB vẫn đứng sau limiter như trước, nên từ 0 dB trở xuống tiếng nghe giống 0.4.0
từng mẫu.

Thứ tự này khác đề xuất ban đầu ở một điểm: **Output gain đứng trước limiter**. Nếu đứng sau, Output
gain +12 dB sẽ đẩy tiếng vượt trần mà limiter vừa giữ. Lý do của các vị trí còn lại:

- **Input gain đầu tiên** để RNNoise và gate nhận mức tiếng hợp lý. Tiếng gốc (A) cũng qua Input gain.
- **High-pass trước RNNoise** để tiếng ù trầm không chiếm chỗ khi model phân tích.
- **Gate sau RNNoise** để ngưỡng so với tiếng đã sạch, và dùng được xác suất giọng nói (VAD).
- **Đổi giọng sau gate** để chỉ làm việc với giọng đã sạch, và **trước EQ** để EQ và compressor chỉnh giọng mới. Khi tắt, khâu này
  không đụng tới mẫu nào.
- **EQ trước compressor** để compressor giữ mức của âm sắc cuối cùng.
- **Limiter sau bù lệch clock**, vì bộ resample có thể tạo đỉnh mới. Nó xử lý cả tiếng gốc, nên A/B
  chỉ khác nhau ở phần xử lý giọng.

Module sau này (chống phím cơ, giảm vang, DeepFilterNet) sẽ cắm vào `Core::process` trong
`src/dsp/chain.rs`. Module làm trễ thêm thì phải tăng độ trễ của đường tiếng gốc tương ứng.

### Cách đổi giọng

`src/dsp/psola.rs` dùng PSOLA: tìm từng chu kỳ rung của dây thanh, cắt tiếng thành các hạt dài hai chu kỳ, rồi đặt lại các hạt
dày hơn hoặc thưa hơn để đổi cao độ. Đọc mỗi hạt nhanh hay chậm hơn thì đổi formant. Hai việc độc lập với nhau. Âm không có chu
kỳ (s, x, kh, tiếng thở) đi qua nguyên vẹn. Viết bằng Rust, không thêm thư viện nào.

Đã đo trên hai bản ghi giọng thật trước khi chọn, giọng trầm: cao độ ×0,78, formant ×0,90. Mỗi ô là khoảng của hai bản ghi:

| Thuật toán | Trễ | Lệch cao độ (trung vị) | Khung sai hoặc mất cao độ | Độ trong của giọng* | Lệch formant |
|---|---|---|---|---|---|
| **PSOLA, đang dùng** | 15 ms | 5–6 cent | 0% | 13–17 dB | 1,8 dB |
| Ghép hạt không theo chu kỳ | 24–26 ms | 8–12 cent | 13–23% | 10–13 dB | 8–9 dB |
| SOLA theo chu kỳ | 14–15 ms | 6–7 cent | 0% | 13–17 dB | 8 dB |
| Phase vocoder 1024 | 21 ms | 28–74 cent | 11–25% | 7–8 dB | 5 dB |
| Phase vocoder 2048 | 43 ms | 3–4 cent | 0% | 12–17 dB | 4–5 dB |
| Signalsmith Stretch, mặc định | 120 ms | 6–8 cent | 0% | 12–15 dB | 3–4 dB |
| Signalsmith Stretch, khối 30 ms | 30 ms | 32–52 cent | 1–8% | 5–7 dB | 2–3 dB |

\* Tỉ lệ họa âm trên nhiễu; tiếng vào là 14–18 dB. SOLA nhẹ và gần như không trễ hơn, nhưng formant chạy theo cao độ nên thành giọng
sóc chuột hoặc quái vật.

`src/dsp/voice.rs` lo việc bật tắt. Trộn tiếng chưa trễ với tiếng đã trễ sẽ gây tiếng lọc lược, nên khi bật: độ trễ của cả A và B
trượt từ 0 tới 15 ms trong 0,3 giây, rồi chuyển sang PSOLA đang ở giọng gốc (trùng từng mẫu với đường trễ), rồi cao độ và
formant mới trượt tới giọng mới. Tắt thì làm ngược lại.

### Mặc định

| Module | Mặc định | Lý do |
|---|---|---|
| Input / Output gain | 0 dB (giữ giá trị đã lưu) | Không tự đổi mức của người dùng |
| Giảm ù (high-pass) | 70 Hz | Dưới cao độ của hầu hết giọng nói, không làm mỏng tiếng |
| Khử noise | 75% (Nhẹ 50, Cân bằng 75, Mạnh 100) | Còn chút tiếng nền nhưng giữ phụ âm và dấu |
| Gate | -50 dB, giảm tối đa 10 dB, attack 3, hold 200, release 250 ms, VAD hỗ trợ | Hạ nền giữa câu, không cắt hẳn |
| Đổi giọng | Tắt | Không bao giờ đổi giọng khi bạn chưa chọn |
| EQ | Tự nhiên (phẳng) | Chỉ đổi âm sắc khi người dùng muốn |
| Compressor | -22 dB, 2.2:1, attack 10, release 180 ms, knee 10 dB, makeup 2 dB | Đều giọng nhẹ; makeup chỉ bù phần bị nén |
| Limiter | trần -1 dBFS, release 80 ms | Output gain lớn không làm vỡ tiếng |

Mức khử noise trộn tiếng đã khử với tiếng gốc căn đúng độ trễ. Ở 75%, noise mà model nhận ra còn lại
khoảng một phần tư biên độ (giảm 12 dB); giọng gần như giữ nguyên.

### EQ

Lớp **Đơn giản** (6 preset và 6 thanh) và **Nâng cao** (PEQ 10 band) là hai cách nhìn của cùng một bộ
lọc. Kéo hoặc nhập số trong PEQ, hay kéo cần gạt trên bàn, thì preset chuyển thành **Custom**; chọn preset khác không xóa bộ Custom.
**Chép JSON** và **Nhập JSON** dùng để chia sẻ hoặc cất giữ cấu hình band.

Cuối mỗi thanh đơn giản có số dB cho biết nó đang tăng hay giảm bao nhiêu ở vùng chính. Gain tỉ lệ thuận với vị trí thanh:

| Thanh | Vùng chính | 25 | 50 | 100 | 100 ở bản 0.3.1 |
|---|---|---|---|---|---|
| Độ ấm | 200 Hz | ±2 dB | ±4 dB | ±8 dB | ±6 dB |
| Độ rõ | 2,5 kHz; 350 Hz đi ngược chiều bằng một nửa | ±2 dB | ±4 dB | ±8 dB | ±4,5 dB |
| Độ hiện diện | 4,5 kHz | ±2 dB | ±4 dB | ±8 dB | ±5 dB |
| Độ thoáng | từ 10 kHz trở lên | ±2 dB | ±4 dB | ±8 dB | ±6 dB |
| Giảm ù | dưới 100 Hz | -3 dB | -6 dB | -12 dB | -12 dB |
| Giảm xì | 7,2 kHz | -2 dB | -4 dB | -8 dB | -8 dB |

Gain từng band của các preset, dB:

| Preset | 100 Hz | 200 Hz | 350 Hz | 2,5 kHz | 4,5 kHz | 7,2 kHz | 10 kHz |
|---|---|---|---|---|---|---|---|
| Tự nhiên | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| Rõ lời | -5,0 | -2,0 | -2,0 | +4,0 | +2,5 | 0 | +1,0 |
| Ấm | 0 | +4,5 | -0,5 | +1,0 | -1,5 | 0 | 0 |
| Sáng | 0 | -1,5 | -1,2 | +2,5 | +4,0 | -2,5 | +5,0 |
| Podcast | -5,0 | +3,0 | -1,8 | +3,5 | +3,0 | -3,0 | +2,0 |
| Gaming | -8,0 | -4,0 | -2,5 | +5,0 | +5,0 | -2,0 | 0 |

- Band 100 Hz và 10 kHz là shelf: đúng 100 Hz và 10 kHz chỉ đổi khoảng một nửa số trên, đi xa hơn mới đủ.
- Các band chồng lên nhau, nên đường trên đồ thị có thể cao hơn từng band: Gaming cao nhất, khoảng +7,5 dB quanh 3,5 kHz.
- NineVox không tự bù âm lượng theo preset. Đo trên một bản ghi giọng nói 10 giây, so với Tự nhiên: Ấm to hơn khoảng 1 dB,
  Rõ lời nhỏ hơn 2 dB, Gaming nhỏ hơn 3 dB. Cần thì chỉnh **Output gain**.

### Cách nối giọng AI

```text
ninevox.exe                                          ninevox-beatrice.exe
luồng micro: src/dsp/ai.rs    <-- bộ nhớ chung -->   luồng tiếng: engine hoặc kênh thử
luồng ninevox-ai: host.rs     <-- stdin/stdout -->   luồng điều khiển: nạp engine, báo lỗi
```

- **Tiếng** đi qua hai vòng đệm 16 khung trong bộ nhớ chung. Khung nào cũng có số thứ tự. Ở khung `k`, NineVox gửi khung `k` và chỉ hỏi đúng khung
  `k - 2`. Khung chưa xong thì coi như mất, không chờ và không phát lại sau, nên độ trễ không bao giờ dồn thêm. Sidecar tụt lại thì bỏ khung cũ để
  làm khung mới nhất.
- **Luồng micro** không cấp phát bộ nhớ, không chờ, không ghi log và không mở tiến trình. Nó tự quyết định phát tiếng nào ở từng khung.
- **Điều khiển** dùng stdin/stdout thay cho named pipe: kênh không có tên nên chương trình khác không mở được, và khi NineVox biến mất thì pipe đóng, sidecar
  tự thoát. NineVox chỉ gửi một lệnh nạp ngắn; cao độ, formant và giọng đi qua bộ nhớ chung nên kéo thanh không bao giờ phải chờ.
- **Job object** của Windows kết thúc sidecar khi NineVox kết thúc vì bất cứ lý do gì, và không cho sidecar mở tiến trình khác.
- **Engine** được nạp qua giao diện VST3 công khai, không giao diện đồ họa. NineVox kiểm tra tên và nhà phát hành của plugin trước khi dùng, chạy thử 1,2 giây tiếng
  để loại engine không ra tiếng hoặc quá chậm, rồi mới cho người nghe nghe.
- **Sidecar** không mở micro, loa hay CABLE.

## Độ trễ

DSP cộng thêm **11,0 ms**, hoặc **26,0 ms** khi đổi giọng:

| Phần | Trễ |
|---|---|
| Ghép khung 480 mẫu | 0 ms khi micro giao gói 10 ms; tối đa dưới 10 ms với gói lẻ |
| RNNoise | 10 ms |
| Limiter nhìn trước | 1 ms |
| High-pass, gate, EQ, compressor | 0 ms |
| Đổi giọng (DSP) | 15 ms khi bật, 0 ms khi tắt |
| Giọng nữ AI | 20 ms chờ sidecar + độ trễ của engine khi bật, 0 ms khi tắt |

Trừ đổi giọng, tắt module không làm giảm số này: độ trễ giữ cố định để bật/tắt không gây giật tiếng.

Đo thật ngày 30/12/2026, bật tắt đổi giọng xen kẽ trong cùng một phiên: 78,1–78,7 ms khi tắt, 92,6–94,2 ms khi bật.

Chọn mức độ trễ trong trang **Thiết bị** khi đã bấm Stop:

| Độ trễ | Chu kỳ ra | Buffer tự động | Dùng khi |
|---|---|---|---|
| An toàn | 10 ms (Windows mặc định) | 23 ms | Máy hay bị giật tiếng |
| **Cân bằng** (mặc định) | 5 ms | 18 ms | Hằng ngày |
| Thấp | 3 ms | 16 ms | Muốn trễ thấp nhất, máy rảnh |

- Ở Cân bằng với CABLE In 16ch, tổng ước tính là khoảng 50–60 ms (WASAPI 38–49 + DSP 11). Phần Windows thay đổi theo từng lần Start.
- Ước tính **không gồm** phần bên trong VB-CABLE (khoảng 50 ms, đo ở bản 0.0.1) và ứng dụng đích.
- NineVox luôn dùng shared mode, không chiếm độc quyền thiết bị. Thiết bị không hỗ trợ chu kỳ ngắn thì tự
  dùng chu kỳ mặc định và ghi lý do.
- Tiếng bị ngắt từ 3 lần trong 60 giây thì NineVox tự lùi một mức cho phiên đang chạy và báo lại. Lựa chọn
  đã lưu không đổi.
- **Buffer** nên để Tự động.

### Độ trễ nghe thử

Đây là trễ từ micro tới tai nghe, không tính vào độ trễ gửi đi. App ghi nó cạnh nút **Nghe thử**, và ghi từng thành phần
trong **Chẩn đoán**. Đo ngày 29/12/2026 với một micro USB và một DAC USB, cả hai khóa ở chu kỳ 10 ms:

| | 0.3.0 đo thật | 0.3.1 đo thật |
|---|---|---|
| Cân bằng | 83 ms | 65 ms |
| Thấp | 81 ms | 65 ms |

| Thành phần ở 0.3.1 | Trễ |
|---|---|
| Micro giao gói | 8 ms |
| DSP (RNNoise 10, limiter 1) | 11 ms |
| Bộ đệm giữa micro và tai nghe | 23 ms: một chu kỳ micro, một chu kỳ tai nghe, 3 ms dự phòng |
| Hàng đợi của tai nghe | 23 ms: 20 ms của Windows và driver, 3 ms dự phòng |

- **Con số phụ thuộc micro, DAC/tai nghe và driver.** Nhiều DAC và tai nghe USB không cho chu kỳ ngắn hơn 10 ms ở shared mode. Khi
  đó mức **Thấp** không làm nghe thử nhanh hơn **Cân bằng**; nó chỉ rút ngắn đường gửi Discord.
- Bản 0.3.0 ghi 88 và 84 ms trên giao diện, cao hơn thật 5 và 3 ms vì công thức tính dư một chu kỳ của đầu ra chính. Bản 0.3.1
  đã sửa công thức và khớp với số đo.
- Số đo dừng ở lúc Windows báo mẫu được phát. Phần bên trong DAC, và phần truyền không dây của tai nghe Bluetooth, app không
  đo được.
- Mức **Thấp** có ít dự phòng hơn. Nếu tiếng gửi đi bị ngắt từ 3 lần trong 60 giây, app tự lùi về Cân bằng. Nếu tai nghe bị ngắt
  từ 3 lần trong 60 giây, chỉ nhánh nghe thử tự giữ thêm khoảng 9 ms tiếng cho tới khi tắt nghe thử.
- NineVox không dùng exclusive mode hay ASIO, để Discord và game vẫn phát tiếng qua cùng tai nghe.

## Cập nhật

Khi mở, NineVox hỏi GitHub xem có bản mới không, **nhiều nhất một lần mỗi 24 giờ**, kể cả khi lần trước không có mạng. Việc này chạy ở luồng nền nên không
làm chậm cửa sổ hay tiếng. Muốn hỏi ngay thì bấm **Kiểm tra cập nhật** ở cuối trang **Cài đặt**, cạnh thẻ Giới thiệu.

| Kết quả | Hiện ở đâu |
|---|---|
| Có bản mới | Một chấm ở góc nút **Cài đặt** trên hàng trên cùng. Trong Cài đặt có số phiên bản, nút **Mở trang phát hành** và nút **Tải về…** |
| Đã mới nhất, chưa có bản phát hành nào, hoặc không hỏi được GitHub | Chỉ một dòng trong thẻ **Cập nhật**, không có thông báo nổi |

**NineVox không tự tải và không tự cài.** Bấm **Tải về…** thì có hộp hỏi lại, ghi tên file, dung lượng và nơi tải; bấm **Tải về** ở đó mới bắt đầu. File
nằm trong `updates\`. Nếu bản phát hành có kèm file `.sha256` thì NineVox so mã SHA-256 ngay khi tải xong, và xóa file không khớp. Không có file đó thì thẻ
nói rõ là chưa kiểm tra được.

Để cài: thoát NineVox, rồi giải nén đè lên thư mục đang dùng. File nén không chứa `data\`, `logs\` hay `recordings\` nên cấu hình của bạn được giữ nguyên.

NineVox chỉ gửi tới GitHub một yêu cầu đọc thông tin bản phát hành, kèm số phiên bản đang chạy. Như mọi trang web, GitHub thấy địa chỉ IP của bạn. Cấu hình,
tên thiết bị và tiếng không bao giờ được gửi đi.

## Dữ liệu trên máy

Tất cả nằm cạnh `ninevox.exe`, hoặc trong thư mục project khi chạy từ `target\`. Thứ duy nhất ra mạng là việc [hỏi và tải bản mới](#cập-nhật):

| Đường dẫn | Nội dung |
|---|---|
| `data\config.json` | Thiết bị, tai nghe và âm lượng nghe thử, thư mục engine AI, thư viện giọng (đường dẫn và ghi chú, không có file model), thông số, profile, phím tắt và cài đặt giao diện |
| `data\snapshots\` | 8 bản chụp cấu hình gần nhất, khôi phục trong **Cài đặt** |
| `data\update.json` | Lần cuối hỏi GitHub về bản mới và câu trả lời. Xóa được |
| `updates\` | Bản mới, chỉ có khi bạn bấm tải. Xóa được sau khi cài |
| `logs\ninevox.log` | Thiết bị, lỗi, thống kê mỗi 10 giây. Không có nội dung âm thanh |
| `recordings\*.wav` | Chỉ có khi bạn bấm ghi. Ghi thử và **Ghi A/B 10 giây**: mono, 16-bit, 48 kHz. Soundtest (`*-keyboard*.wav`): 24-bit, 48 kHz, mono hoặc stereo theo micro |

Ngoại lệ duy nhất: bật **Khởi động cùng Windows** thì app ghi một dòng vào khóa `Run` của tài khoản Windows
hiện tại (`HKCU`); tắt đi thì dòng đó được xóa. Đặt biến môi trường `NINEVOX_DATA_DIR` để dùng thư mục khác.

Cấu hình tự lưu sau khi ngừng chỉnh 0,5 giây. Giá trị ngoài khoảng được đưa về khoảng hợp lệ. File hỏng được
giữ thành `config.invalid.json`, và app mở bằng bản chụp gần nhất còn đọc được.

### Nâng cấp từ 0.6.0

Không phải làm gì. Cấu hình, version của nó (6), profile và thư viện giọng không đổi. Bảy điều khác khi dùng:

- **Start/Stop** chuyển từ góc trên bên phải vào [phần dưới màn hình của bàn](#start-và-stop); ở các trang khác nút nằm cuối hàng **Về bàn**. **Profile** chuyển
  xuống góc dưới bên trái, **Chẩn đoán** xuống góc dưới bên phải.
- App [hỏi GitHub về bản mới](#cập-nhật) khi mở, nhiều nhất một lần mỗi 24 giờ. Các bản trước không bao giờ ra mạng.
- Bấm thân mic không còn mở trang; hãy bấm thẻ **Đổi giọng** ngay dưới mic.
- Cần gạt giờ cho thấy mức của từng band, trên khoảng ±18 dB như trang EQ. Bản 0.6.0 cho thấy đường EQ tổng trên khoảng ±12 dB; đường đó giờ là
  đường mờ phía sau các cần.
- Lời nhắc **Dùng có trách nhiệm** giờ nằm đầu trang Đổi giọng.
- Bảng band của PEQ giờ là mười cột, mỗi cột có cần Gain kéo dọc. Giá trị, giới hạn và biểu đồ không đổi.
- Màu **Theo Windows** không còn. Cấu hình và bản chụp đang để màu đó mở ra là **NineVox**; mọi cài đặt khác giữ nguyên, kể cả Theme và Ngôn ngữ
  theo Windows.

Quay về 0.6.0 cũng được: thoát app rồi mở bản cũ. Bản đó không biết màu Xanh lá và Xanh dương nên chỉ riêng mục Màu về Theo Windows, kèm một
thông báo; các mục khác không mất gì.

### Nâng cấp từ 0.5.1

Không phải làm gì. Bản 0.6.0 chỉ đổi giao diện: định dạng và version của cấu hình (6), profile, thư viện giọng, thiết bị, phím tắt và màu không đổi.

Quay về 0.5.1 cũng được: thoát app rồi mở bản cũ, không mất gì.

### Nâng cấp từ 0.5.0

Không phải làm gì. Lần đầu mở 0.5.1, model đang chọn thành mục đầu tiên của [Thư viện giọng](#thư-viện-giọng) và giữ nguyên giọng, cao độ,
formant. Profile, bản chụp, thiết bị và version của cấu hình (6) không đổi.

Quay về 0.5.0 cũng được: thoát app rồi mở bản cũ. 0.5.0 vẫn dùng model đang chọn, nhưng bỏ danh sách thư viện ở lần lưu kế tiếp. Muốn giữ danh sách
thì chép `data\config.json` ra chỗ khác trước.

### Nâng cấp từ 0.4.1

Không có gì phải chuyển đổi. Cấu hình, bản chụp và profile cũ mở ra với giọng AI tắt.

Quay về 0.4.1 cũng được: thoát app rồi mở bản cũ. Bản cũ bỏ qua phần giọng AI và để giọng của bạn, rồi xóa phần đó khỏi `data\config.json` ở lần lưu
kế tiếp.

### Nâng cấp từ 0.4.0

Không có gì phải chuyển đổi, version của cấu hình (6) và file profile (2) không đổi. Âm lượng nghe giữ nguyên, kể cả 0 dB.

Quay về 0.4.0 cũng được: thoát app rồi mở bản cũ. 0.4.0 chỉ nhận tới 0 dB nên sẽ hạ âm lượng nghe trên mức đó về 0 dB; mọi thứ
khác giữ nguyên.

### Nâng cấp từ 0.3.3

Không có gì phải chuyển đổi. Cấu hình, bản chụp và profile cũ mở ra với đổi giọng **tắt**, các thông số khác giữ nguyên.

Version của cấu hình (6) và của file profile (2) không đổi, nên quay về 0.3.3 cũng được: thoát app rồi mở bản cũ. 0.3.3 bỏ qua phần
đổi giọng, và lần lưu kế tiếp của nó sẽ xóa các thông số đó khỏi `config.json`. File profile xuất từ 0.4.0 nhập được vào 0.3.3
theo cùng cách.

### Nâng cấp từ 0.3.2

Lần đầu mở 0.3.3, cấu hình version 5 được chuyển sang version 6, đúng một lần:

- Thêm profile soundtest vào **cuối** danh sách. Đã có profile cùng tên, hoặc cùng thông số với nó, thì không thêm gì.
- Profile cũ, thứ tự, profile đang dùng, thông số, thiết bị và phím tắt giữ nguyên.
- File cũ được giữ ở `data\config.v5.json`. Muốn quay về 0.3.2: thoát app, chép `config.v5.json` đè lên `config.json` rồi mới
  mở bản cũ. Nếu mở thẳng, 0.3.2 không đọc được version 6, sẽ cất file đó thành `config.invalid.json` và dùng bản chụp cũ.
- File profile xuất từ 0.3.3 vẫn nhập được vào 0.3.2.

### Nâng cấp từ 0.3.1

Lần đầu mở 0.3.2, cấu hình version 4 được chuyển sang version 5, đúng một lần. Chỉ các thanh EQ đơn giản đổi, ở cấu hình
đang dùng và ở từng profile:

| Trong cấu hình cũ | Ở bản 0.3.2 |
|---|---|
| Các thanh đúng bằng preset đang chọn | Nhận giá trị mới của preset đó, nghe rõ hơn trước |
| Các thanh đã tự kéo khác preset | Số trên thanh nhỏ đi vì thang mới mạnh hơn, còn tiếng gần như giữ nguyên (lệch dưới 0,3 dB) |
| PEQ chỉnh tay (Custom) | Giữ nguyên từng band |
| Tự nhiên | Vẫn phẳng |

- NineVox nhận ra preset bằng tên đang chọn cùng với số trên các thanh. Nếu bạn từng tự kéo về đúng y số của preset đang chọn,
  app không phân biệt được và coi đó là preset.
- Bản chụp cũ và file profile xuất từ bản cũ vẫn mở được, và được chuyển theo cùng quy tắc.
- File cũ được giữ ở `data\config.v4.json`. Muốn quay về 0.3.1: thoát app, chép `config.v4.json` đè lên `config.json` rồi mới
  mở bản cũ. Nếu mở thẳng, 0.3.1 không đọc được version 5, sẽ cất file đó thành `config.invalid.json` và dùng bản chụp cũ. File
  profile xuất từ 0.3.2 cũng không nhập được vào 0.3.1.

### Nâng cấp từ 0.3.0

Cấu hình không đổi gì. Quay về 0.3.0 cũng mở được ngay.

### Nâng cấp từ 0.2.5

Cấu hình, bản chụp và profile cũ mở được ngay. Mục mới là tai nghe nghe thử (chưa chọn) và âm lượng nghe (-12 dB). Khi
chưa chọn, app gợi ý thiết bị phát mặc định của Windows nếu đó là thiết bị thật; app không bao giờ gợi ý cáp ảo.
Quay về 0.2.5 vẫn mở được cấu hình; bản đó bỏ qua phần nghe thử.

### Nâng cấp từ 0.2.2

Lần đầu mở 0.2.3 chỉ có hai mục thay đổi; thiết bị, thông số, profile và phím tắt giữ nguyên:

| Trong cấu hình cũ | Ở bản 0.2.3 |
|---|---|
| Chưa có ngôn ngữ | Tiếng Việt |
| Màu `ahri` | NineVox, cùng một bảng màu |
| Màu `nine_vox` (cam, chỉ đổi màu nhấn) | NineVox. Bảng cam cũ không còn |
| Màu `windows` | Theo Windows, không đổi. Từ 0.6.1 là NineVox |

Bản chụp cũ trong `data\snapshots\` vẫn khôi phục được theo đúng quy tắc này. Quay về bản 0.2.2 vẫn mở được cấu hình,
nhưng màu NineVox khi đó là bảng cam cũ; chọn lại Ahri nếu cần.

### Nâng cấp từ 0.1

Lần đầu mở 0.2, cấu hình version 3 được chuyển sang version 4. Mọi giá trị giữ nguyên và được lưu thêm thành
profile **Cấu hình trước 0.2**. File cũ được giữ ở `data\config.v3.json`. Muốn quay về bản 0.1: thoát app,
chép `config.v3.json` đè lên `config.json` rồi mới mở bản cũ.

### Phím tắt từ 0.2.5 về bản cũ

Phím tắt đã đặt ở bản cũ giữ nguyên. Nếu quay về 0.2.4, bản đó không hiểu tổ hợp hai phím nên chỉ bỏ riêng những phím
tắt ấy; các mục khác không mất.

## Checklist kiểm tra

### Giao diện

Chụp màn hình mỗi mục. Mục nào sai thì gửi kèm ảnh và nội dung nút **Chép báo cáo**.

- [ ] Mở app: cửa sổ hiện đủ nội dung, không trắng. Gain, EQ và thiết bị đúng như ở bản 0.1.
- [ ] **Cài đặt**: Sáng, Tối, Theo Windows. Để Theo Windows rồi đổi theme của Windows: app đổi theo.
- [ ] Kính mờ Bật và Tắt: chữ luôn dễ đọc, không nháy.
- [ ] **Ngôn ngữ**: chọn English rồi mở từng trang, rê chuột xem tooltip, mở menu tray, bấm X, làm lỗi một phím tắt:
  không còn câu tiếng Việt nào và câu chữ dễ hiểu. Đổi lại Tiếng Việt có tác dụng ngay.
- [ ] Màu **NineVox**, **Xanh lá** và **Xanh dương**, mỗi màu ở Sáng và Tối: nền, thẻ, nút, thanh trượt, biểu đồ EQ và logo cùng tông; chữ dễ đọc.
- [ ] Từng màu với Kính mờ Bật, Tắt và `--opaque`. Đổi qua lại ba màu: icon trên thanh
  tiêu đề và taskbar đổi theo.
- [ ] **Cài đặt**, cuộn xuống cuối: thẻ **Giới thiệu** đúng phiên bản; nút **Giấy phép bên thứ ba** mở `THIRD-PARTY-NOTICES.md`.
- [ ] **Cài đặt**, thẻ **Cập nhật**: bấm **Kiểm tra cập nhật** khi có mạng và khi ngắt mạng: có câu trả lời, không có lỗi đỏ, tiếng không ngắt.
- [ ] Khi đã có bản mới hơn trên GitHub: có chấm ở nút Cài đặt; **Tải về…** hỏi lại trước khi tải; tải xong báo khớp SHA-256.
- [ ] Bấm **Start** rồi **Stop** trên màn hình của bàn và ở một trang con: tiếng bật tắt, nút đổi chữ, trang không đổi.
- [ ] Từng màu khi đang chạy: Mute, A · Gốc và lỗi vẫn nhận ra ngay trên header và icon tray.
- [ ] **Bàn phòng thu** ở cả sáu tổ hợp màu: màn hình, mic, mixer, bảng giảm tiếng ồn và cụm nút dễ nhìn, dễ đọc.
- [ ] Bấm màn hình và các nhãn **Đổi giọng**, **EQ**, **Giảm tiếng ồn**: mở đúng trang; **Về bàn** quay lại được.
- [ ] Vừa nói vừa bấm nút tròn trên mic vài lần, với giọng DSP và giọng AI: giọng đổi ngay, không click, không ngắt; thẻ dưới mic, header và tray
  ghi đúng.
- [ ] Vừa nói vừa kéo vòng RNNoise 100 → 50 → 75 %: tiếng nền đổi dần, không giật; số ở trang **Giảm tiếng ồn** khớp.
- [ ] Vừa nghe thử vừa kéo vài cần gạt lên xuống rồi bấm đúp: nghe đổi ngay, không click; preset ghi **Custom**; số ở PEQ khớp; Ctrl+Z từng bước.
- [ ] Bấm **Nghe thử**, **A/B**, **Mute**, **Profile**, **Chẩn đoán** ở bàn và ở một trang con: chữ và màu đổi đúng, tiếng không ngắt.
- [ ] Kéo cửa sổ thật hẹp rồi thật rộng: nút mở trang thu thành icon, các món không chồng nhau, không chữ nào bị cắt.
- [ ] **Tổng quan** khi đã Stop và khi đang chạy: meter mượt, chấm clipping sáng khi tiếng quá lớn.
- [ ] **Giảm tiếng ồn**: nhãn gate Đang mở/Đang đóng đổi theo giọng nói.
- [ ] **EQ** Đơn giản và Nâng cao: kéo điểm PEQ và cần Gain ở cột, hai bên đi theo nhau, giá trị hiện đúng, preset chuyển sang Custom.
- [ ] **EQ** Đơn giản: kéo từng thanh, số dB và đường trên đồ thị đổi theo ngay.
- [ ] **EQ** Chép JSON rồi dán vào Notepad; Nhập JSON lại; Ctrl+Z.
- [ ] **Đổi giọng**: bật tắt, đổi hướng, chọn preset và kéo thanh; mic trên bàn, header và tray ghi đúng giọng đang bật.
- [ ] **Thiết bị**: các bước kiểm tra đúng thực tế. Rút micro khi đang chạy: app báo lỗi, không tự đổi mic.
- [ ] **Profile**: tạo tên có dấu, đổi tên, nhân bản, xuất, nhập, xóa, Ctrl+Z.
- [ ] **Chẩn đoán**: đủ số liệu, Chép báo cáo dán được ra ngoài.
- [ ] Đổi theme của Windows khi app đang mở, và kính mờ khi rê cửa sổ khác phía sau: không nháy.
- [ ] Tray: icon đổi khi Start, Mute, A/B. Thử từng mục trong menu.
- [ ] Đặt phím bằng Ctrl trái, Ctrl phải và Ctrl+Alt; giữ phím bổ trợ một lúc không báo lỗi; Esc giữ phím cũ.
- [ ] Đặt `Ctrl+U+I`: dưới dòng đó có câu nói Ctrl+U và Ctrl+I bị giữ lại. Thử U trước, I trước, giữ lâu, và khi cửa
  sổ đã thu xuống tray. Tắt phím tắt này thì Ctrl+U trong trình duyệt dùng lại được ngay.
- [ ] Phím tắt: đặt phím Mute, thử khi đang ở trong game hoặc Discord.
- [ ] Bấm X: hộp hỏi hiện ra. Thu xuống tray thì tiếng vẫn chạy; Thoát hẳn thì icon tray mất.
- [ ] Mở lại app: mọi thứ được khôi phục.

### Điều khiển từ xa hoặc không có màn hình

Đã thử ngày 28/12/2026 trên máy phát triển khi Windows báo màn hình offline, bằng cách chụp cửa sổ tại chỗ: bản 0.2.0
trắng 98,5%, bản 0.2.1 hiện đủ nội dung ở cả chế độ thường và `--opaque`. Còn cần thử qua đúng phần mềm điều
khiển từ xa bạn dùng:

- [ ] Mở bản thường qua remote: thấy bàn, header, nút Start; chữ ở mép trái không bị cắt.
- [ ] Mở bằng `--opaque`: như trên, nền đặc.
- [ ] Ngắt remote rồi nối lại khi app đang mở: cửa sổ vẫn vẽ và bấm được.
- [ ] Tắt màn hình vật lý hoặc rút cáp khi app đang mở, rồi xem qua remote.
- [ ] Vẫn trắng: gửi hai dòng `Đồ họa` và `Nền cửa sổ` cuối cùng trong `logs\ninevox.log`.

### Nghe thử

- [ ] 1. Trong Discord chọn **CABLE Output**, tắt khử noise của Discord. Bấm Start, nói thử: người nghe nghe được.
- [ ] 2. Đọc "mã, má, mà, mạ, ngã, ngả" và một câu dài tự nhiên. Chuyển A/B: dấu và phụ âm (s, x, kh, th)
  vẫn rõ ở B.
- [ ] 3. Bật quạt/AC, thử Nhẹ, Cân bằng, Mạnh: tìm mức mà nền giảm đủ mà giọng chưa méo.
- [ ] 4. Nói nhỏ và ngồi xa micro: gate không cắt đầu/cuối chữ. Nếu cắt, hạ "Ngưỡng" hoặc giảm "Giảm tối đa".
- [ ] 5. Gõ phím cơ khi im lặng và khi đang nói: ghi lại mức còn nghe thấy.
- [ ] 6. Vừa nói vừa đổi preset, kéo điểm PEQ, bật/tắt từng module: không click/pop.
- [ ] 7. Output gain +12 dB, nói lớn: limiter có giảm, "chặn đỉnh" trong Chẩn đoán vẫn 0, tiếng không rè.
- [ ] 8. Bấm A/B nhiều lần: không nhảy âm lượng bất thường, không có tiếng lọc lược.
- [ ] 9. Bấm **Ghi A/B 10 giây**, nghe lại hai file theo đường dẫn hiện ra.
- [ ] 10. Chạy 30 phút khi dùng thật (xem dưới).

### Nghe thử trực tiếp

Đeo tai nghe, để âm lượng nghe thấp trước.

- [ ] 1. Bấm **Nghe thử** khi app đang dừng: app tự Start, nghe được giọng mình, tiếng vào êm không bụp.
- [ ] 2. Đổi A/B, rồi kéo EQ hết cỡ và kéo về: nghe rõ thay đổi, không rè, không click.
- [ ] 3. Bấm Mute khi đang trong cuộc gọi Discord: người nghe không nghe thấy gì, bạn vẫn nghe mình.
- [ ] 4. Đổi âm lượng nghe và đổi tai nghe: người nghe trên Discord không thấy khác.
- [ ] 5. Nói cùng một câu ở **-12**, **0**, **+6** và **+12 dB**: ghi lại mức nào nghe rõ, có rè, méo, bơm hay quá lớn không.
- [ ] 6. Vừa nói vừa kéo thanh 0 → +12 → 0 dB: không click, không nuốt chữ.
- [ ] 7. Để thanh ở mức dương, bật đổi giọng rồi bấm A/B: B là giọng đã đổi, A là giọng gốc.
- [ ] 8. Rút tai nghe: app báo lỗi, Discord vẫn có tiếng. Cắm lại, bấm **Nghe thử**: nghe lại được.
- [ ] 9. Đóng rồi mở lại app: nghe thử đang tắt, tai nghe và âm lượng còn nguyên.
- [ ] 10. Đọc cùng một câu có dấu và chuyển lần lượt Tự nhiên, Rõ lời, Ấm, Sáng, Podcast, Gaming: khác nhau rõ, không chói,
  ù, mỏng hay méo dấu, âm lượng không bơm.

### Đổi giọng

Đeo tai nghe, mở **Đổi giọng** rồi bấm **Nghe thử**.

- [ ] 1. Đọc "mã, má, mà, mạ, ngã, ngả" và một câu dài với từng preset trầm: vẫn phân biệt được các dấu, không ù, không rè.
- [ ] 2. Kéo **Độ trầm** từ 0 tới 100 rồi 150 khi đang nói: giọng đổi mượt, không click. Ghi lại mức mà dấu bắt đầu méo.
- [ ] 3. Đọc cùng câu đó với **Nữ nhẹ**, **Nữ sáng**, **Anime/vui**: preset nào còn dùng được, preset nào quá giống sóc chuột.
- [ ] 4. Bật tắt nhiều lần khi đang nói và khi đang ngân dài: không click, không mất hay lặp chữ.
- [ ] 5. Bấm A/B: A là giọng thật, không lệch nhịp với B.
- [ ] 6. Trong Discord dùng **CABLE Output**: người nghe nghe giọng đã đổi. Bấm Mute: họ không nghe gì, bạn vẫn nghe mình.
- [ ] 7. Nói thầm, hắng giọng, cười, nói thật to: không có tiếng lạ quá mức, âm lượng không bơm.
- [ ] 8. Áp **Game**: đổi giọng tắt. Lưu một profile khi đang bật, đổi qua lại: bật lại đúng giọng.

### Giọng nữ AI (thử nghiệm)

Cần Beatrice VST3 và model do bạn tự tải. Đeo tai nghe, mở **Đổi giọng** rồi bấm **Nghe thử**.

- [ ] 1. Chọn thư mục engine, thêm model, bấm **Dùng** rồi bật lên: thẻ engine ghi **đang chạy** cùng tên Beatrice, không phải **AI engine chưa kết nối**.
- [ ] 2. Đọc "mã, má, mà, mạ, ngã, ngả", rồi nói chuyện một phút: còn phân biệt được dấu, không nuốt chữ.
- [ ] 3. So **Giảm tiếng ồn** ở 50, 75 và 100 % với cùng một câu, dùng A/B: mức nào giọng AI sạch và rõ chữ nhất.
- [ ] 4. Kéo **Cao độ** và **Formant**, đổi giọng khi đang nói: không click, không mất chữ. Ghi lại mức nghe hợp nhất.
- [ ] 5. Bật tắt AI vài lần khi đang nói, rồi chuyển sang **Giọng trầm** và quay lại.
- [ ] 6. Discord ở **Studio**: người nghe nhận giọng AI. Bấm Mute: họ không nghe gì, bạn vẫn nghe mình.
- [ ] 7. Kết thúc `ninevox-beatrice.exe` trong Task Manager khi đang nói: tiếng về giọng dự phòng ngay, rồi AI tự trở lại.
- [ ] 8. Đổi tên một file `.bin` rồi bấm **Kiểm tra lại**: app nói thiếu file, Discord vẫn nghe bạn. Trả tên cũ, kiểm tra lại: dùng được.
- [ ] 9. Bấm Stop, rồi thoát app: không còn `ninevox-beatrice.exe` trong Task Manager.
- [ ] 10. Đổi giọng, **Cao độ**, **Formant**, thoát rồi mở lại app: vẫn đúng model và đúng các mức đó.
- [ ] 11. Có hai model thì chuyển qua lại khi đang nói: không tiếng nổ, không mất chữ, mỗi model về đúng mức riêng của nó.
- [ ] 12. Bỏ một model khỏi thư viện: thư mục của nó trên đĩa còn nguyên. Ctrl+Z: mục đó trở lại.

### Soundtest

- [ ] 1. Áp profile soundtest: thẻ soundtest hiện ở đầu cột phải và ghi "Ghi trung thực".
- [ ] 2. Ghi 10 giây: yên vài giây, vài phím đơn, một hàng phím, spacebar, một đoạn gõ đều. Nghe lại: đủ tiếng trầm và đuôi
  phím, không có tiếng click chuột ở đầu, nền phòng đều chứ không bị cắt.
- [ ] 3. Đỉnh trong kết quả ở khoảng -12 tới -6 dBFS; nếu không thì chỉnh Input gain rồi ghi lại.
- [ ] 4. Khi đang ghi, gõ Tab, Space, Enter với cửa sổ NineVox ở trước: không nút nào bị bấm.
- [ ] 5. Hủy lúc đếm ngược: không có file. Dừng sớm: file dừng đúng chỗ.
- [ ] 6. Quay lại Game rồi nói trên Discord: giọng như trước.

### Soak 30 phút

Dùng NineVox với Discord hoặc game như bình thường ở mức Cân bằng trong 30 phút, rồi bấm Stop. Dòng
"tổng kết" cuối `logs\ninevox.log` cần có underrun 0, đầu ra cạn 0, overrun 0, chặn đỉnh 0, và p99 của DSP
dưới 1000 µs.

Hoặc đo tự động, xuất im lặng nên không ảnh hưởng ai đang nghe (đóng app NineVox trước):

```powershell
cargo run --release --example soak -- "USB Condenser" "CABLE In 16" 1800 mute
```

Thêm `monitor="<tên tai nghe>"` để bật nghe thử suốt phiên; công cụ in số đếm của nhánh nghe thử riêng, và đo
trễ thật tới tai nghe ở đầu và cuối phiên. Việc đo cần micro có tiếng, dù rất nhỏ.

## Giới hạn đã biết

- **Đổi giọng** bằng DSP không biến bạn thành người khác: cách nhả chữ, hơi thở và âm s, x, kh vẫn là của bạn. Càng kéo mạnh càng
  nghe giả.
- Đổi giọng cần nghe ra một cao độ. Giọng khàn, nói thầm, hắng giọng thì đổi ít hoặc hơi gợn; hai người nói cùng lúc hay có nhạc nền
  thì tiếng dễ rè.
- Các preset giọng nữ được chỉnh cho giọng nói trầm (bản ghi dùng để đo có cao độ quanh 105–113 Hz). Giọng vốn đã cao thì nên
  giảm **Cao độ** và **Độ nữ**.
- **Giọng nữ AI** là bản thử nghiệm: cần engine và model do bạn tự tải. Độ trễ và tải mới được đo trên một máy, với một engine và một model; chất giọng
  tiếng Việt chưa được đánh giá.
- Beatrice VST3 bản cũ có thể không tự báo độ trễ. Khi đó NineVox dùng số 37,5 ms trong tài liệu, nên A và B có thể lệch nhẹ.
- **Thư viện giọng** chỉ nhận model Beatrice 2 và giữ tối đa 64 mục. Thư mục trên ổ mạng hay USB vẫn dùng được, nhưng app không tự tìm lại khi nó đổi chỗ.
- Đổi model thì engine phải nạp lại, nên có một quãng ngắn người nghe nhận tiếng dự phòng.
- **Nghe thử trực tiếp** vẫn có trễ (khoảng 65 ms trên máy đã đo), không thay được chế độ nghe không trễ có sẵn trên một số micro và sound card.
- **Soundtest:** dừng sớm bằng chuột thì tiếng click có thể nằm ở cuối file; để hết giờ nếu cần đoạn cuối sạch.
- Luồng RAW bỏ qua hiệu ứng của Windows, nhưng không bỏ qua phần xử lý nằm trong chính micro hoặc driver.
- Ghi soundtest stereo mới chỉ được kiểm bằng tín hiệu tổng hợp, vì máy đã thử chỉ có micro mono. Micro nhiều hơn hai kênh được
  trộn thành mono.
- Tiếng gửi Discord/OBS vẫn lấy từ luồng micro thường, nên nếu Windows đang khử noise thì NineVox nhận tiếng đã khử một lần. Tắt
  trong Windows: **Settings > System > Sound**, chọn micro, **Audio enhancements** > **Off**.
- NineVox không chống hú. Nghe thử qua loa, hoặc để tai nghe hở gần micro khi âm lượng lớn, vẫn có thể gây vang hoặc hú.
- Tắt một lần toàn bộ EQ đang đẩy cực đoan (mười band +12 dB) có thể nghe một tiếng bụp nhỏ, ở cả tiếng gửi đi. Kéo từng
  thanh thì không.
- NineVox chỉ cảnh báo, không phân biệt chắc chắn được đâu là loa, đâu là tai nghe.
- Khi rút tai nghe, nghe thử không tự chuyển sang thiết bị khác, để tiếng không bất ngờ phát ra loa.
- Không đặt phím tắt bằng AltGr được; hãy giữ Ctrl+Alt. Trên bố cục bàn phím có AltGr, Windows coi AltGr như Ctrl+Alt nên
  AltGr+M vẫn kích hoạt phím tắt Ctrl+Alt+M.
- Tổ hợp hai phím chính không chạy ở màn hình UAC và màn hình khóa. Khi cửa sổ đang dùng chạy quyền Administrator còn
  NineVox thì không, Windows cũng không cho NineVox thấy phím. Game có chống gian lận có thể chặn bộ theo dõi bàn phím;
  hãy dùng phím tắt một phím cho game đó.
- Windows có thể tự gỡ bộ theo dõi bàn phím nếu máy bị treo nặng, và không báo cho app. Nếu tổ hợp hai phím ngừng chạy,
  tắt rồi bật lại phím tắt đó trong Cài đặt.
- Đang giữ Ctrl mà bấm Esc thì Windows hiểu là Ctrl+Esc và mở Start. Việc đặt phím vẫn được hủy và phím cũ vẫn còn.
- Phím do phần mềm khác gửi, như điều khiển từ xa hay bàn phím ảo, cũng kích hoạt được phím tắt.
- Phím số ở bàn phím số được lưu thành phím ở hàng số phía trên, nên chỉ hàng số đó kích hoạt được.
- Log kỹ thuật chỉ có tiếng Việt, kể cả khi giao diện là tiếng Anh. **Chép báo cáo** thì theo ngôn ngữ giao diện.
- Tray dùng menu gốc của Windows, chưa có bảng điều khiển riêng.
- Chọn giao diện Sáng khi Windows đang ở chế độ tối: thanh tiêu đề vẫn tối nên chữ "NineVox" và các nút thu
  nhỏ, phóng to, đóng rất khó thấy. Các nút vẫn bấm được. Bản 0.2.0 cũng vậy.
- Chưa thử với thiết bị thật: rút/cắm micro, sleep/wake.
- **Tiếng người, TV, nhạc có lời:** RNNoise giữ lại mọi giọng nói, nên không tách được người nói phía sau.
- **Phím cơ và chuột:** chỉ giảm một phần, nhất là khi gõ lúc đang nói. Module riêng để dành cho bản sau.
- **Vang phòng và echo từ loa:** chưa xử lý. Nên đeo tai nghe.
- **Tiếng xì đều như nhiễu trắng:** model có thể nhầm là giọng và chỉ giảm vài dB. Tiếng quạt/AC trầm giảm tốt hơn.
- Các số khử noise trong test là từ tín hiệu tổng hợp, không thay cho việc nghe thử giọng thật.
- Micro USB này khóa ở chu kỳ 10 ms trong shared mode, nên micro và buffer không thể thấp hơn nhiều.
- Micro nhiều kênh được trộn trung bình thành mono, nên micro chỉ có tiếng ở một kênh sẽ nhỏ đi 6 dB;
  bù bằng Input gain.
- Thiết bị không chạy 48 kHz được Windows resample; UI ghi rõ khi điều này xảy ra.

## Giấy phép

Cuối trang **Cài đặt** có thẻ **Giới thiệu**: phiên bản đang chạy, tác giả, những gì không đi kèm NineVox, và nút **Giấy phép bên thứ ba** mở
`THIRD-PARTY-NOTICES.md`. Nút tìm file này cạnh `ninevox.exe`, hoặc trong thư mục project khi chạy từ `target\`.

Mã của NineVox theo [giấy phép MIT](LICENSE), tác giả Quoc (Nanichoke).

Khử noise dùng [nnnoiseless](https://github.com/jneem/nnnoiseless) 0.5.2, bản Rust của RNNoise, theo
BSD-3-Clause. Khi đưa `ninevox.exe` cho người khác phải gửi kèm
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) và [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), file chứa văn bản giấy phép của mọi thư viện trong exe.

NineVox không chứa Beatrice, model JVS, VB-CABLE hay bất kỳ phần nào của chúng, và không phải sản phẩm của Project Beatrice hay VB-Audio. `ninevox-beatrice.exe` là mã của
NineVox, chỉ nạp engine có sẵn trên máy bạn. Beatrice VST3 và từng model có điều khoản riêng của người làm ra chúng; bạn tự tải và tự đồng ý với điều khoản đó.
**Việc xin phép Project Beatrice còn đang chờ, chưa có đồng ý nào, nên NineVox không phân phối engine hay model.** Muốn dùng thư viện chính thức `beatrice.lib` hoặc phát hành
cùng Beatrice thì phải được họ đồng ý trước.

## Phát triển

```powershell
cargo fmt --check
cargo test
cargo build --release
```

Kiến trúc, các quyết định quan trọng và việc còn dở nằm trong [HANDOFF.md](HANDOFF.md).

Đo đường tiếng không cần giao diện (mặc định không lưu âm thanh):

```powershell
cargo run --release --example soak -- list
cargo run --release --example soak -- "USB Condenser" "CABLE In 16" 60 e2e="CABLE Output"
```

Lệnh thứ hai phát tiếng micro thật vào cáp và đo trễ thật tới CABLE Output. Công cụ từ chối chạy nếu có
ứng dụng đang thu từ CABLE Output; thêm `mute` để đo độ ổn định trong im lặng. Các tùy chọn khác ghi ở đầu
`examples/soak.rs`.

`monitor_check` kiểm chứng nghe thử trên thiết bị thật bằng loopback: tiếng ở tai nghe so với tiếng gửi đi, A/B, Mute, EQ,
âm lượng nghe tới +12 dB, đổi thiết bị. `voice_check` đo đổi giọng: âm lượng và cao độ của từng preset trên một bản ghi (kèm WAV để nghe), giọng thu được ở
đầu ra và tai nghe thật, và bật tắt liên tục với Mute. `soak` có thêm `voice=deep|female|cycle|compare`, và
`ai=passthrough|test|beatrice`, `ai_compare`, `kill=<giây>` để đo giọng AI qua sidecar thật. `voice_check library` thử thư viện giọng với
engine và model thật. `preset_check` đo các preset và thanh EQ trên một bản ghi giọng, và đổi chúng liên tục trên thiết bị thật với
Mute. Dùng `monitor_check muted` khi đang trong cuộc gọi: đường gửi đi luôn im lặng. Cách chạy ghi ở đầu
`examples/monitor_check.rs`. `soak clock "<thiết bị phát>"` so hàng đợi mà Windows báo với loopback của chính thiết bị đó.

`soundtest_check ghi` ghi ba soundtest bằng micro thật, thu cùng micro song song rồi so từng mẫu với file. `soundtest_check duong`
kiểm tra đường gửi đi, nghe thử và ghi A/B không bị ảnh hưởng khi đang ghi soundtest. Cả hai dùng bản sao cấu hình và luôn Mute;
file ghi được nằm trong `target\soundtest-check-*` cho tới khi bạn xóa.

`cargo` tự tải thư viện từ crates.io theo `Cargo.lock`. Muốn build không cần mạng và giữ mọi thứ trong thư mục project:

```powershell
cargo vendor vendor
New-Item -ItemType Directory -Force .cargo | Out-Null
Set-Content .cargo\config.toml "[source.crates-io]`nreplace-with = 'vendored'`n[source.vendored]`ndirectory = 'vendor'"
```

Khi đổi thư viện thì xóa `.cargo\config.toml` để tải được bản mới, chạy lại ba lệnh trên, cập nhật bảng trong `THIRD-PARTY-NOTICES.md`, rồi chạy
`python tools/third-party-licenses.py` để tạo lại `THIRD-PARTY-LICENSES.txt`.

### Phát hành một bản

NineVox tìm bản mới ở [GitHub Releases](https://docs.github.com/en/repositories/releasing-projects-on-github) của kho ghi trong hằng số `REPOSITORY`, đầu file
`src/update.rs`. Mặc định là `Nanichoke/NineVox`.

1. Tăng `version` trong `Cargo.toml`, ví dụ `0.6.2`. App so số này với tag của bản phát hành.
2. Chạy `cargo fmt --check` và `cargo test`.
3. Đóng gói. Script build riêng vào `target\package`, dừng lại nếu exe còn chứa đường dẫn của máy bạn, rồi ghi file `.zip` và `.zip.sha256` vào `target\dist`:

   ```powershell
   powershell -ExecutionPolicy Bypass -File package.ps1
   ```

4. Trên GitHub, tạo release với tag `v0.6.2`, đính kèm **cả hai file** trong `target\dist\`: file `.zip` và file `.zip.sha256`.
5. Publish, không chọn **Set as a pre-release**. App chỉ thấy bản mà GitHub ghi là **Latest**.
6. Mở một bản NineVox cũ hơn, bấm **Kiểm tra cập nhật**, rồi tải thử: thẻ phải báo khớp mã SHA-256.

Những điều app cần để nhận ra bản phát hành:

- Tag là `v` và ba số, như `v0.6.2`. Tag kiểu `v0.7.0-beta` bị bỏ qua.
- App tải file `.zip` đầu tiên trong release, nên chỉ đính kèm một file. Tên file chỉ dùng chữ không dấu, số, `.`, `_`, `-`, `+`, và file dưới 512 MB.
- File mã kiểm tra mang đúng tên file nén cộng `.sha256`, bên trong là 64 ký tự hex, hai dấu cách, rồi tên file nén.
- Nén lại là mã đổi: tạo lại file `.sha256` mỗi khi tạo lại file `.zip`.

File `.sha256` giúp phát hiện file hỏng hoặc tải thiếu. Nó nằm cùng chỗ với file nén nên không chứng minh được ai đã phát hành.

Không đưa vào file nén: `data\`, `logs\`, `recordings\`, Beatrice, hay bất kỳ engine và model giọng nào.

### Chụp giao diện tự động

```powershell
cargo run --release --example screenshots          # khi đã Stop
cargo run --release --example screenshots -- live  # đang chạy, xuất im lặng
cargo run --release --example screenshots -- green en    # màu Xanh lá (hoặc blue), tiếng Anh; dùng kèm live được
cargo run --release --example screenshots -- soundtest   # một lần ghi soundtest thật, với Mute; dùng kèm en được
cargo run --release --example screenshots -- voice       # trang Đổi giọng khi tắt, trầm, nữ; không mở micro
cargo run --release --example screenshots -- ai          # giọng nữ AI: chưa cấu hình, và kênh thử qua sidecar thật
cargo run --release --example screenshots -- desk        # bàn phòng thu khi đã Stop, ở ba cỡ cửa sổ
cargo run --release --example screenshots -- states      # bàn khi chạy, Mute, A, nghe thử, đổi giọng; không mở micro
cargo run --release --example screenshots -- about       # cuối trang Cài đặt, nơi có thẻ Cập nhật và Giới thiệu
cargo run --release --example screenshots -- desk update # như khi có bản mới, không hỏi mạng; dùng kèm about được
cargo run --release --example screenshots -- listen=6    # Tổng quan và Thiết bị với Âm lượng nghe +6 dB
```

Ảnh vào thư mục `screenshots\`. Công cụ dùng cấu hình tạm nên không chạm vào cấu hình của bạn. Ảnh các
trang có tên micro của máy; ảnh `desk` và `states` thì không. Ảnh không có kính mờ vì phần đó do Windows ghép.

### Cấu trúc

| File | Vai trò |
|---|---|
| `src/session.rs` | Trạng thái app không phụ thuộc giao diện: cấu hình, Undo, profile, Start/Stop |
| `src/config.rs`, `profile.rs`, `hotkey.rs`, `undo.rs` | Cấu hình và migration, profile, phím tắt, hoàn tác |
| `src/chords.rs` | Nhận biết tổ hợp hai phím chính: thuần tính toán, không gọi Windows |
| `src/i18n.rs` | Hai ngôn ngữ: `t!`, `tf!`, `text!` nhận câu Việt và câu Anh cạnh nhau, thiếu một câu là không biên dịch được |
| `src/setup.rs`, `meters.rs`, `logo.rs` | Kiểm tra thiết lập và cảnh báo, số liệu meter, logo chín thanh |
| `src/update.rs` | Hỏi GitHub về bản mới, tải file khi được yêu cầu, so SHA-256. Nơi phát hành là hằng số `REPOSITORY` |
| `src/renderer.rs` | Chọn DirectX 12, card đồ họa hay WARP, và cửa sổ trong suốt hay đặc |
| `src/ui.rs`, `src/ui/` | Cửa sổ, khung, theme, icon, widget và mỗi trang một file. `desk.rs` vẽ bàn phòng thu, `controls.rs` tính núm xoay và cần gạt của bàn, `console.rs` là các nút ở mép bàn và nút Start/Stop, `updates.rs` là thẻ Cập nhật |
| `src/platform/` | Phần riêng của Windows: tray và phím tắt một phím (luồng riêng), `keyhook` cho tổ hợp hai phím, kính, một instance, clipboard, hộp chọn file, `http` (HTTPS qua WinHTTP) và `hash` (SHA-256) |
| `src/dsp/` | `chain` ghép chuỗi, `settings` thông số, `denoise`, `voice` và `psola` đổi giọng, `ai` nối giọng AI, `filter`, `dynamics` |
| `src/ai/` | Giọng nữ AI: `ipc` bộ nhớ chung, `host` quản lý sidecar, `sidecar`, `engine` và `vst3` chạy trong sidecar, `model` kiểm tra thư mục, `library` thư viện giọng, `scout` tìm lại thư mục đã đổi chỗ |
| `src/bin/ninevox-beatrice.rs` | Tiến trình phụ chạy engine |
| `src/audio/` | `engine` luồng WASAPI, `latency`, `bridge`, `drift`, `ring_buffer`, `monitor` (nhánh nghe thử), `raw_capture` (luồng RAW cho soundtest), `devices`, `stats` |
| `src/recording.rs`, `soundtest.rs`, `logging.rs` | Ghi thử và A/B, ghi soundtest 24-bit, log |
| `examples/` | `soak`, `monitor_check`, `preset_check`, `voice_check` và `soundtest_check` đo trên thiết bị thật, `screenshots` chụp giao diện, `fake_vst3` là plugin giả cho test |
| `tests/sidecar.rs` | Chạy sidecar thật với kênh thử và plugin giả: kill, treo, chậm, model hỏng, tiến trình mồ côi |
| `tests/realtime.rs` | Kiểm tra đường xử lý không cấp phát bộ nhớ và không chậm đi khi im lặng |
