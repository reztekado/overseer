// SPDX-License-Identifier: AGPL-3.0-only

//! Interface to the PipeWire library, which opens at the first use.
//!
//! The C adapter in `csrc` uses the headers of PipeWire. The program starts
//! also on a computer without PipeWire, and [`Library::load`] then gives an
//! error. On Windows, this crate is empty.

#![cfg(target_os = "linux")]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::OnceLock;

/// The C declarations. Refer to `csrc/adapter.h`.
mod c {
    use super::{Cycle, Status, c_char, c_int, c_void};

    pub const OK: c_int = 0;
    pub const NO_DEVICE: c_int = 2;
    pub const CHANNELS: c_int = 3;

    pub const END_REMOVED: c_int = 1;
    pub const END_RATE: c_int = 2;

    pub const MESSAGE_SIZE: usize = 256;

    #[repr(C)]
    pub struct Device {
        pub name: *const c_char,
        pub description: *const c_char,
        pub channels: u32,
        pub rate_min: u32,
        pub rate_max: u32,
    }

    #[repr(C)]
    pub struct Stream {
        _private: [u8; 0],
    }

    #[repr(C)]
    pub struct Player {
        _private: [u8; 0],
    }

    pub type FillFn = unsafe extern "C" fn(*mut c_void, *mut u8, usize);
    pub type DeviceFn = unsafe extern "C" fn(*mut c_void, *const Device);
    pub type ProcessFn = unsafe extern "C" fn(*mut c_void, *const Cycle, *const u8, usize);
    pub type EndFn = unsafe extern "C" fn(*mut c_void, c_int, i32);

    unsafe extern "C" {
        pub fn ovpw_load(file: *const c_char, message: *mut c_char) -> c_int;
        pub fn ovpw_devices(
            outputs: c_int,
            found: DeviceFn,
            user: *mut c_void,
            message: *mut c_char,
        ) -> c_int;
        pub fn ovpw_play(
            device: *const c_char,
            rate: u32,
            channels: u32,
            fill: FillFn,
            user: *mut c_void,
            player: *mut *mut Player,
            message: *mut c_char,
        ) -> c_int;
        pub fn ovpw_play_ended(player: *mut Player) -> c_int;
        pub fn ovpw_play_close(player: *mut Player);
        pub fn ovpw_open(
            device: *const c_char,
            rate: u32,
            channels: u32,
            process: ProcessFn,
            end: EndFn,
            user: *mut c_void,
            stream: *mut *mut Stream,
            message: *mut c_char,
        ) -> c_int;
        pub fn ovpw_status(stream: *mut Stream, status: *mut Status);
        pub fn ovpw_start(stream: *mut Stream);
        pub fn ovpw_close(stream: *mut Stream);
    }
}

/// The reason why PipeWire did not do a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The library or the service is not available. The text gives the reason.
    NotAvailable(String),
    /// There is no input device with this name.
    NoDevice,
    /// The device now has a different number of channels.
    Channels,
}

/// A device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// The technical name, which stays the same.
    pub name: String,
    /// The name for persons.
    pub description: String,
    /// The number of channels, or 0 if it is not known.
    pub channels: u32,
    /// The lowest sample rate in hertz, or 0 if it is not known.
    pub rate_min_hz: u32,
    /// The highest sample rate in hertz, or 0 if it is not known.
    pub rate_max_hz: u32,
}

/// The state of the clock for one block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Cycle {
    /// The position of the first frame, in frames.
    pub position: u64,
    /// The start of the cycle, in nanoseconds.
    pub time_ns: u64,
    /// The total number of frames that the device lost. PipeWire estimates it.
    pub xrun: u64,
}

/// What PipeWire told about the stream. A value is 0 until it is known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Status {
    /// 1 if the stream operates.
    pub streaming: u32,
    /// The number of channels of the device and of the stream.
    pub channels: u32,
    /// The rate of the PipeWire graph in hertz.
    pub graph_rate_hz: u32,
    /// The rate of the device in hertz.
    pub device_rate_hz: u32,
    /// The number of bits of the device. For floating point, it is 24.
    pub device_bits: u32,
    /// 1 if the software volume of the device is 100 %, 2 if it is not.
    pub device_volume: u32,
    /// The same for our stream.
    pub stream_volume: u32,
    /// 1 if the device is the clock of the graph, 2 if it is not.
    pub clock_of_device: u32,
    /// 1 if a different source is or was connected to our stream.
    pub other_source: u32,
}

/// Why a stream ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The device is not there any more.
    Removed,
    /// The graph now has this rate in hertz.
    Rate(u32),
    /// PipeWire gave this error number.
    Failed(i32),
}

/// The receiver of the samples.
pub trait Handler: Send {
    /// A block with 32-bit floating point samples, frame after frame.
    ///
    /// This is in the audio thread of PipeWire. It must not wait, reserve
    /// memory or use files.
    fn process(&mut self, cycle: &Cycle, bytes: &[u8]);

