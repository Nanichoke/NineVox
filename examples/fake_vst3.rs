//! Plugin VST3 giả để thử `ninevox-beatrice.exe` mà không cần Beatrice: cùng cách nạp, cùng dạng trạng thái và tham số,
//! nhưng chỉ làm trễ tiếng 37,5 ms, đảo pha và đổi mức theo tham số cao độ. Không phải Beatrice, không chứa mã hay model
//! của Beatrice, và NineVox bản thường từ chối nạp nó.
//!
//! Tên model trong file .toml chọn cách cư xử:
//!
//! * `work <µs>`: tốn chừng đó CPU mỗi khung.
//! * `crash <n>`, `hang <n>`, `nan <n>`: hỏng từ khung thứ `n`.
//! * `slow <n>`: từ khung `n`, mỗi khung mất 25 ms.
//! * `silent`: không ra tiếng, như Beatrice khi không nạp được model.
//! * `crash-load`: chết ngay lúc nạp model.
//! * `chatty`: in chữ ra stdout.

use std::ffi::c_void;
use std::ptr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ninevox::ai::vst3::abi::{self, Id, Obj, vtable};

const LATENCY: usize = 1800;

struct Engine {
    line: Vec<f32>,
    at: usize,
    frames: u64,
    pitch: f64,
    behaviour: String,
    from: u64,
}

static ENGINE: Mutex<Engine> = Mutex::new(Engine {
    line: Vec::new(),
    at: 0,
    frames: 0,
    pitch: 0.5,
    behaviour: String::new(),
    from: 0,
});

/// Mọi đối tượng ở đây là biến tĩnh, chỉ gồm con trỏ tới bảng hàm.
#[repr(C)]
struct Static<T: 'static>(&'static T);

unsafe extern "system" fn keep(_: Obj) -> u32 {
    1
}

unsafe extern "system" fn none(_: Obj) -> i32 {
    abi::OK
}

fn as_obj<T>(object: &'static Static<T>) -> Obj {
    ptr::from_ref(object).cast_mut().cast()
}

// --- Factory ---

unsafe extern "system" fn factory_query(_: Obj, _: *const Id, out: *mut Obj) -> i32 {
    // SAFETY: con trỏ ra hợp lệ theo giao ước COM.
    unsafe { *out = ptr::null_mut() };
    abi::NO_INTERFACE
}

fn put(to: &mut [u8], text: &str) {
    to[..text.len()].copy_from_slice(text.as_bytes());
}

unsafe extern "system" fn factory_info(_: Obj, out: *mut abi::FactoryInfo) -> i32 {
    // SAFETY: host đưa struct đúng kiểu.
    put(unsafe { &mut (*out).vendor }, "NineVox");
    abi::OK
}

unsafe extern "system" fn class_count(_: Obj) -> i32 {
    2
}

unsafe extern "system" fn class_info(_: Obj, index: i32, out: *mut abi::ClassInfo) -> i32 {
    // SAFETY: như trên.
    let out = unsafe { &mut *out };
    // Bộ điều khiển đứng trước, để host phải chọn theo loại chứ không lấy mục đầu tiên.
    let (category, name) = if index == 0 {
        (
            "Component Controller Class",
            "NineVox Test EngineController",
        )
    } else {
        ("Audio Module Class", "NineVox Test Engine")
    };
    out.cid = [index as u8; 16];
    put(&mut out.category, category);
    put(&mut out.name, name);
    abi::OK
}

unsafe extern "system" fn create(_: Obj, cid: *const Id, iid: *const Id, out: *mut Obj) -> i32 {
    // SAFETY: con trỏ hợp lệ theo giao ước COM.
    unsafe {
        if *cid != [1; 16] || *iid != abi::COMPONENT {
            *out = ptr::null_mut();
            return abi::NO_INTERFACE;
        }
        *out = as_obj(&COMPONENT);
    }
    abi::OK
}

static FACTORY: Static<abi::Factory> = Static(&abi::Factory {
    unknown: abi::Unknown {
        query: factory_query,
        add_ref: keep,
        release: keep,
    },
    info: factory_info,
    count: class_count,
    class: class_info,
    create,
});

