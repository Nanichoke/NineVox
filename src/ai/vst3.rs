//! Host VST3 tối thiểu: nạp đúng một plugin và chạy nó ở 48 kHz mono. Chỉ dùng trong sidecar.
//!
//! Viết theo bố cục nhị phân công khai của VST3 (`vst3_pluginterfaces`, giấy phép MIT): bảng hàm kiểu COM, id 16 byte và
//! các struct dưới đây. Không dùng SDK hay mã của Steinberg.
//!
//! Plugin không bao giờ được gỡ khỏi tiến trình: sidecar kết thúc bằng `TerminateProcess`, nên một plugin bị treo cũng
//! không giữ được nó.

use std::ffi::c_void;
use std::path::Path;
use std::ptr;

use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR, s};

use super::Problem;
use crate::audio::stats::SAMPLE_RATE;
use crate::dsp::{FRAME, Frame};

/// Bố cục nhị phân của VST3 trên Windows 64-bit, chỉ phần cần dùng. Công khai để plugin giả trong test dựng cùng bố cục.
pub mod abi {
    use std::ffi::c_void;

    pub type Id = [u8; 16];
    pub type Obj = *mut c_void;

    pub const OK: i32 = 0;
    pub const FALSE: i32 = 1;
    pub const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
    pub const NOT_IMPLEMENTED: i32 = 0x8000_4001_u32 as i32;

    /// Id viết bằng bốn số như trong tài liệu, xếp byte như GUID của COM.
    const fn id(a: u32, b: u32, c: u32, d: u32) -> Id {
        let (a, c, d) = (a.to_le_bytes(), c.to_be_bytes(), d.to_be_bytes());
        let (b, e) = (((b >> 16) as u16).to_le_bytes(), (b as u16).to_le_bytes());
        [
            a[0], a[1], a[2], a[3], b[0], b[1], e[0], e[1], c[0], c[1], c[2], c[3], d[0], d[1],
            d[2], d[3],
        ]
    }

    pub const UNKNOWN: Id = id(0, 0, 0xC000_0000, 0x0000_0046);
    pub const COMPONENT: Id = id(0xE831_FF31, 0xF2D5_4301, 0x928E_BBEE, 0x2569_7802);
    pub const AUDIO_PROCESSOR: Id = id(0x4204_3F99, 0xB7DA_453C, 0xA569_E79D, 0x9AAE_C33D);
    pub const HOST_APPLICATION: Id = id(0x58E5_95CC, 0xDB2D_4969, 0x8B6A_AF8C, 0x36A6_64E5);
    pub const STREAM: Id = id(0xC3BF_6EA2, 0x3099_4752, 0x9B6B_F990, 0x1EE3_3E9B);
    pub const PARAMETER_CHANGES: Id = id(0xA477_9663, 0x0BB6_4A56, 0xB443_84A8, 0x466F_EB9D);
    pub const PARAM_VALUE_QUEUE: Id = id(0x0126_3A18, 0xED07_4F6F, 0x98C9_D356, 0x4686_F9BA);

    pub const AUDIO_CLASS: &[u8] = b"Audio Module Class";
    pub const MONO: u64 = 1 << 19;

    #[repr(C)]
    pub struct Unknown {
        pub query: unsafe extern "system" fn(Obj, *const Id, *mut Obj) -> i32,
        pub add_ref: unsafe extern "system" fn(Obj) -> u32,
        pub release: unsafe extern "system" fn(Obj) -> u32,
    }

    #[repr(C)]
    pub struct FactoryInfo {
        pub vendor: [u8; 64],
        pub url: [u8; 256],
        pub email: [u8; 128],
        pub flags: i32,
    }

    #[repr(C)]
    pub struct ClassInfo {
        pub cid: Id,
        pub cardinality: i32,
        pub category: [u8; 32],
        pub name: [u8; 64],
    }

    #[repr(C)]
    pub struct Factory {
        pub unknown: Unknown,
        pub info: unsafe extern "system" fn(Obj, *mut FactoryInfo) -> i32,
        pub count: unsafe extern "system" fn(Obj) -> i32,
        pub class: unsafe extern "system" fn(Obj, i32, *mut ClassInfo) -> i32,
        pub create: unsafe extern "system" fn(Obj, *const Id, *const Id, *mut Obj) -> i32,
    }

