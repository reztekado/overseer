// SPDX-License-Identifier: AGPL-3.0-only

//! Interface to the RTL-SDR C library.
//!
//! This crate contains the unchanged source code of the Osmocom driver and of
//! libusb, and a small adapter of our own between the two. Refer to the folder
//! `native` for the versions. All the functions here are safe.
//!
//! Give a [`Device`] to a different thread if necessary, but only one thread at
//! a time can use it. The compiler makes sure of that.

mod ffi;
mod registers;
#[cfg(feature = "simulated")]
pub mod simulated;

use std::ffi::{CStr, c_char, c_int, c_void};
use std::fmt;
use std::ptr::{self, NonNull};

use registers::Registers;
pub use registers::filter_response;

/// The largest difference in Hz between the frequency that you ask for and the
/// real one. The steps of the tuner cause less than 20 Hz in the FM band.
const MAX_TUNING_ERROR: f64 = 1000.0;

/// The name of the step that sets the frequency.
const TUNING: &str = "the frequency";

/// The oscillator of the tuner is sometimes not stable at the first attempt.
const TUNING_ATTEMPTS: u32 = 3;

/// The message of the driver if the oscillator of the tuner is not stable.
const NOT_LOCKED: &str = "PLL not locked";

/// The bytes of a transfer must be a multiple of this number.
const USB_PACKET: usize = 512;

/// A dongle that is connected to the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The number for [`Device::open`]. It changes when a person connects or
    /// disconnects a dongle.
    pub index: u32,
    /// The name of this type of dongle in the driver.
    pub name: String,
    /// The serial number, or the reason why it is not possible to read it.
    pub serial: Result<String, Error>,
    /// The USB port, as in [`Device::connector`].
    pub connector: String,
}

/// The dongles that are connected now.
#[must_use]
pub fn list() -> Vec<Listed> {
    // SAFETY: the function has no conditions.
    let count = unsafe { ffi::rtlsdr_get_device_count() };
    (0..count)
        .map(|index| {
            // SAFETY: the driver returns a constant text, also for an index
            // that is not correct any more.
            let name = unsafe { CStr::from_ptr(ffi::rtlsdr_get_device_name(index)) };
            let mut serial = [0; 256];
            let mut state = ffi::State::new();
            let result = with_state(NonNull::from(&mut state), || {
                // SAFETY: the driver writes 256 bytes or less. It accepts null
                // pointers for the texts that are not necessary.
                unsafe {
                    ffi::rtlsdr_get_device_usb_strings(
                        index,
                        ptr::null_mut(),
                        ptr::null_mut(),
                        serial.as_mut_ptr().cast::<c_char>(),
                    )
                }
            });
            Listed {
                index,
                name: name.to_string_lossy().into_owned(),
                serial: if result == 0 {
                    Ok(text(&serial))
                } else {
                    Err(Error::from_usb(result, String::new()))
                },
                connector: text(&state.connector),
            }
        })
        .collect()
}

/// A problem with a dongle.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The dongle is not connected.
    NotFound,
    /// The user has no permission to use the dongle.
    NoAccess,
    /// A different program uses the dongle.
    Busy,
    /// The USB driver of the operating system is missing. On Windows, this is
    /// the driver WinUSB.
    NoUsbDriver,
    /// overseer cannot calculate the exact frequency for the tuner in this dongle.
    UnknownTuner,
    /// A different error, with the messages of the driver.
    Other(String),
}

impl Error {
    /// The meaning of an error number of libusb.
    fn from_usb(number: c_int, messages: String) -> Self {
        match number {
            -3 => Self::NoAccess,
            -4 | -5 => Self::NotFound,
            -6 => Self::Busy,
            -12 => Self::NoUsbDriver,
            _ if messages.is_empty() => Self::Other(format!("USB error {number}")),
            _ => Self::Other(messages),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotFound => "the RTL-SDR dongle is not connected",
            Self::NoAccess => "this user has no permission to use the RTL-SDR dongle",
            Self::Busy => "a different program uses the RTL-SDR dongle",
            Self::NoUsbDriver => "the USB driver for the RTL-SDR dongle is not installed",
            Self::UnknownTuner => "overseer does not support the tuner of this RTL-SDR dongle",
            Self::Other(text) => text,
        })
    }
}

impl std::error::Error for Error {}

/// The reason why the reception stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The program asked for it.
    Asked,
    /// The dongle does not answer, usually because a person disconnected it.
    Lost,
    /// The reception did not start.
    Failed(String),
}