#[unsafe(no_mangle)]
pub extern "system" fn GetPluginFactory() -> *mut c_void {
    as_obj(&FACTORY)
}

#[unsafe(no_mangle)]
pub extern "system" fn InitDll() -> bool {
    true
}

// --- Component ---

unsafe extern "system" fn query(_: Obj, id: *const Id, out: *mut Obj) -> i32 {
    // SAFETY: con trỏ hợp lệ theo giao ước COM.
    unsafe {
        *out = match *id {
            abi::COMPONENT | abi::UNKNOWN => as_obj(&COMPONENT),
            abi::AUDIO_PROCESSOR => as_obj(&PROCESSOR),
            _ => {
                *out = ptr::null_mut();
                return abi::NO_INTERFACE;
            }
        };
    }
    abi::OK
}

/// Đọc trạng thái như Beatrice: độ dài, rồi các mục (i16, i32, giá trị).
unsafe extern "system" fn set_state(_: Obj, stream: Obj) -> i32 {
    let read = |n: usize| {
        let mut bytes = vec![0u8; n];
        let mut got = 0;
        // SAFETY: host đưa một IBStream còn sống; `bytes` dài đúng `n`.
        unsafe {
            let table = vtable::<abi::Stream>(stream);
            (table.read)(stream, bytes.as_mut_ptr().cast(), n as i32, &raw mut got);
        }
        bytes.truncate(got as usize);
        bytes
    };
    let size = i32::from_le_bytes(read(4).try_into().unwrap()) as usize;
    let state = read(size);
    let mut at = 0;
    let mut take = |n: usize| {
        at += n;
        &state[at - n..at]
    };
    let mut engine = ENGINE.lock().unwrap();
    for _ in 0..7 {
        let id = u16::from_le_bytes(take(2).try_into().unwrap());
        match i32::from_le_bytes(take(4).try_into().unwrap()) {
            0 => {
                take(4);
            }
            1 => {
                let value = f64::from_le_bytes(take(8).try_into().unwrap());
                if id == 4 {
                    engine.pitch = (value + 24.0) / 48.0;
                }
            }
            _ => {
                let n = i32::from_le_bytes(take(4).try_into().unwrap()) as usize;
                let path = String::from_utf8(take(n).to_vec()).unwrap();
                let text = std::fs::read_to_string(path).unwrap();
                let name = text.split("name = \"").nth(1).unwrap_or_default();
                let name = name.split('"').next().unwrap_or_default();
                let (behaviour, from) = name.split_once(' ').unwrap_or((name, ""));
                engine.behaviour = behaviour.to_owned();
                engine.from = from.parse().unwrap_or(0);
            }
        }
    }
    engine.line = vec![0.0; LATENCY];
    if engine.behaviour == "crash-load" {
        std::process::abort();
    }
    abi::OK
}

unsafe extern "system" fn activate_bus(_: Obj, _: i32, _: i32, _: i32, _: u8) -> i32 {
    abi::OK
}

unsafe extern "system" fn switch(_: Obj, _: u8) -> i32 {
    abi::OK
}

static COMPONENT: Static<abi::Component> = Static(&abi::Component {
    unknown: abi::Unknown {
        query,
        add_ref: keep,
        release: keep,
    },
    initialize: {
        unsafe extern "system" fn initialize(_: Obj, host: Obj) -> i32 {
            // Beatrice giữ con trỏ này; host không đưa thì từ chối luôn.
            if host.is_null() { abi::FALSE } else { abi::OK }
        }
        initialize
    },
    terminate: none,
    controller_id: {
        unsafe extern "system" fn id(_: Obj, _: *mut Id) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        id
    },
    set_io_mode: {
        unsafe extern "system" fn mode(_: Obj, _: i32) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        mode
    },
    bus_count: {
        unsafe extern "system" fn count(_: Obj, _: i32, _: i32) -> i32 {
            1
        }
        count
    },
    bus_info: {
        unsafe extern "system" fn info(_: Obj, _: i32, _: i32, _: i32, _: *mut c_void) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        info
    },
    routing: {
        unsafe extern "system" fn routing(_: Obj, _: *mut c_void, _: *mut c_void) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        routing
    },
    activate_bus,
    set_active: switch,
    set_state,
    get_state: {
        unsafe extern "system" fn state(_: Obj, _: Obj) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        state
    },
});