    #[repr(C)]
    pub struct Component {
        pub unknown: Unknown,
        pub initialize: unsafe extern "system" fn(Obj, Obj) -> i32,
        pub terminate: unsafe extern "system" fn(Obj) -> i32,
        pub controller_id: unsafe extern "system" fn(Obj, *mut Id) -> i32,
        pub set_io_mode: unsafe extern "system" fn(Obj, i32) -> i32,
        pub bus_count: unsafe extern "system" fn(Obj, i32, i32) -> i32,
        pub bus_info: unsafe extern "system" fn(Obj, i32, i32, i32, *mut c_void) -> i32,
        pub routing: unsafe extern "system" fn(Obj, *mut c_void, *mut c_void) -> i32,
        pub activate_bus: unsafe extern "system" fn(Obj, i32, i32, i32, u8) -> i32,
        pub set_active: unsafe extern "system" fn(Obj, u8) -> i32,
        pub set_state: unsafe extern "system" fn(Obj, Obj) -> i32,
        pub get_state: unsafe extern "system" fn(Obj, Obj) -> i32,
    }

    #[repr(C)]
    pub struct Setup {
        pub mode: i32,
        pub sample_size: i32,
        pub max_samples: i32,
        pub sample_rate: f64,
    }

    #[repr(C)]
    pub struct Bus {
        pub channels: i32,
        pub silence: u64,
        pub buffers: *mut *mut f32,
    }

    #[repr(C)]
    pub struct Data {
        pub mode: i32,
        pub sample_size: i32,
        pub samples: i32,
        pub inputs: i32,
        pub outputs: i32,
        pub input: *mut Bus,
        pub output: *mut Bus,
        pub changes: Obj,
        pub output_changes: Obj,
        pub events: Obj,
        pub output_events: Obj,
        pub context: *mut c_void,
    }

    #[repr(C)]
    pub struct Processor {
        pub unknown: Unknown,
        pub set_arrangements: unsafe extern "system" fn(Obj, *mut u64, i32, *mut u64, i32) -> i32,
        pub get_arrangement: unsafe extern "system" fn(Obj, i32, i32, *mut u64) -> i32,
        pub can_process: unsafe extern "system" fn(Obj, i32) -> i32,
        pub latency: unsafe extern "system" fn(Obj) -> u32,
        pub setup: unsafe extern "system" fn(Obj, *mut Setup) -> i32,
        pub set_processing: unsafe extern "system" fn(Obj, u8) -> i32,
        pub process: unsafe extern "system" fn(Obj, *mut Data) -> i32,
        pub tail: unsafe extern "system" fn(Obj) -> u32,
    }

    #[repr(C)]
    pub struct Stream {
        pub unknown: Unknown,
        pub read: unsafe extern "system" fn(Obj, *mut c_void, i32, *mut i32) -> i32,
        pub write: unsafe extern "system" fn(Obj, *mut c_void, i32, *mut i32) -> i32,
        pub seek: unsafe extern "system" fn(Obj, i64, i32, *mut i64) -> i32,
        pub tell: unsafe extern "system" fn(Obj, *mut i64) -> i32,
    }

    #[repr(C)]
    pub struct ParameterChanges {
        pub unknown: Unknown,
        pub count: unsafe extern "system" fn(Obj) -> i32,
        pub data: unsafe extern "system" fn(Obj, i32) -> Obj,
        pub add: unsafe extern "system" fn(Obj, *const u32, *mut i32) -> Obj,
    }

    #[repr(C)]
    pub struct ParamValueQueue {
        pub unknown: Unknown,
        pub id: unsafe extern "system" fn(Obj) -> u32,
        pub count: unsafe extern "system" fn(Obj) -> i32,
        pub point: unsafe extern "system" fn(Obj, i32, *mut i32, *mut f64) -> i32,
        pub add: unsafe extern "system" fn(Obj, i32, f64, *mut i32) -> i32,
    }

    #[repr(C)]
    pub struct HostApplication {
        pub unknown: Unknown,
        pub name: unsafe extern "system" fn(Obj, *mut u16) -> i32,
        pub create: unsafe extern "system" fn(Obj, *const Id, *const Id, *mut Obj) -> i32,
    }