/// The settings that the dongle really uses, for a crystal without an error.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The centre of the received range in Hz.
    pub centre_hz: f64,
    /// The number of samples in one second.
    pub sample_rate: f64,
    /// The gain in steps of 0.1 dB, as in the table of the driver.
    pub gain: i32,
}

/// An open dongle.
pub struct Device {
    raw: NonNull<ffi::RawDevice>,
    /// The adapter writes to this memory during each call. Thus it has a fixed
    /// position, and Rust reads it only between the calls.
    state: NonNull<ffi::State>,
    log: Vec<String>,
}

// SAFETY: the driver and the adapter have no connection to the thread that
// opened the dongle. The state of the adapter is selected again for each call.
unsafe impl Send for Device {}

impl Device {
    /// Opens a dongle, with a number from [`list`].
    ///
    /// # Errors
    ///
    /// If the dongle is not available, or if it has an unknown tuner.
    pub fn open(index: u32) -> Result<Self, Error> {
        let state = Box::new(ffi::State::new());
        let state = NonNull::from(Box::leak(state));
        let mut raw = ptr::null_mut();
        let result = with_state(state, || {
            // SAFETY: `raw` is valid for the result.
            unsafe { ffi::rtlsdr_open(&raw mut raw, index) }
        });
        // After one of its errors, the driver returns 0 but no device.
        let Some(raw) = NonNull::new(raw) else {
            let messages = take_messages(state);
            // SAFETY: the memory comes from the box above, and no call uses it.
            drop(unsafe { Box::from_raw(state.as_ptr()) });
            // The driver returns -1 if there is no dongle with this number.
            return Err(if result == -1 && messages.is_empty() {
                Error::NotFound
            } else {
                Error::from_usb(result, messages)
            });
        };
        // From here, `drop` closes the dongle.
        let mut device = Self {
            raw,
            state,
            log: Vec::new(),
        };
        // If this occurs, the driver did not complete the start of the tuner.
        if device.record("open").contains(NOT_LOCKED) {
            return Err(device.failed("did not start"));
        }
        // 5 is the R820T and its successors, for example in the RTL-SDR Blog V3.
        // 6 is the R828D. The other tuners are old, and nobody makes them now.
        match device.call(|raw| {
            // SAFETY: the dongle is open.
            unsafe { ffi::rtlsdr_get_tuner_type(raw) }
        }) {
            5 | 6 => Ok(device),
            _ => Err(Error::UnknownTuner),
        }
    }

    /// The maker, the product and the serial number in the dongle.
    #[must_use]
    pub fn names(&mut self) -> [String; 3] {
        let mut texts = [[0_u8; 256]; 3];
        let [maker, product, serial] = texts.each_mut().map(|x| x.as_mut_ptr().cast::<c_char>());
        self.call(|raw| {
            // SAFETY: the driver writes 256 bytes or less to each text.
            unsafe { ffi::rtlsdr_get_usb_strings(raw, maker, product, serial) }
        });
        texts.map(|x| text(&x))
    }

    /// The USB port, for example "3-1.2". It is different for each dongle, also
    /// if the serial numbers are the same.
    #[must_use]
    pub fn connector(&self) -> String {
        text(&self.state().connector)
    }

    /// The steps of [`open`](Self::open) or of the last
    /// [`configure`](Self::configure), with the messages of the driver.
    #[must_use]
    pub fn log(&self) -> &[String] {
        &self.log
    }

    /// Adds a step to the log. Returns the messages of the driver.
    fn record(&mut self, step: &str) -> String {
        let messages = take_messages(self.state);
        let result = if messages.is_empty() {
            "good"
        } else {
            &messages
        };
        self.log.push(format!("{step}: {result}"));
        messages
    }

    /// An error with all the steps, so that one report is sufficient to find
    /// the cause.
    fn failed(&self, problem: &str) -> Error {
        Error::Other(format!(
            "the RTL-SDR dongle {problem}. Steps: {}",
            self.log.join("; ")
        ))
    }

    /// The gain values of the tuner in steps of 0.1 dB, from low to high.
    #[must_use]
    pub fn gains(&mut self) -> Vec<i32> {
        let count = self.call(|raw| {
            // SAFETY: with a null pointer, the driver only returns the number.
            unsafe { ffi::rtlsdr_get_tuner_gains(raw, ptr::null_mut()) }
        });
        let mut gains = vec![0; usize::try_from(count).unwrap_or(0)];
        self.call(|raw| {
            // SAFETY: the list has space for all the values.
            unsafe { ffi::rtlsdr_get_tuner_gains(raw, gains.as_mut_ptr()) }
        });
        gains
    }

