// SPDX-License-Identifier: AGPL-3.0-only

//! Interface to the ASIO drivers of Windows, for recording.
//!
//! The C++ adapter in `csrc` uses the interface files of the Steinberg ASIO
//! SDK. ASIO is a registered trademark of Steinberg Media Technologies GmbH. On
//! Linux, this crate is empty.

#![cfg(windows)]

#[cfg(feature = "simulated")]
pub mod simulated;

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::marker::PhantomData;

/// The C declarations. Refer to `csrc/adapter.h`.
mod c {
    use super::{Block, c_char, c_int, c_void};

    pub const OK: c_int = 0;
    pub const NO_DRIVER: c_int = 2;
    pub const BUSY: c_int = 3;

    pub const RESET: c_int = 1;
    pub const RATE: c_int = 2;

    pub const MESSAGE_SIZE: usize = 256;

    #[repr(C)]
    #[derive(Default)]
    pub struct Info {
        pub inputs: u32,
        pub format: i32,
    }

    pub type FoundFn = unsafe extern "C" fn(*mut c_void, *const c_char);
    pub type ProcessFn = unsafe extern "C" fn(*mut c_void, *const Block, *const u8, usize);

    unsafe extern "C" {
        pub fn ovas_drivers(found: FoundFn, user: *mut c_void);
        pub fn ovas_open(name: *const c_char, info: *mut Info, message: *mut c_char) -> c_int;
        pub fn ovas_has_rate(rate: f64) -> c_int;
        pub fn ovas_start(
            rate: f64,
            sample_size: u32,
            process: ProcessFn,
            user: *mut c_void,
            message: *mut c_char,
        ) -> c_int;
        pub fn ovas_poll(rate: *mut f64) -> c_int;
        pub fn ovas_stop();
        pub fn ovas_close();
    }
}

/// The reason why a driver did not do a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The text gives the reason, frequently in the words of the driver.
    Failed(String),
    /// There is no driver with this name.
    NoDriver,
    /// This program already uses an ASIO driver. Only one is possible.
    Busy,
}

/// The sample formats that overseer can read. ASIO has more, but they are rare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Format {
    /// 16 bits in 2 bytes.
    Int16 = 16,
    /// 24 bits in 3 bytes.
    Int24 = 17,
    /// 32 bits in 4 bytes.
    Int32 = 18,
    /// Floating point in 4 bytes.
    Float32 = 19,
    /// 24 bits in the low part of 4 bytes.
    Int24In32 = 27,
}

impl Format {
    const ALL: [Self; 5] = [
        Self::Int16,
        Self::Int24,
        Self::Int32,
        Self::Float32,
        Self::Int24In32,
    ];

    fn bytes(self) -> u32 {
        match self {
            Self::Int16 => 2,
            Self::Int24 => 3,
            Self::Int32 | Self::Float32 | Self::Int24In32 => 4,
        }
    }
}

/// The description of one block of samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Block {
    position: u64,
    time_ns: u64,
    has_position: u32,
    has_time: u32,
    lost: u32,
}

impl Block {
    /// The position of the first frame since the start, if the driver tells it.
    pub fn position(&self) -> Option<u64> {
        (self.has_position != 0).then_some(self.position)
    }

    /// The time of the first frame in nanoseconds, if the driver tells it.
    pub fn time_ns(&self) -> Option<u64> {
        (self.has_time != 0).then_some(self.time_ns)
    }

    /// True if the driver told that it lost samples before this block.
    pub fn lost(&self) -> bool {
        self.lost != 0
    }
}

/// The receiver of the samples.
pub trait Handler: Send {
    /// The samples of all the inputs, frame after frame.
    ///
    /// This is in the audio thread of the driver. It must not wait, reserve
    /// memory or use files.
    fn process(&mut self, block: &Block, bytes: &[u8]);
}

/// What the driver asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    /// Close the driver, and open it again.
    Reset,
    /// The driver now has this rate in hertz, or 0 if it has no clock. It gives
    /// no more samples.
    Rate(f64),
}

/// The names of the drivers in the Windows registry.
pub fn drivers() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    // SAFETY: `add_driver` gets the pointer to the list only during this call.
    unsafe { c::ovas_drivers(add_driver, (&raw mut names).cast()) };
    names
}

unsafe extern "C" fn add_driver(user: *mut c_void, name: *const c_char) {
    // SAFETY: `user` is the list in `drivers`, and nothing else uses it during
    // the call. The name ends with a zero.
    let (names, name) = unsafe { (&mut *user.cast::<Vec<String>>(), CStr::from_ptr(name)) };
    names.push(name.to_string_lossy().into_owned());
}

/// An open driver. It stays in the thread that opened it, and it closes when this
/// value goes out of scope.
#[derive(Debug)]
pub struct Driver {
    inputs: u32,
    format: Option<Format>,
    /// ASIO drivers do not permit a different thread.
    thread: PhantomData<*mut ()>,
}