    /// Bảng hàm của một đối tượng: con trỏ đầu tiên trong nó.
    ///
    /// # Safety
    /// `obj` phải là đối tượng VST3 còn sống và có đúng interface `V`.
    pub unsafe fn vtable<'a, V>(obj: Obj) -> &'a V {
        // SAFETY: theo điều kiện của hàm.
        unsafe { &**obj.cast::<*const V>() }
    }

    /// Chuỗi C trong mảng cố định.
    pub fn text(bytes: &[u8]) -> String {
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).trim().to_owned()
    }
}

use abi::{Id, Obj, vtable};

// --- Đối tượng mà host đưa cho plugin ---
//
// Mọi đối tượng ở đây sống lâu hơn plugin nên không cần đếm tham chiếu.

unsafe extern "system" fn keep(_: Obj) -> u32 {
    1
}

/// Phần `FUnknown` cho đối tượng chỉ có interface `$id`.
macro_rules! unknown {
    ($id:expr) => {{
        unsafe extern "system" fn query(this: Obj, id: *const Id, out: *mut Obj) -> i32 {
            // SAFETY: plugin truyền con trỏ hợp lệ theo giao ước COM.
            unsafe {
                if *id == $id || *id == abi::UNKNOWN {
                    *out = this;
                    abi::OK
                } else {
                    *out = ptr::null_mut();
                    abi::NO_INTERFACE
                }
            }
        }
        abi::Unknown {
            query,
            add_ref: keep,
            release: keep,
        }
    }};
}

#[repr(C)]
struct Host(&'static abi::HostApplication);

static HOST: Host = Host(&abi::HostApplication {
    unknown: unknown!(abi::HOST_APPLICATION),
    name: {
        unsafe extern "system" fn name(_: Obj, out: *mut u16) -> i32 {
            for (i, unit) in "NineVox\0".encode_utf16().enumerate() {
                // SAFETY: plugin đưa mảng 128 ký tự.
                unsafe { *out.add(i) = unit };
            }
            abi::OK
        }
        name
    },
    create: {
        unsafe extern "system" fn create(_: Obj, _: *const Id, _: *const Id, out: *mut Obj) -> i32 {
            // SAFETY: con trỏ hợp lệ theo giao ước COM.
            unsafe { *out = ptr::null_mut() };
            abi::NOT_IMPLEMENTED
        }
        create
    },
});

/// Luồng byte chỉ đọc cho `setState`.
#[repr(C)]
struct Stream<'a> {
    table: &'static abi::Stream,
    bytes: &'a [u8],
    at: usize,
}

static STREAM: abi::Stream = abi::Stream {
    unknown: unknown!(abi::STREAM),
    read: {
        unsafe extern "system" fn read(this: Obj, to: *mut c_void, n: i32, got: *mut i32) -> i32 {
            // SAFETY: `this` là `Stream` đang được mượn bởi `set_state`; `to` chứa được `n` byte.
            unsafe {
                let stream = &mut *this.cast::<Stream>();
                let rest = &stream.bytes[stream.at..];
                let n = rest.len().min(n.max(0) as usize);
                ptr::copy_nonoverlapping(rest.as_ptr(), to.cast::<u8>(), n);
                stream.at += n;
                if !got.is_null() {
                    *got = n as i32;
                }
            }
            abi::OK
        }
        read
    },
    write: {
        unsafe extern "system" fn write(_: Obj, _: *mut c_void, _: i32, _: *mut i32) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        write
    },
    seek: {
        unsafe extern "system" fn seek(this: Obj, by: i64, from: i32, to: *mut i64) -> i32 {
            // SAFETY: như `read`.
            unsafe {
                let stream = &mut *this.cast::<Stream>();
                let base = match from {
                    0 => 0,
                    1 => stream.at as i64,
                    _ => stream.bytes.len() as i64,
                };
                let at = base.saturating_add(by).clamp(0, stream.bytes.len() as i64);
                stream.at = at as usize;
                if !to.is_null() {
                    *to = at;
                }
            }
            abi::OK
        }
        seek
    },
    tell: {
        unsafe extern "system" fn tell(this: Obj, at: *mut i64) -> i32 {
            // SAFETY: như `read`.
            unsafe { *at = (*this.cast::<Stream>()).at as i64 };
            abi::OK
        }
        tell
    },
};