    /// Sets the frequency, the sample rate and a fixed gain. The automatic gain
    /// functions are off, because they change the level during a measurement.
    ///
    /// Returns the values that the dongle really uses.
    ///
    /// # Errors
    ///
    /// If the dongle cannot use the values, or if one USB transfer fails.
    pub fn configure(&mut self, centre_hz: u32, rate: u32, gain: i32) -> Result<Settings, Error> {
        self.log.clear();
        self.state_mut().control_errors = 0;
        let mut clocks = [0; 2];
        let steps: [(&str, &dyn Fn(*mut ffi::RawDevice) -> c_int); 6] = [
            ("the fixed gain", &|raw| {
                // SAFETY: the dongle is open.
                unsafe { ffi::rtlsdr_set_tuner_gain_mode(raw, 1) }
            }),
            ("the digital gain", &|raw| {
                // SAFETY: the dongle is open.
                unsafe { ffi::rtlsdr_set_agc_mode(raw, 0) }
            }),
            ("the sample rate", &|raw| {
                // SAFETY: the dongle is open.
                unsafe { ffi::rtlsdr_set_sample_rate(raw, rate) }
            }),
            (TUNING, &|raw| {
                // SAFETY: the dongle is open.
                unsafe { ffi::rtlsdr_set_center_freq(raw, centre_hz) }
            }),
            ("the gain", &|raw| {
                // SAFETY: the dongle is open.
                unsafe { ffi::rtlsdr_set_tuner_gain(raw, gain) }
            }),
            ("the sample buffer", &|raw| {
                // SAFETY: the dongle is open.
                unsafe { ffi::rtlsdr_reset_buffer(raw) }
            }),
        ];
        for (name, step) in steps {
            let attempts = if name == TUNING { TUNING_ATTEMPTS } else { 1 };
            for attempt in 1..=attempts {
                let result = self.call(step);
                let step = if name == TUNING {
                    format!("{name}, attempt {attempt}")
                } else {
                    name.to_owned()
                };
                let messages = self.record(&step);
                // The driver ignores some errors, so the adapter counts them.
                if result < 0 || self.state().control_errors > 0 {
                    return Err(self.failed(&format!("did not accept {name}")));
                }
                // The driver writes only a message if the oscillator is not
                // stable. In the other steps, this message has no meaning: when
                // the driver sets the sample rate, it also tunes to the last
                // frequency, and this is 0 at first.
                if name != TUNING || !messages.contains(NOT_LOCKED) {
                    break;
                }
                if attempt == attempts {
                    return Err(self.failed(&format!("cannot use the frequency {centre_hz} Hz")));
                }
            }
        }
        let [demodulator, tuner] = clocks.each_mut().map(|x| &raw mut *x);
        self.call(|raw| {
            // SAFETY: the two pointers are valid for the results.
            unsafe { ffi::rtlsdr_get_xtal_freq(raw, demodulator, tuner) }
        });
        let registers = Registers {
            tuner: &self.state().tuner,
            demodulator: &self.state().demodulator,
            demodulator_clock: f64::from(clocks[0]),
            tuner_clock: f64::from(clocks[1]),
        };
        let wanted = f64::from(centre_hz);
        let settings = Settings {
            centre_hz: registers.centre(wanted),
            sample_rate: registers.sample_rate(),
            gain,
        };
        self.log.push(format!(
            "result: {:.1} Hz, {} samples in one second",
            settings.centre_hz, settings.sample_rate
        ));
        if (settings.centre_hz - wanted).abs() > MAX_TUNING_ERROR {
            return Err(self.failed(&format!("cannot use the frequency {centre_hz} Hz")));
        }
        Ok(settings)
    }

    /// Switches the test mode on or off. The dongle then gives a counter and
    /// not the radio samples, so that each lost byte is visible.
    ///
    /// # Errors
    ///
    /// If the USB transfer fails.
    pub fn set_test_mode(&mut self, on: bool) -> Result<(), Error> {
        let result = self.call(|raw| {
            // SAFETY: the dongle is open.
            unsafe { ffi::rtlsdr_set_testmode(raw, c_int::from(on)) }
        });
        if result == 0 {
            Ok(())
        } else {
            Err(Error::from_usb(result, take_messages(self.state)))
        }
    }

