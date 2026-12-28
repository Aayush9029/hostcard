use std::ffi::{c_char, c_void};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IOServiceOpen(service: u32, task: u32, kind: u32, conn: *mut u32) -> i32;
    fn IOServiceClose(conn: u32) -> i32;
    fn IOObjectRelease(obj: u32) -> i32;
    fn IOConnectCallStructMethod(
        conn: u32,
        selector: u32,
        input: &Message,
        input_size: usize,
        output: &mut Message,
        output_size: &mut usize,
    ) -> i32;
}

// AppleSMC user client selector 2. Keep the unused version and power fields in the ABI.
#[repr(C)]
#[derive(Default)]
struct Message {
    key: u32,
    unused: [u8; 24],
    size: u32,
    kind: u32,
    attributes: [u8; 4],
    result: u8,
    status: u8,
    command: u8,
    pad: u8,
    index: u32,
    data: [u8; 32],
}
const _: () = assert!(size_of::<Message>() == 80);

pub struct Sensors {
    conn: u32,
    keys: Vec<Option<u32>>,
    package: Option<u32>,
}

impl Sensors {
    pub fn open(model: &str, cores: usize) -> Option<Self> {
        let keys: &[[u8; 4]] = match (model, cores) {
            ("Mac17,16", 18) => &b"048CGKORUXadgjmpuy".map(|suffix| [b'T', b'p', b'0', suffix]),
            ("Mac16,8", 14) => &[
                *b"Te06", *b"Te0T", *b"Te0A", *b"Te0I", *b"Tp1k", *b"Tp1o", *b"Tp1u", *b"Tp1x",
                *b"Tp20", *b"Tp23", *b"Tp26", *b"Tp29", *b"Tp2C", *b"Tp2G",
            ],
            _ => return None,
        };
        let mut conn = 0;
        unsafe {
            let matching = IOServiceMatching(c"AppleSMC".as_ptr());
            if matching.is_null() {
                return None;
            }
            let service = IOServiceGetMatchingService(0, matching);
            if service == 0 {
                return None;
            }
            #[allow(deprecated)]
            let rc = IOServiceOpen(service, libc::mach_task_self(), 0, &mut conn);
            IOObjectRelease(service);
            if rc != 0 {
                return None;
            }
        }
        let mut smc = Self {
            conn,
            keys: Vec::new(),
            package: None,
        };
        smc.keys = keys.iter().map(|key| smc.sensor(*key)).collect();
        if model == "Mac16,8" {
            smc.package = smc.sensor(*b"TCMz");
        }
        Some(smc)
    }

    fn sensor(&self, bytes: [u8; 4]) -> Option<u32> {
        let key = u32::from_be_bytes(bytes);
        let info = self.call(Message {
            key,
            command: 9,
            ..Message::default()
        })?;
        (info.size == 4 && info.kind.to_be_bytes() == *b"flt ").then_some(key)
    }

    fn call(&self, request: Message) -> Option<Message> {
        let mut reply = Message::default();
        let mut size = size_of::<Message>();
        let rc = unsafe {
            IOConnectCallStructMethod(self.conn, 2, &request, size, &mut reply, &mut size)
        };
        (rc == 0 && size == size_of::<Message>() && reply.result == 0).then_some(reply)
    }

    fn temperature(&self, key: Option<u32>) -> Option<f32> {
        let reply = self.call(Message {
            key: key?,
            size: 4,
            command: 5,
            ..Message::default()
        })?;
        let c = f32::from_ne_bytes(reply.data[..4].try_into().ok()?);
        (c > 0.0 && c < 130.0).then_some(c)
    }

    pub fn read(&self) -> (Vec<Option<f32>>, Option<f32>) {
        (
            self.keys.iter().map(|key| self.temperature(*key)).collect(),
            self.temperature(self.package),
        )
    }
}

impl Drop for Sensors {
    fn drop(&mut self) {
        unsafe { IOServiceClose(self.conn) };
    }
}