/// Một tham số đổi giá trị ở đầu khung.
#[repr(C)]
struct Queue {
    table: &'static abi::ParamValueQueue,
    id: u32,
    value: f64,
}

static QUEUE: abi::ParamValueQueue = abi::ParamValueQueue {
    unknown: unknown!(abi::PARAM_VALUE_QUEUE),
    id: {
        unsafe extern "system" fn id(this: Obj) -> u32 {
            // SAFETY: `this` là `Queue` sống trong lúc `process` chạy.
            unsafe { (*this.cast::<Queue>()).id }
        }
        id
    },
    count: {
        unsafe extern "system" fn count(_: Obj) -> i32 {
            1
        }
        count
    },
    point: {
        unsafe extern "system" fn point(
            this: Obj,
            index: i32,
            offset: *mut i32,
            value: *mut f64,
        ) -> i32 {
            if index != 0 {
                return abi::FALSE;
            }
            // SAFETY: như `id`; hai con trỏ ra hợp lệ theo giao ước VST3.
            unsafe {
                *offset = 0;
                *value = (*this.cast::<Queue>()).value;
            }
            abi::OK
        }
        point
    },
    add: {
        unsafe extern "system" fn add(_: Obj, _: i32, _: f64, _: *mut i32) -> i32 {
            abi::FALSE
        }
        add
    },
};

const MAX_CHANGES: usize = 8;

#[repr(C)]
struct Changes {
    table: &'static abi::ParameterChanges,
    queues: [Queue; MAX_CHANGES],
    count: usize,
}

static CHANGES: abi::ParameterChanges = abi::ParameterChanges {
    unknown: unknown!(abi::PARAMETER_CHANGES),
    count: {
        unsafe extern "system" fn count(this: Obj) -> i32 {
            // SAFETY: `this` là `Changes` sống trong lúc `process` chạy.
            unsafe { (*this.cast::<Changes>()).count as i32 }
        }
        count
    },
    data: {
        unsafe extern "system" fn data(this: Obj, index: i32) -> Obj {
            // SAFETY: như `count`.
            let changes = unsafe { &mut *this.cast::<Changes>() };
            if (0..changes.count as i32).contains(&index) {
                (&raw mut changes.queues[index as usize]).cast()
            } else {
                ptr::null_mut()
            }
        }
        data
    },
    add: {
        unsafe extern "system" fn add(_: Obj, _: *const u32, _: *mut i32) -> Obj {
            ptr::null_mut()
        }
        add
    },
};

// --- Plugin ---

/// Plugin đã nạp. `load` và `start` gọi trên một luồng; sau đó cả đối tượng chuyển sang luồng tiếng và chỉ dùng ở đó.
pub struct Plugin {
    pub name: String,
    pub vendor: String,
    component: Obj,
    processor: Obj,
    changes: Box<Changes>,
    input: Box<Frame>,
    output: Box<Frame>,
}

// SAFETY: VST3 cho phép gọi `process` từ luồng khác luồng tạo, miễn không gọi chồng nhau; `Plugin` không sao chép được
// nên luôn chỉ có một luồng giữ nó.
unsafe impl Send for Plugin {}