    /// Receives samples in this thread until `must_stop` returns true, or until
    /// the dongle is lost.
    ///
    /// `on_data` gets the bytes, and the number of USB errors since the start.
    /// After an error, samples are missing, and nobody knows how many. The
    /// function must be fast, because it must be complete before all the
    /// buffers are full.
    ///
    /// The program stops if one of the two functions panics.
    ///
    /// # Panics
    ///
    /// If there are no buffers, or if their length is not a multiple of 512.
    pub fn receive<D: FnMut(&[u8], u32), S: FnMut() -> bool>(
        &mut self,
        buffers: u32,
        buffer_length: u32,
        on_data: D,
        must_stop: S,
    ) -> Stop {
        assert!(
            buffers > 0 && buffer_length > 0 && (buffer_length as usize).is_multiple_of(USB_PACKET),
            "the buffers are not correct"
        );
        let mut functions = Functions {
            on_data,
            must_stop,
            asked: false,
        };
        let state = self.state;
        {
            let state = self.state_mut();
            state.on_data = Some(on_data_of::<D, S>);
            state.must_stop = Some(must_stop_of::<D, S>);
            state.context = (&raw mut functions).cast::<c_void>();
        }
        take_messages(state);
        let result = self.call(|raw| {
            // SAFETY: the dongle is open. `functions` stays valid during the
            // call, and the call uses it only in this thread.
            unsafe { ffi::ov_receive(raw, state.as_ptr(), buffers, buffer_length) }
        });
        self.state_mut().context = ptr::null_mut();
        let messages = take_messages(state);
        if functions.asked {
            Stop::Asked
        } else if messages.contains("Failed to submit") {
            Stop::Failed(messages)
        } else {
            debug_assert!(result < 0, "the reception stopped without a reason");
            Stop::Lost
        }
    }

    /// Calls the driver, with the state of this dongle for the adapter.
    fn call<R>(&mut self, function: impl FnOnce(*mut ffi::RawDevice) -> R) -> R {
        let raw = self.raw.as_ptr();
        with_state(self.state, || function(raw))
    }

    fn state(&self) -> &ffi::State {
        // SAFETY: only a call of the driver changes the state, and it needs
        // `&mut self`.
        unsafe { self.state.as_ref() }
    }

    fn state_mut(&mut self) -> &mut ffi::State {
        // SAFETY: as in `state`, and `&mut self` makes sure that there is no
        // other reference.
        unsafe { self.state.as_mut() }
    }
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Device")
            .field("connector", &self.connector())
            .finish_non_exhaustive()
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.call(|raw| {
            // SAFETY: the dongle is open, and nobody can use it after this.
            unsafe { ffi::rtlsdr_close(raw) }
        });
        // SAFETY: the memory comes from the box in `open`. The adapter does not
        // use it after the call above.
        drop(unsafe { Box::from_raw(self.state.as_ptr()) });
    }
}

struct Functions<D, S> {
    on_data: D,
    must_stop: S,
    asked: bool,
}

unsafe extern "C" fn on_data_of<D: FnMut(&[u8], u32), S>(
    context: *mut c_void,
    data: *const u8,
    length: u32,
    errors: u32,
) {
    // SAFETY: `receive` sets this function together with a context of this type.
    let functions = unsafe { &mut *context.cast::<Functions<D, S>>() };
    // SAFETY: the driver gives a valid buffer with this length. Nobody changes
    // it before this function returns.
    let data = unsafe { std::slice::from_raw_parts(data, length as usize) };
    (functions.on_data)(data, errors);
}

unsafe extern "C" fn must_stop_of<D, S: FnMut() -> bool>(context: *mut c_void) -> c_int {
    // SAFETY: `receive` sets this function together with a context of this type.
    let functions = unsafe { &mut *context.cast::<Functions<D, S>>() };
    functions.asked = functions.asked || (functions.must_stop)();
    c_int::from(functions.asked)
}

/// Selects the state for the adapter during one call.
fn with_state<R>(state: NonNull<ffi::State>, function: impl FnOnce() -> R) -> R {
    // SAFETY: the state is valid until the second call below.
    unsafe { ffi::ov_select(state.as_ptr()) };
    let result = function();
    // SAFETY: a null pointer tells the adapter that there is no state.
    unsafe { ffi::ov_select(ptr::null_mut()) };
    result
}

/// Returns the messages of the driver in one line, and deletes them.
fn take_messages(mut state: NonNull<ffi::State>) -> String {
    // SAFETY: the callers do not have a reference to the state, and there is
    // no call of the driver now.
    let state = unsafe { state.as_mut() };
    let messages = text(&state.messages);
    state.messages[0] = 0;
    state.messages_length = 0;
    messages.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text before the first zero.
fn text(bytes: &[u8]) -> String {
    let length = bytes.iter().position(|&x| x == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..length]).into_owned()
}