    /// The stream ended. There are no more calls after this one.
    fn end(&mut self, reason: End);
}

/// The open PipeWire library.
#[derive(Clone, Copy, Debug)]
pub struct Library(());

impl Library {
    /// Opens the library at the first call. All later calls give the same result.
    pub fn load() -> Result<Self, Error> {
        static LIBRARY: OnceLock<Result<Library, Error>> = OnceLock::new();
        LIBRARY
            .get_or_init(|| Self::load_file(c"libpipewire-0.3.so.0"))
            .clone()
    }

    fn load_file(file: &CStr) -> Result<Self, Error> {
        let mut message = Message::new();
        // SAFETY: `file` ends with a zero, and the message has the size that
        // the C code expects. `load` calls this one time.
        let result = unsafe { c::ovpw_load(file.as_ptr(), message.pointer()) };
        match result {
            c::OK => Ok(Self(())),
            _ => Err(Error::NotAvailable(message.text())),
        }
    }

    /// The input devices that are available now.
    pub fn devices(self) -> Result<Vec<Device>, Error> {
        self.list(false)
    }

    /// The output devices that are available now.
    pub fn outputs(self) -> Result<Vec<Device>, Error> {
        self.list(true)
    }

    fn list(self, outputs: bool) -> Result<Vec<Device>, Error> {
        let mut devices: Vec<Device> = Vec::new();
        let mut message = Message::new();
        let user = (&raw mut devices).cast();
        // SAFETY: the library is open. `add_device` gets the pointer to the
        // list only during this call.
        let result =
            unsafe { c::ovpw_devices(c_int::from(outputs), add_device, user, message.pointer()) };
        if result != c::OK {
            return Err(Error::NotAvailable(message.text()));
        }
        devices.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(devices)
    }

    /// Opens a device. `channels` is the number from [`Library::devices`].
    ///
    /// The handler gets no samples before [`Stream::start`].
    pub fn open(
        self,
        device: &str,
        rate_hz: u32,
        channels: u32,
        handler: Box<dyn Handler>,
    ) -> Result<Stream, Error> {
        let name = CString::new(device).map_err(|_| Error::NoDevice)?;
        let mut message = Message::new();
        let mut stream = std::ptr::null_mut();
        // The C code keeps a pointer to the box, because a pointer to a trait
        // object is too large for a C pointer.
        let handler = Box::into_raw(Box::new(handler));
        // SAFETY: the library is open, and all the pointers are correct during
        // the call. `handler` stays in memory until `Stream::drop`, or until
        // the end of this function if there is an error.
        let result = unsafe {
            c::ovpw_open(
                name.as_ptr(),
                rate_hz,
                channels,
                process,
                end,
                handler.cast(),
                &raw mut stream,
                message.pointer(),
            )
        };
        if result == c::OK {
            return Ok(Stream { stream, handler });
        }
        // SAFETY: the pointer came from `Box::into_raw`. After an error, the C
        // code has no threads and does not use it.
        drop(unsafe { Box::from_raw(handler) });
        Err(match result {
            c::NO_DEVICE => Error::NoDevice,
            c::CHANNELS => Error::Channels,
            _ => Error::NotAvailable(message.text()),
        })
    }

    /// Plays sound on a device, or on the usual device of the user.
    ///
    /// `channels` is 1 or 2. PipeWire can convert the rate and the level.
    pub fn play<S: Source>(
        self,
        device: Option<&str>,
        rate_hz: u32,
        channels: u32,
        source: S,
    ) -> Result<Player<S>, Error> {
        let name = device
            .map(CString::new)
            .transpose()
            .map_err(|_| Error::NoDevice)?;
        let mut message = Message::new();
        let mut player = std::ptr::null_mut();
        let source = Box::into_raw(Box::new(source));
        // SAFETY: the library is open, and all the pointers are correct during
        // the call. `source` stays in memory until `Player::drop`, or until the
        // end of this function if there is an error.
        let result = unsafe {
            c::ovpw_play(
                name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
                rate_hz,
                channels,
                fill::<S>,
                source.cast(),
                &raw mut player,
                message.pointer(),
            )
        };
        if result == c::OK {
            return Ok(Player { player, source });
        }
        // SAFETY: the pointer came from `Box::into_raw`. After an error, the C
        // code has no threads and does not use it.
        drop(unsafe { Box::from_raw(source) });
        Err(Error::NotAvailable(message.text()))
    }
}

/// The source of the sound for an output.
pub trait Source: Send {
    /// Fills the block with 32-bit floating point samples, frame after frame.
    ///
    /// This is in the audio thread of PipeWire. It must not wait, reserve
    /// memory or use files.
    fn fill(&mut self, bytes: &mut [u8]);
}