impl Plugin {
    /// Nạp DLL và tạo bộ xử lý tiếng đầu tiên trong đó, nếu `accepts(tên, nhà phát triển)` đồng ý.
    pub fn load(path: &Path, accepts: impl Fn(&str, &str) -> bool) -> Result<Self, Problem> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: đường dẫn kết thúc bằng NUL. Từ đây trở đi là mã của plugin người dùng đã chọn; các con trỏ hàm và
        // struct đúng bố cục VST3, và mọi con trỏ ra đều trỏ tới biến còn sống.
        unsafe {
            let flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR;
            let module = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, flags)
                .map_err(|_| Problem::PluginNotLoadable)?;
            let export = |name: PCSTR| GetProcAddress(module, name);
            if let Some(init) = export(s!("InitDll")) {
                let init: unsafe extern "system" fn() -> bool = std::mem::transmute(init);
                if !init() {
                    return Err(Problem::PluginNotLoadable);
                }
            }
            let factory = export(s!("GetPluginFactory")).ok_or(Problem::PluginNotLoadable)?;
            let factory: unsafe extern "system" fn() -> Obj = std::mem::transmute(factory);
            let factory = factory();
            if factory.is_null() {
                return Err(Problem::PluginNotLoadable);
            }
            let table = vtable::<abi::Factory>(factory);
            let mut info: abi::FactoryInfo = std::mem::zeroed();
            (table.info)(factory, &raw mut info);
            let vendor = abi::text(&info.vendor);
            let class = (0..(table.count)(factory).clamp(0, 64)).find_map(|i| {
                let mut class: abi::ClassInfo = std::mem::zeroed();
                let found = (table.class)(factory, i, &raw mut class) == abi::OK
                    && abi::text(&class.category).as_bytes() == abi::AUDIO_CLASS;
                found.then_some(class)
            });
            let class = class.ok_or(Problem::NotBeatrice)?;
            let name = abi::text(&class.name);
            if !accepts(&name, &vendor) {
                return Err(Problem::NotBeatrice);
            }
            let mut component = ptr::null_mut();
            let cid = &raw const class.cid;
            let made = (table.create)(factory, cid, &abi::COMPONENT, &raw mut component);
            if made != abi::OK || component.is_null() {
                return Err(Problem::PluginRefused);
            }
            let table = vtable::<abi::Component>(component);
            let host = (&raw const HOST).cast_mut().cast();
            if (table.initialize)(component, host) != abi::OK {
                return Err(Problem::PluginRefused);
            }
            let mut processor = ptr::null_mut();
            let id = &abi::AUDIO_PROCESSOR;
            let found = (table.unknown.query)(component, id, &raw mut processor);
            if found != abi::OK || processor.is_null() {
                return Err(Problem::PluginRefused);
            }
            Ok(Self {
                name,
                vendor,
                component,
                processor,
                changes: Box::new(Changes {
                    table: &CHANGES,
                    queues: std::array::from_fn(|_| Queue {
                        table: &QUEUE,
                        id: 0,
                        value: 0.0,
                    }),
                    count: 0,
                }),
                input: Box::new([0.0; FRAME]),
                output: Box::new([0.0; FRAME]),
            })
        }
    }

    /// Đặt trạng thái đã lưu, rồi mở ở 48 kHz mono, mỗi lần 480 mẫu.
    pub fn start(&mut self, state: &[u8]) -> Result<(), Problem> {
        let mut stream = Stream {
            table: &STREAM,
            bytes: state,
            at: 0,
        };
        let mut setup = abi::Setup {
            mode: 0,
            sample_size: 0,
            max_samples: FRAME as i32,
            sample_rate: SAMPLE_RATE.into(),
        };
        let (mut input, mut output) = (abi::MONO, abi::MONO);
        // SAFETY: hai đối tượng do `load` tạo và còn sống; các struct đúng bố cục và sống suốt lệnh gọi.
        unsafe {
            let (component, processor) = (
                vtable::<abi::Component>(self.component),
                vtable::<abi::Processor>(self.processor),
            );
            let (c, p) = (self.component, self.processor);
            let accepted = (component.set_state)(c, (&raw mut stream).cast()) == abi::OK
                && (processor.can_process)(p, 0) == abi::OK
                && (processor.set_arrangements)(p, &raw mut input, 1, &raw mut output, 1)
                    == abi::OK
                && (processor.setup)(p, &raw mut setup) == abi::OK;
            if !accepted {
                return Err(Problem::PluginRefused);
            }
            for direction in [0, 1] {
                (component.activate_bus)(c, 0, direction, 0, 1);
            }
            if (component.set_active)(c, 1) != abi::OK {
                return Err(Problem::PluginRefused);
            }
            // Nhiều plugin trả `kNotImplemented` ở đây; tài liệu VST3 coi đó là bình thường.
            (processor.set_processing)(p, 1);
        }
        Ok(())
    }

    /// Độ trễ plugin tự báo, mẫu.
    pub fn latency(&self) -> u32 {
        // SAFETY: `processor` do `load` tạo và còn sống.
        unsafe { (vtable::<abi::Processor>(self.processor).latency)(self.processor) }
    }

    /// Đổi tham số ở đầu khung kế tiếp. `value` trong khoảng 0..1.
    pub fn change(&mut self, id: u32, value: f64) {
        let c = &mut *self.changes;
        let known = c.queues[..c.count].iter().position(|q| q.id == id);
        let at = known.unwrap_or(c.count);
        if let Some(queue) = c.queues.get_mut(at) {
            (queue.id, queue.value) = (id, value);
            c.count = c.count.max(at + 1);
        }
    }

    /// Xử lý một khung tại chỗ. Trả về `false` nếu plugin báo lỗi hoặc trả số vô lý.
    pub fn process(&mut self, frame: &mut Frame) -> bool {
        *self.input = *frame;
        self.output.fill(0.0);
        let mut channels = [self.input.as_mut_ptr(), self.output.as_mut_ptr()];
        let [input, output] = &mut channels;
        let bus = |buffers| abi::Bus {
            channels: 1,
            silence: 0,
            buffers,
        };
        let (mut input, mut output) = (bus(input), bus(output));
        let mut data = abi::Data {
            mode: 0,
            sample_size: 0,
            samples: FRAME as i32,
            inputs: 1,
            outputs: 1,
            input: &raw mut input,
            output: &raw mut output,
            changes: (&raw mut *self.changes).cast(),
            output_changes: ptr::null_mut(),
            events: ptr::null_mut(),
            output_events: ptr::null_mut(),
            context: ptr::null_mut(),
        };
        // SAFETY: `processor` còn sống; `data` và mọi buffer nó trỏ tới sống suốt lệnh gọi và dài đủ `FRAME` mẫu.
        let result = unsafe {
            (vtable::<abi::Processor>(self.processor).process)(self.processor, &raw mut data)
        };
        self.changes.count = 0;
        *frame = *self.output;
        result == abi::OK && frame.iter().all(|v| v.is_finite())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plugin C++ đọc các struct này theo bố cục của trình biên dịch MSVC 64-bit.
    #[test]
    fn layouts_match_the_public_abi() {
        assert_eq!(size_of::<abi::FactoryInfo>(), 452);
        assert_eq!(size_of::<abi::ClassInfo>(), 116);
        assert_eq!(size_of::<abi::Setup>(), 24);
        assert_eq!(size_of::<abi::Bus>(), 24);
        assert_eq!(size_of::<abi::Data>(), 80);
        assert_eq!(std::mem::offset_of!(abi::Data, input), 24);
        assert_eq!(size_of::<abi::Factory>(), 7 * 8);
        assert_eq!(size_of::<abi::Component>(), 14 * 8);
        assert_eq!(size_of::<abi::Processor>(), 11 * 8);
        // IUnknown của COM: {00000000-0000-0000-C000-000000000046}.
        assert_eq!(abi::UNKNOWN[8..], [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        assert_eq!(
            abi::COMPONENT[..8],
            [0x31, 0xFF, 0x31, 0xE8, 0xD5, 0xF2, 0x01, 0x43]
        );
    }

    #[test]
    fn state_stream_is_read_to_the_end_and_no_further() {
        let bytes = [1, 2, 3, 4, 5];
        let mut stream = Stream {
            table: &STREAM,
            bytes: &bytes,
            at: 0,
        };
        let this: Obj = (&raw mut stream).cast();
        let read = |n: i32| {
            let (mut out, mut got) = ([0u8; 8], -1);
            // SAFETY: `this` là `Stream` còn sống, `out` chứa đủ 8 byte.
            unsafe { (STREAM.read)(this, out.as_mut_ptr().cast(), n, &raw mut got) };
            out[..got as usize].to_vec()
        };
        assert_eq!(read(2), [1, 2]);
        assert_eq!(read(8), [3, 4, 5]);
        assert!(read(8).is_empty());
        assert!(read(-1).is_empty());
        let mut at = 0;
        // SAFETY: như trên.
        unsafe { (STREAM.seek)(this, -99, 1, &raw mut at) };
        assert_eq!((at, read(1)), (0, vec![1]));
    }
}