// --- Processor ---

unsafe extern "system" fn arrangements(
    _: Obj,
    input: *mut u64,
    inputs: i32,
    output: *mut u64,
    outputs: i32,
) -> i32 {
    // SAFETY: hai mảng dài ít nhất một phần tử khi số bus là 1.
    let mono =
        unsafe { inputs == 1 && outputs == 1 && *input == abi::MONO && *output == abi::MONO };
    if mono { abi::OK } else { abi::FALSE }
}

unsafe extern "system" fn setup(_: Obj, setup: *mut abi::Setup) -> i32 {
    // SAFETY: host đưa struct đúng kiểu.
    let setup = unsafe { &*setup };
    if setup.sample_rate == 48_000.0 && setup.sample_size == 0 {
        abi::OK
    } else {
        abi::FALSE
    }
}

/// Bận CPU thật, như một engine đang tính.
fn spin(time: Duration) {
    let started = Instant::now();
    while started.elapsed() < time {
        std::hint::spin_loop();
    }
}

unsafe extern "system" fn process(_: Obj, data: *mut abi::Data) -> i32 {
    let mut engine = ENGINE.lock().unwrap();
    let engine = &mut *engine;
    // SAFETY: host đưa `Data` cùng mọi buffer trong đó sống suốt lệnh gọi, mỗi bus một kênh dài `samples` mẫu.
    let (input, output) = unsafe {
        let data = &mut *data;
        if !data.changes.is_null() {
            let table = vtable::<abi::ParameterChanges>(data.changes);
            for i in 0..(table.count)(data.changes) {
                let queue = (table.data)(data.changes, i);
                let table = vtable::<abi::ParamValueQueue>(queue);
                let (mut offset, mut value) = (0, 0.0);
                let last = (table.count)(queue) - 1;
                (table.point)(queue, last, &raw mut offset, &raw mut value);
                if (table.id)(queue) == 4 {
                    engine.pitch = value;
                }
            }
        }
        let n = data.samples as usize;
        (
            std::slice::from_raw_parts(*(*data.input).buffers, n),
            std::slice::from_raw_parts_mut(*(*data.output).buffers, n),
        )
    };
    engine.frames += 1;
    let late = engine.frames > engine.from;
    match &*engine.behaviour {
        "work" => spin(Duration::from_micros(engine.from)),
        "crash" if late => std::process::abort(),
        "hang" if late => loop {
            std::thread::sleep(Duration::from_secs(1));
        },
        "slow" if late => std::thread::sleep(Duration::from_millis(25)),
        "chatty" => println!("{{\"event\":\"failed\",\"problem\":\"hung\"}} rác từ plugin"),
        _ => {}
    }
    for (x, y) in input.iter().zip(output) {
        let old = std::mem::replace(&mut engine.line[engine.at], *x);
        engine.at = (engine.at + 1) % LATENCY;
        *y = match &*engine.behaviour {
            "silent" => 0.0,
            "nan" if late => f32::NAN,
            _ => -2.0 * engine.pitch as f32 * old,
        };
    }
    abi::OK
}

static PROCESSOR: Static<abi::Processor> = Static(&abi::Processor {
    unknown: abi::Unknown {
        query,
        add_ref: keep,
        release: keep,
    },
    set_arrangements: arrangements,
    get_arrangement: {
        unsafe extern "system" fn get(_: Obj, _: i32, _: i32, _: *mut u64) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        get
    },
    can_process: {
        unsafe extern "system" fn can(_: Obj, size: i32) -> i32 {
            if size == 0 { abi::OK } else { abi::FALSE }
        }
        can
    },
    latency: {
        unsafe extern "system" fn latency(_: Obj) -> u32 {
            LATENCY as u32
        }
        latency
    },
    setup,
    set_processing: {
        unsafe extern "system" fn processing(_: Obj, _: u8) -> i32 {
            abi::NOT_IMPLEMENTED
        }
        processing
    },
    process,
    tail: {
        unsafe extern "system" fn tail(_: Obj) -> u32 {
            0
        }
        tail
    },
});
