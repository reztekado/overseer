// SPDX-License-Identifier: AGPL-3.0-only

//! Interface to the ALSA library for recording, which opens at the first use.
//!
//! It has only the functions that overseer needs. The program starts also on a
//! computer without this library, and [`Library::load`] then gives an error. On
//! Windows, this crate is empty.

#![cfg(target_os = "linux")]

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::fmt;
use std::ptr::null_mut;
use std::sync::OnceLock;

const LIBRARY: &str = "libasound.so.2";
const CAPTURE: c_int = 1;
/// Functions return at once, also if the card is in use or has no samples.
const NONBLOCK: c_int = 1;
const ACCESS_INTERLEAVED: c_int = 3;
/// There are no samples at this time.
const EAGAIN: c_int = -11;

/// An error number of Linux or ALSA, which is negative, and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// The number.
    pub code: i32,
    /// The text of the ALSA library.
    pub text: String,
}

impl Error {
    /// A different program uses the card.
    pub const BUSY: i32 = -16;
    /// The card is not there any more.
    pub const NO_DEVICE: i32 = -19;
    /// Samples are lost, because nobody read them in time.
    pub const OVERRUN: i32 = -32;
    /// There is no card with this name.
    pub const NOT_FOUND: i32 = -2;
    /// The user does not have the permission to use the card.
    pub const NO_PERMISSION: i32 = -13;
    /// The computer was in the sleep mode.
    pub const SUSPENDED: i32 = -86;
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for Error {}

/// The sample formats of ALSA that overseer can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Format {
    /// 16 bits in 2 bytes.
    S16 = 2,
    /// 24 bits in the low part of 4 bytes.
    S24 = 6,
    /// 32 bits in 4 bytes.
    S32 = 10,
    /// Floating point in 4 bytes.
    Float = 14,
    /// 24 bits in 3 bytes.
    S24In3 = 32,
}

impl Format {
    fn bytes(self) -> usize {
        match self {
            Self::S16 => 2,
            Self::S24In3 => 3,
            Self::S24 | Self::S32 | Self::Float => 4,
        }
    }
}

/// A recording device of a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// The short name of the card, which only this card has.
    pub card: String,
    /// The long name of the card.
    pub card_name: String,
    /// The number of the device on this card.
    pub number: u32,
}

/// Makes the table of the C functions, and the function that fills it.
macro_rules! functions {
    ($($name:ident($($type:ty),*) -> $result:ty;)*) => {
        struct Functions {
            $($name: unsafe extern "C" fn($($type),*) -> $result,)*
        }

        impl Functions {
            fn load(library: &libloading::Library) -> Result<Self, libloading::Error> {
                Ok(Self {
                    $(
                        // SAFETY: the types agree with <alsa/asoundlib.h>. The
                        // library stays open until the end of the program.
                        $name: *unsafe {
                            library.get(concat!(stringify!($name), "\0").as_bytes())
                        }?,
                    )*
                })
            }
        }
    };
}

type Pointer = *mut c_void;

