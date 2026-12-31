// SPDX-License-Identifier: AGPL-3.0-only

//! The functions of the C code that overseer uses.
//!
//! The declarations agree with `vendor/rtl-sdr/include/rtl-sdr.h` and
//! `adapter/adapter.h`.

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

/// The driver has the only definition of this structure.
#[repr(C)]
pub struct RawDevice {
    _private: [u8; 0],
}

pub type OnData = unsafe extern "C" fn(*mut c_void, *const u8, u32, u32);
pub type MustStop = unsafe extern "C" fn(*mut c_void) -> c_int;

/// `struct ov_state` in `adapter/adapter.h`. Change the two together.
#[repr(C)]
pub struct State {
    pub tuner: [u8; 256],
    pub demodulator: [u8; 256],
    pub connector: [u8; 32],
    pub messages: [u8; 1024],
    pub messages_length: u32,
    pub control_errors: u32,
    pub data_errors: u32,
    pub on_data: Option<OnData>,
    pub must_stop: Option<MustStop>,
    pub context: *mut c_void,
    pub device: *mut RawDevice,
    pub driver_callback: *mut c_void,
}

impl State {
    pub fn new() -> Self {
        // SAFETY: the function has no conditions.
        let size = unsafe { ov_state_size() };
        assert_eq!(size as usize, size_of::<Self>(), "refer to adapter.h");
        Self {
            tuner: [0; 256],
            demodulator: [0; 256],
            connector: [0; 32],
            messages: [0; 1024],
            messages_length: 0,
            control_errors: 0,
            data_errors: 0,
            on_data: None,
            must_stop: None,
            context: ptr::null_mut(),
            device: ptr::null_mut(),
            driver_callback: ptr::null_mut(),
        }
    }
}

unsafe extern "C" {
    fn ov_state_size() -> u32;
    pub fn ov_select(state: *mut State);
    pub fn ov_receive(
        device: *mut RawDevice,
        state: *mut State,
        buffers: u32,
        buffer_length: u32,
    ) -> c_int;

    pub fn rtlsdr_get_device_count() -> u32;
    pub fn rtlsdr_get_device_name(index: u32) -> *const c_char;
    pub fn rtlsdr_get_device_usb_strings(
        index: u32,
        maker: *mut c_char,
        product: *mut c_char,
        serial: *mut c_char,
    ) -> c_int;
    pub fn rtlsdr_open(device: *mut *mut RawDevice, index: u32) -> c_int;
    pub fn rtlsdr_close(device: *mut RawDevice) -> c_int;
    pub fn rtlsdr_get_usb_strings(
        device: *mut RawDevice,
        maker: *mut c_char,
        product: *mut c_char,
        serial: *mut c_char,
    ) -> c_int;
    pub fn rtlsdr_get_xtal_freq(
        device: *mut RawDevice,
        demodulator: *mut u32,
        tuner: *mut u32,
    ) -> c_int;
    pub fn rtlsdr_get_tuner_type(device: *mut RawDevice) -> c_int;
    pub fn rtlsdr_get_tuner_gains(device: *mut RawDevice, gains: *mut c_int) -> c_int;
    pub fn rtlsdr_set_sample_rate(device: *mut RawDevice, rate: u32) -> c_int;
    pub fn rtlsdr_set_center_freq(device: *mut RawDevice, frequency: u32) -> c_int;
    pub fn rtlsdr_set_tuner_gain_mode(device: *mut RawDevice, manual: c_int) -> c_int;
    pub fn rtlsdr_set_tuner_gain(device: *mut RawDevice, gain: c_int) -> c_int;
    pub fn rtlsdr_set_agc_mode(device: *mut RawDevice, on: c_int) -> c_int;
    pub fn rtlsdr_set_testmode(device: *mut RawDevice, on: c_int) -> c_int;
    pub fn rtlsdr_reset_buffer(device: *mut RawDevice) -> c_int;
}