impl Driver {
    /// Opens the driver with this name from [`drivers`].
    ///
    /// The thread must have no window, and it must not use other parts of COM in
    /// a different mode.
    pub fn open(name: &str) -> Result<Self, Error> {
        let name = CString::new(name).map_err(|_| Error::NoDriver)?;
        let mut info = c::Info::default();
        let mut message = Message::new();
        // SAFETY: the pointers are correct during the call.
        match unsafe { c::ovas_open(name.as_ptr(), &raw mut info, message.pointer()) } {
            c::OK => Ok(Self {
                inputs: info.inputs,
                format: Format::ALL
                    .into_iter()
                    .find(|format| *format as i32 == info.format),
                thread: PhantomData,
            }),
            c::NO_DRIVER => Err(Error::NoDriver),
            c::BUSY => Err(Error::Busy),
            _ => Err(Error::Failed(message.text())),
        }
    }

    /// The number of inputs.
    pub fn inputs(&self) -> u32 {
        self.inputs
    }

    /// The sample format, or `None` if overseer cannot read it. The driver
    /// selects it.
    pub fn format(&self) -> Option<Format> {
        self.format
    }

    /// True if the driver has this rate.
    pub fn has_rate(&self, rate_hz: u32) -> bool {
        // SAFETY: the driver is open, and this is its thread.
        unsafe { c::ovas_has_rate(f64::from(rate_hz)) != 0 }
    }

    /// Selects the rate, and records all the inputs. After an error, the handler
    /// comes back.
    pub fn start<H: Handler>(self, rate_hz: u32, handler: H) -> Result<Stream<H>, (Error, H)> {
        let Some(format) = self.format.filter(|_| self.inputs > 0) else {
            let reason = "The driver has no inputs that overseer can read";
            return Err((Error::Failed(reason.to_owned()), handler));
        };
        let handler = Box::into_raw(Box::new(handler));
        let mut message = Message::new();
        // SAFETY: the driver is open, and this is its thread. `handler` stays in
        // memory until `take_handler`, and `process` has the correct type.
        let result = unsafe {
            c::ovas_start(
                f64::from(rate_hz),
                format.bytes(),
                process::<H>,
                handler.cast(),
                message.pointer(),
            )
        };
        if result == c::OK {
            return Ok(Stream {
                handler,
                _driver: self,
            });
        }
        // SAFETY: the pointer came from `Box::into_raw`. After an error, the
        // adapter does not use it.
        let handler = unsafe { *Box::from_raw(handler) };
        Err((Error::Failed(message.text()), handler))
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: the driver is open, and this is its thread. A stream stops
        // before its driver closes.
        unsafe { c::ovas_close() };
    }
}

/// A recording. It stops when this value goes out of scope.
#[derive(Debug)]
pub struct Stream<H: Handler> {
    handler: *mut H,
    /// This field closes after `Stream::drop`.
    _driver: Driver,
}

impl<H: Handler> Stream<H> {
    /// Does the window messages of the driver, and gives its request, if there
    /// is one. Call it some times each second.
    pub fn poll(&mut self) -> Option<Request> {
        let mut rate_hz = 0.0;
        // SAFETY: the driver is open, and this is its thread.
        let requests = unsafe { c::ovas_poll(&raw mut rate_hz) };
        if requests & c::RATE != 0 {
            Some(Request::Rate(rate_hz))
        } else {
            (requests & c::RESET != 0).then_some(Request::Reset)
        }
    }

    /// Stops the recording, closes the driver, and gives the handler back.
    pub fn stop(mut self) -> H {
        let handler = self.take_handler();
        // This closes the driver. `drop` finds no handler.
        drop(self);
        *handler.expect("only this function and drop take the handler")
    }

    fn take_handler(&mut self) -> Option<Box<H>> {
        if self.handler.is_null() {
            return None;
        }
        // SAFETY: the driver is open, and this is its thread. After this call, the
        // driver does not use the handler. The pointer came from
        // `Box::into_raw`, and it is null after this function.
        unsafe {
            c::ovas_stop();
            let handler = std::mem::replace(&mut self.handler, std::ptr::null_mut());
            Some(Box::from_raw(handler))
        }
    }
}

impl<H: Handler> Drop for Stream<H> {
    fn drop(&mut self) {
        self.take_handler();
    }
}

unsafe extern "C" fn process<H: Handler>(
    user: *mut c_void,
    block: *const Block,
    bytes: *const u8,
    size: usize,
) {
    // SAFETY: `user` is the handler of an open stream, and the adapter never
    // calls this function two times at the same moment. The other pointers are
    // correct during this call, and `bytes` is not null.
    let (handler, block, bytes) = unsafe {
        (
            &mut *user.cast::<H>(),
            &*block,
            std::slice::from_raw_parts(bytes, size),
        )
    };
    handler.process(block, bytes);
}

/// Memory for the message of an error.
struct Message([c_char; c::MESSAGE_SIZE]);

impl Message {
    fn new() -> Self {
        Self([0; c::MESSAGE_SIZE])
    }

    fn pointer(&mut self) -> *mut c_char {
        self.0.as_mut_ptr()
    }

    fn text(&self) -> String {
        let bytes = self
            .0
            .iter()
            .map(|byte| u8::from_ne_bytes(byte.to_ne_bytes()));
        let bytes: Vec<u8> = bytes.take_while(|byte| *byte != 0).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}