functions! {
    snd_strerror(c_int) -> *const c_char;
    snd_card_next(*mut c_int) -> c_int;
    snd_ctl_open(*mut Pointer, *const c_char, c_int) -> c_int;
    snd_ctl_close(Pointer) -> c_int;
    snd_ctl_card_info(Pointer, Pointer) -> c_int;
    snd_ctl_card_info_malloc(*mut Pointer) -> c_int;
    snd_ctl_card_info_free(Pointer) -> ();
    snd_ctl_card_info_get_id(Pointer) -> *const c_char;
    snd_ctl_card_info_get_name(Pointer) -> *const c_char;
    snd_ctl_pcm_next_device(Pointer, *mut c_int) -> c_int;
    snd_ctl_pcm_info(Pointer, Pointer) -> c_int;
    snd_pcm_info_malloc(*mut Pointer) -> c_int;
    snd_pcm_info_free(Pointer) -> ();
    snd_pcm_info_set_device(Pointer, c_uint) -> ();
    snd_pcm_info_set_subdevice(Pointer, c_uint) -> ();
    snd_pcm_info_set_stream(Pointer, c_int) -> ();
    snd_pcm_open(*mut Pointer, *const c_char, c_int, c_int) -> c_int;
    snd_pcm_close(Pointer) -> c_int;
    snd_pcm_prepare(Pointer) -> c_int;
    snd_pcm_start(Pointer) -> c_int;
    snd_pcm_avail(Pointer) -> c_long;
    snd_pcm_readi(Pointer, Pointer, c_ulong) -> c_long;
    snd_pcm_hw_params(Pointer, Pointer) -> c_int;
    snd_pcm_hw_params_malloc(*mut Pointer) -> c_int;
    snd_pcm_hw_params_free(Pointer) -> ();
    snd_pcm_hw_params_any(Pointer, Pointer) -> c_int;
    snd_pcm_hw_params_set_access(Pointer, Pointer, c_int) -> c_int;
    snd_pcm_hw_params_test_format(Pointer, Pointer, c_int) -> c_int;
    snd_pcm_hw_params_set_format(Pointer, Pointer, c_int) -> c_int;
    snd_pcm_hw_params_test_rate(Pointer, Pointer, c_uint, c_int) -> c_int;
    snd_pcm_hw_params_set_rate(Pointer, Pointer, c_uint, c_int) -> c_int;
    snd_pcm_hw_params_get_channels_max(Pointer, *mut c_uint) -> c_int;
    snd_pcm_hw_params_set_channels(Pointer, Pointer, c_uint) -> c_int;
    snd_pcm_hw_params_set_buffer_time_near(Pointer, Pointer, *mut c_uint, *mut c_int) -> c_int;
    snd_pcm_hw_params_get_sbits(Pointer) -> c_int;
}

/// The open ALSA library.
#[derive(Clone, Copy)]
pub struct Library(&'static Functions);

impl fmt::Debug for Library {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Library")
    }
}

impl Library {
    /// Opens the library, or gives the reason why this is not possible.
    pub fn load() -> Result<Self, String> {
        static FUNCTIONS: OnceLock<Result<Functions, String>> = OnceLock::new();
        FUNCTIONS
            .get_or_init(|| {
                // SAFETY: the start of the ALSA library has no conditions.
                let library =
                    unsafe { libloading::Library::new(LIBRARY) }.map_err(|e| e.to_string())?;
                let functions = Functions::load(&library).map_err(|e| e.to_string())?;
                // The functions must stay in the memory.
                std::mem::forget(library);
                Ok(functions)
            })
            .as_ref()
            .map(Self)
            .map_err(Clone::clone)
    }

    fn check(self, code: c_int) -> Result<c_int, Error> {
        if code >= 0 {
            return Ok(code);
        }
        // SAFETY: the function accepts each number.
        let text = unsafe { text((self.0.snd_strerror)(code)) };
        Err(Error { code, text })
    }

    /// The recording devices of all the cards.
    pub fn devices(self) -> Result<Vec<Device>, Error> {
        let mut devices = Vec::new();
        let mut card = -1;
        loop {
            // SAFETY: the pointer is valid during the call.
            self.check(unsafe { (self.0.snd_card_next)(&mut card) })?;
            if card < 0 {
                return Ok(devices);
            }
            // The user can remove a card between the two calls.
            match self.devices_of_card(card, &mut devices) {
                Err(error) if error.code != Error::NO_DEVICE => return Err(error),
                _ => {}
            }
        }
    }

    fn devices_of_card(self, card: c_int, devices: &mut Vec<Device>) -> Result<(), Error> {
        let f = self.0;
        let name = c_text(&format!("hw:{card}"));
        // SAFETY: each pointer comes from the ALSA function that makes it, the
        // name ends with zero, and `Owned` releases the pointers one time.
        unsafe {
            let mut control = null_mut();
            self.check((f.snd_ctl_open)(&mut control, name.as_ptr(), 0))?;
            let control = Owned(control, |p| {
                (f.snd_ctl_close)(p);
            });
            let mut info = null_mut();
            self.check((f.snd_ctl_card_info_malloc)(&mut info))?;
            let info = Owned(info, |p| (f.snd_ctl_card_info_free)(p));
            self.check((f.snd_ctl_card_info)(control.0, info.0))?;
            let card = text((f.snd_ctl_card_info_get_id)(info.0));
            let card_name = text((f.snd_ctl_card_info_get_name)(info.0));

            let mut pcm = null_mut();
            self.check((f.snd_pcm_info_malloc)(&mut pcm))?;
            let pcm = Owned(pcm, |p| (f.snd_pcm_info_free)(p));
            let mut number = -1;
            loop {
                self.check((f.snd_ctl_pcm_next_device)(control.0, &mut number))?;
                let Ok(device) = u32::try_from(number) else {
                    return Ok(());
                };
                (f.snd_pcm_info_set_device)(pcm.0, device);
                (f.snd_pcm_info_set_subdevice)(pcm.0, 0);
                (f.snd_pcm_info_set_stream)(pcm.0, CAPTURE);
                // An error shows that this device can only play.
                if (f.snd_ctl_pcm_info)(control.0, pcm.0) >= 0 {
                    devices.push(Device {
                        card: card.clone(),
                        card_name: card_name.clone(),
                        number: device,
                    });
                }
            }
        }
    }