/// An open output. The sound stops when this value goes out of scope.
#[derive(Debug)]
pub struct Player<S: Source> {
    player: *mut c::Player,
    source: *mut S,
}

// SAFETY: a player belongs to no thread. The C code locks the loop where this is
// necessary, and the source is `Send`.
unsafe impl<S: Source> Send for Player<S> {}

impl<S: Source> Player<S> {
    /// True if PipeWire closed the stream.
    pub fn is_ended(&self) -> bool {
        // SAFETY: the player is open until `drop`.
        unsafe { c::ovpw_play_ended(self.player) != 0 }
    }
}

impl<S: Source> Drop for Player<S> {
    fn drop(&mut self) {
        // SAFETY: this is the only call for this player. After it, the C code has
        // no threads that use the source, so the box can go.
        unsafe {
            c::ovpw_play_close(self.player);
            drop(Box::from_raw(self.source));
        }
    }
}

unsafe extern "C" fn fill<S: Source>(user: *mut c_void, bytes: *mut u8, size: usize) {
    // SAFETY: `user` is the source of an open player, and only the data thread
    // uses it. `bytes` is the memory of a block, which is not null. PipeWire
    // makes this memory with known values, and nothing else uses it now.
    let (source, bytes) = unsafe {
        (
            &mut *user.cast::<S>(),
            std::slice::from_raw_parts_mut(bytes, size),
        )
    };
    source.fill(bytes);
}

/// An open input. The device closes when this value goes out of scope.
#[derive(Debug)]
pub struct Stream {
    stream: *mut c::Stream,
    handler: *mut Box<dyn Handler>,
}

// SAFETY: a stream belongs to no thread. The C code locks the loop where this is
// necessary, and the handler is `Send`.
unsafe impl Send for Stream {}
// SAFETY: with a shared reference, only `status` and `start` are possible. They
// use only atomic values.
unsafe impl Sync for Stream {}

impl Stream {
    /// What PipeWire told about the stream until now.
    pub fn status(&self) -> Status {
        let mut status = Status::default();
        // SAFETY: the stream is open until `drop`.
        unsafe { c::ovpw_status(self.stream, &raw mut status) };
        status
    }

    /// Starts to give the samples to the handler.
    pub fn start(&self) {
        // SAFETY: the stream is open until `drop`.
        unsafe { c::ovpw_start(self.stream) };
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: this is the only call for this stream. After it, the C code
        // has no threads that use the handler, so the box can go.
        unsafe {
            c::ovpw_close(self.stream);
            drop(Box::from_raw(self.handler));
        }
    }
}

unsafe extern "C" fn add_device(user: *mut c_void, device: *const c::Device) {
    // SAFETY: `user` is the list in `Library::devices`, and nothing else uses it
    // during the call. The device and its texts are correct during this call.
    let (devices, device, name, description) = unsafe {
        let device = &*device;
        (
            &mut *user.cast::<Vec<Device>>(),
            device,
            CStr::from_ptr(device.name),
            CStr::from_ptr(device.description),
        )
    };
    devices.push(Device {
        name: name.to_string_lossy().into_owned(),
        description: description.to_string_lossy().into_owned(),
        channels: device.channels,
        rate_min_hz: device.rate_min,
        rate_max_hz: device.rate_max,
    });
}

unsafe extern "C" fn process(
    user: *mut c_void,
    cycle: *const Cycle,
    bytes: *const u8,
    size: usize,
) {
    // SAFETY: `user` is the handler of an open stream. The C code calls
    // `process` only in the data thread, and `end` only after the last call of
    // `process`. Thus there is only one reference. The other pointers are
    // correct during this call, and `bytes` is not null.
    let (handler, cycle, bytes) = unsafe {
        (
            &mut *user.cast::<Box<dyn Handler>>(),
            &*cycle,
            std::slice::from_raw_parts(bytes, size),
        )
    };
    handler.process(cycle, bytes);
}

unsafe extern "C" fn end(user: *mut c_void, reason: c_int, value: i32) {
    // SAFETY: refer to `process`.
    let handler = unsafe { &mut *user.cast::<Box<dyn Handler>>() };
    handler.end(match reason {
        c::END_REMOVED => End::Removed,
        c::END_RATE => End::Rate(value.cast_unsigned()),
        _ => End::Failed(value),
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_library_is_an_error_and_not_a_crash() {
        let result = Library::load_file(c"libpipewire-missing.so.0");
        assert!(
            matches!(&result, Err(Error::NotAvailable(text)) if text.contains("missing")),
            "{result:?}"
        );
    }

    #[test]
    fn a_library_without_the_functions_is_an_error() {
        let result = Library::load_file(c"libc.so.6");
        assert!(
            matches!(&result, Err(Error::NotAvailable(text)) if text.contains("pw_init")),
            "{result:?}"
        );
    }
}
