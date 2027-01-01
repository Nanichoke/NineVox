//! Tải dữ liệu qua HTTPS bằng WinHTTP có sẵn trong Windows, theo proxy của máy. Hàm ở đây chờ mạng, nên chỉ gọi từ luồng
//! nền; không có luồng âm thanh hay giao diện nào chờ nó.

use std::ffi::c_void;
use std::net::Ipv4Addr;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_FLAG_NUMBER64,
    WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows::core::{PCWSTR, w};

use super::wide;

/// Chờ tối đa bấy lâu cho mỗi bước tìm tên miền, nối, gửi và nhận, mili giây.
const TIMEOUT: i32 = 15_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Không tới được máy chủ, hoặc đứt giữa chừng. Kèm lý do kỹ thuật cho log.
    Unreachable(String),
    /// Máy chủ trả lời, nhưng không phải 200.
    Status(u32),
    /// Bên nhận dữ liệu bảo dừng.
    Stopped,
}

/// Nơi nhận dữ liệu, từng khúc một. Trả về `false` để dừng tải.
pub type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> bool;

/// Chỗ lấy dữ liệu từ mạng; test và công cụ chụp ảnh thay bằng bản giả nên không bao giờ ra Internet.
pub trait Web: Send + Sync {
    fn get(&self, url: &str, sink: Sink) -> Result<(), Failure>;
}

pub struct Internet;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, Failure> {
        if raw.is_null() {
            Err(system_error(windows::core::Error::from_thread()))
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: handle do WinHTTP trả về và chỉ đóng một lần.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn system_error(e: windows::core::Error) -> Failure {
    Failure::Unreachable(format!("{:#010x}", e.code().0))
}

/// Một header dạng số của câu trả lời. WinHTTP chỉ trả mã trạng thái ở dạng 32 bit, còn độ dài có dạng 64 bit.
fn number(request: &Handle, header: u32) -> Option<u64> {
    let (mut value, flag, mut size) = match header {
        WINHTTP_QUERY_CONTENT_LENGTH => (0u64, WINHTTP_QUERY_FLAG_NUMBER64, 8),
        _ => (0u64, WINHTTP_QUERY_FLAG_NUMBER, 4),
    };
    // SAFETY: `value` có 8 byte, đủ cho cả hai cỡ; Windows là little-endian nên 4 byte đầu chính là số 32 bit.
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            header | flag,
            PCWSTR::null(),
            Some((&raw mut value).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
    }
    .ok()
    .map(|()| value)
}

struct Address<'a> {
    secure: bool,
    host: &'a str,
    port: u16,
    path: &'a str,
}

/// Chỉ nhận `https://`. `http://` chỉ dùng được với chính máy này, cho test.
fn parse(url: &str) -> Option<Address<'_>> {
    if !url.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(rest) => (true, rest),
        None => (false, url.strip_prefix("http://")?),
    };
    let (place, path) = rest.split_at(rest.find('/')?);
    let (host, port) = match place.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (place, if secure { 443 } else { 80 }),
    };
    let local = host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback());
    (!host.is_empty() && (secure || local)).then_some(Address {
        secure,
        host,
        port,
        path,
    })
}

impl Web for Internet {
    fn get(&self, url: &str, sink: Sink) -> Result<(), Failure> {
        let to = parse(url).ok_or_else(|| Failure::Unreachable("địa chỉ không hợp lệ".into()))?;
        let agent = wide(concat!("NineVox/", env!("CARGO_PKG_VERSION")));
        let (host, path) = (wide(to.host), wide(to.path));
        let secure = if to.secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        // SAFETY: mọi chuỗi kết thúc bằng NUL và sống suốt hàm; handle con được đóng trước handle cha vì các biến bị hủy
        // theo thứ tự ngược lại.
        unsafe {
            let session = Handle::new(WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, TIMEOUT, TIMEOUT, TIMEOUT, TIMEOUT)
                .map_err(system_error)?;
            let server = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), to.port, 0))?;
            // Chuyển hướng thì WinHTTP tự đi theo, nhưng không bao giờ từ https xuống http.
            let request = Handle::new(WinHttpOpenRequest(
                server.0,
                w!("GET"),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                secure,
            ))?;
            WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(system_error)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(system_error)?;
            let status = number(&request, WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
            if status != 200 {
                return Err(Failure::Status(status as u32));
            }
            // Đứt giữa chừng thì WinHTTP vẫn báo đã đọc xong, nên phải tự so với độ dài máy chủ hứa.
            let promised = number(&request, WINHTTP_QUERY_CONTENT_LENGTH);
            let mut received = 0;
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0;
                let room = chunk.len() as u32;
                WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), room, &mut read)
                    .map_err(system_error)?;
                if read == 0 {
                    return match promised {
                        Some(all) if all != received => Err(Failure::Unreachable(format!(
                            "đứt sau {received}/{all} byte"
                        ))),
                        _ => Ok(()),
                    };
                }
                received += u64::from(read);
                if !sink(&chunk[..read as usize]) {
                    return Err(Failure::Stopped);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    /// Máy chủ nhỏ trên chính máy này, trả lời lần lượt từng câu rồi đóng. Trả về địa chỉ gốc.
    fn serve(answers: Vec<String>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 4096];
                let n = stream.read(&mut request).unwrap();
                let request = String::from_utf8_lossy(&request[..n]).into_owned();
                let agent = concat!("User-Agent: NineVox/", env!("CARGO_PKG_VERSION"), "\r\n");
                assert!(request.contains(agent), "{request}");
                let _ = stream.write_all(answer.as_bytes());
            }
        });
        root
    }

    fn reply(status: &str, extra: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
            body.len()
        )
    }

    fn get(url: &str) -> Result<String, Failure> {
        let mut all = Vec::new();
        Internet.get(url, &mut |part| {
            all.extend_from_slice(part);
            true
        })?;
        Ok(String::from_utf8(all).unwrap())
    }

    #[test]
    fn a_page_arrives_whole_and_redirects_are_followed() {
        let big = "chín ".repeat(40_000);
        let root = serve(vec![
            reply("200 OK", "", &big),
            reply("302 Found", "Location: /noi-moi\r\n", ""),
            reply("200 OK", "", "đã tới"),
        ]);
        assert_eq!(get(&format!("{root}/a")).unwrap(), big);
        assert_eq!(get(&format!("{root}/b")).unwrap(), "đã tới");
    }

    #[test]
    fn refusals_cuts_and_bad_addresses_are_errors() {
        let root = serve(vec![
            reply("404 Not Found", "", "không có"),
            "HTTP/1.1 200 OK\r\nContent-Length: 900\r\n\r\nmới được nửa".into(),
            reply("200 OK", "", "đủ"),
        ]);
        assert_eq!(get(&format!("{root}/a")), Err(Failure::Status(404)));
        assert!(matches!(
            get(&format!("{root}/b")),
            Err(Failure::Unreachable(_))
        ));
        let stopped = Internet.get(&format!("{root}/c"), &mut |_| false);
        assert_eq!(stopped, Err(Failure::Stopped));
        // Cổng đã đóng: không có máy chủ nào.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        assert!(matches!(
            get(&format!("http://{port}/")),
            Err(Failure::Unreachable(_))
        ));
        for url in [
            "http://example.com/a",
            "ftp://127.0.0.1/a",
            "https://",
            "https:///a",
            "https://a b/",
            "https://máy/",
            "https://a:cổng/",
        ] {
            assert!(parse(url).is_none(), "{url}");
        }
    }
}