    /// Opens a device for recording. It does not wait for a card in use.
    pub fn open(self, name: &str) -> Result<Pcm, Error> {
        let name = c_text(name);
        let mut pcm = null_mut();
        // SAFETY: the pointers are valid during the call.
        self.check(unsafe { (self.0.snd_pcm_open)(&mut pcm, name.as_ptr(), CAPTURE, NONBLOCK) })?;
        Ok(Pcm {
            library: self,
            pcm,
            frame_bytes: 0,
        })
    }
}

/// Reads a text of the library.
///
/// # Safety
///
/// The pointer must be null, or a text that ends with zero.
unsafe fn text(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    // SAFETY: refer to the condition above.
    unsafe { CStr::from_ptr(pointer) }
        .to_string_lossy()
        .into_owned()
}

/// A text for the library, until the first zero.
fn c_text(text: &str) -> CString {
    let bytes = text
        .bytes()
        .take_while(|byte| *byte != 0)
        .collect::<Vec<_>>();
    CString::new(bytes).unwrap_or_default()
}

/// A pointer of the library, and the function that releases it.
struct Owned<F: Fn(Pointer)>(Pointer, F);

impl<F: Fn(Pointer)> Drop for Owned<F> {
    fn drop(&mut self) {
        (self.1)(self.0);
    }
}

/// An open device. It closes when this value goes out of scope.
pub struct Pcm {
    library: Library,
    pcm: Pointer,
    /// The size of one frame, or 0 before the start.
    frame_bytes: usize,
}

// SAFETY: a different thread can use the device, but only one at a time, because
// all the functions that change it need `&mut self`.
unsafe impl Send for Pcm {}

impl Pcm {
    /// Calls the function with all the settings that the device has.
    fn with_settings<T>(
        &self,
        function: impl FnOnce(&Functions, Pointer, Pointer) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let f = self.library.0;
        let mut params = null_mut();
        // SAFETY: the pointer is valid, and `Owned` releases it one time.
        let result = unsafe { (f.snd_pcm_hw_params_malloc)(&mut params) };
        self.library.check(result)?;
        // SAFETY: the pointer comes from the function above.
        let params = Owned(params, |p| unsafe { (f.snd_pcm_hw_params_free)(p) });
        // SAFETY: the two pointers are valid.
        let result = unsafe { (f.snd_pcm_hw_params_any)(self.pcm, params.0) };
        self.library.check(result)?;
        function(f, self.pcm, params.0)
    }

    /// The highest number of channels, at this rate or at all the rates.
    pub fn channels(&self, rate_hz: Option<u32>) -> Result<u32, Error> {
        self.with_settings(|f, pcm, params| {
            let mut channels = 0;
            // SAFETY: the pointers are valid during the calls.
            unsafe {
                if let Some(rate_hz) = rate_hz {
                    self.library
                        .check((f.snd_pcm_hw_params_set_rate)(pcm, params, rate_hz, 0))?;
                }
                self.library.check((f.snd_pcm_hw_params_get_channels_max)(
                    params,
                    &mut channels,
                ))?;
            }
            Ok(channels)
        })
    }

    /// True if the device itself has this rate.
    pub fn has_rate(&self, rate_hz: u32) -> Result<bool, Error> {
        self.with_settings(|f, pcm, params| {
            // SAFETY: the pointers are valid during the call.
            Ok(unsafe { (f.snd_pcm_hw_params_test_rate)(pcm, params, rate_hz, 0) } == 0)
        })
    }

    /// The number of bits that the converter of the card has in this format, or
    /// `None` if the device does not have the format. The number is 0 if the
    /// driver does not tell it.
    pub fn bits(&self, format: Format) -> Result<Option<u32>, Error> {
        self.with_settings(|f, pcm, params| {
            // SAFETY: the pointers are valid during the calls.
            unsafe {
                if (f.snd_pcm_hw_params_test_format)(pcm, params, format as c_int) != 0 {
                    return Ok(None);
                }
                self.library.check((f.snd_pcm_hw_params_set_format)(
                    pcm,
                    params,
                    format as c_int,
                ))?;
                let bits = (f.snd_pcm_hw_params_get_sbits)(params);
                Ok(Some(u32::try_from(bits).unwrap_or(0)))
            }
        })
    }

    /// Selects exactly these settings, and starts the recording.
    ///
    /// The memory of the card has approximately the length `buffer_us`, in
    /// microseconds.
    pub fn start(
        &mut self,
        format: Format,
        rate_hz: u32,
        channels: u32,
        buffer_us: u32,
    ) -> Result<(), Error> {
        let library = self.library;
        self.with_settings(|f, pcm, params| {
            let format = format as c_int;
            let mut time = buffer_us;
            // SAFETY: the pointers are valid during the calls. The last call also
            // prepares the device.
            unsafe {
                let access = ACCESS_INTERLEAVED;
                library.check((f.snd_pcm_hw_params_set_access)(pcm, params, access))?;
                library.check((f.snd_pcm_hw_params_set_format)(pcm, params, format))?;
                library.check((f.snd_pcm_hw_params_set_rate)(pcm, params, rate_hz, 0))?;
                library.check((f.snd_pcm_hw_params_set_channels)(pcm, params, channels))?;
                library.check((f.snd_pcm_hw_params_set_buffer_time_near)(
                    pcm,
                    params,
                    &mut time,
                    null_mut(),
                ))?;
                library.check((f.snd_pcm_hw_params)(pcm, params))
            }
        })?;
        self.frame_bytes = format.bytes() * channels as usize;
        // SAFETY: the device is open.
        library.check(unsafe { (library.0.snd_pcm_start)(self.pcm) })?;
        Ok(())
    }

    /// Reads samples of all the channels, without a wait. The result is the
    /// number of frames, and it can be zero.
    pub fn read(&mut self, bytes: &mut [u8]) -> Result<usize, Error> {
        let Some(frames) = bytes.len().checked_div(self.frame_bytes) else {
            // The device did not start.
            return Ok(0);
        };
        // SAFETY: the memory has room for this number of frames.
        let count = unsafe {
            (self.library.0.snd_pcm_readi)(self.pcm, bytes.as_mut_ptr().cast(), frames as c_ulong)
        };
        if count == c_long::from(EAGAIN) {
            return Ok(0);
        }
        self.count(count)
    }

    /// Converts a number of frames, or a negative error number.
    fn count(&self, count: c_long) -> Result<usize, Error> {
        match usize::try_from(count) {
            Ok(count) => Ok(count),
            // The error numbers are small.
            Err(_) => self.library.check(count as c_int).map(|_| 0),
        }
    }

    /// The number of frames that the next call of [`Pcm::read`] can give.
    pub fn available(&mut self) -> Result<usize, Error> {
        // SAFETY: the device is open.
        let count = unsafe { (self.library.0.snd_pcm_avail)(self.pcm) };
        self.count(count)
    }

    /// Starts again after a loss.
    pub fn restart(&mut self) -> Result<(), Error> {
        // SAFETY: the device is open.
        let result = unsafe { (self.library.0.snd_pcm_prepare)(self.pcm) };
        self.library.check(result)?;
        // SAFETY: the device is open.
        let result = unsafe { (self.library.0.snd_pcm_start)(self.pcm) };
        self.library.check(result)?;
        Ok(())
    }
}

impl Drop for Pcm {
    fn drop(&mut self) {
        // SAFETY: the device is open, and nobody uses it after this call.
        unsafe { (self.library.0.snd_pcm_close)(self.pcm) };
    }
}
