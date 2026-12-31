// SPDX-License-Identifier: AGPL-3.0-only

//! A library with the interface of the AAC library, but without AAC.
//!
//! The public tests use it, because the real library must not be a part of the
//! automatic builds. It reads the ADTS headers, and gives the tone of the
//! self-test for each frame. The environment variable `OVERSEER_AAC_SIMULATED`
//! selects a fault: `version`, `level` or `internal`.

use std::ffi::{c_char, c_int, c_void};

const FRAME_SAMPLES: usize = 1024;

/// The state of the simulated decoder.
struct Decoder {
    data: Vec<u8>,
    position: usize,
}

/// The same structure as in `aac/src/lib.rs`.
#[repr(C)]
#[derive(Default)]
pub struct Frame {
    sample_rate: u32,
    channels: u32,
    samples: u32,
    delay: u32,
    core_sample_rate: u32,
    core_channels: u32,
    object_type: i32,
    flags: u32,
    loudness: i32,
    channel_types: [u8; 8],
    channel_indices: [u8; 8],
}

fn fault(name: &str) -> bool {
    std::env::var("OVERSEER_AAC_SIMULATED").is_ok_and(|value| value == name)
}

/// The version of this interface.
#[unsafe(no_mangle)]
pub extern "C" fn overseer_aac_interface_version() -> u32 {
    if fault("version") { 999 } else { 1 }
}

/// The name of this library.
#[unsafe(no_mangle)]
pub extern "C" fn overseer_aac_description() -> *const c_char {
    c"Simulated library without AAC".as_ptr()
}

/// Opens a simulated decoder. Only the format 1 (ADTS) is possible.
#[unsafe(no_mangle)]
pub extern "C" fn overseer_aac_open(format: u32, _: *const u8, _: usize) -> *mut c_void {
    if format != 1 {
        return std::ptr::null_mut();
    }
    let decoder = Decoder {
        data: Vec::new(),
        position: 0,
    };
    Box::into_raw(Box::new(decoder)).cast()
}

/// Gives the tone for one ADTS frame.
///
/// # Safety
///
/// The same rules as in `aac/src/lib.rs`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn overseer_aac_decode(
    decoder: *mut c_void,
    input: *const u8,
    input_size: usize,
    used: *mut usize,
    samples: *mut f32,
    _samples_size: usize,
    frame: *mut Frame,
) -> c_int {
    if fault("internal") {
        return -3;
    }
    // SAFETY: the caller obeys the rules.
    let (decoder, samples) = unsafe {
        let decoder = &mut *decoder.cast::<Decoder>();
        let input = std::slice::from_raw_parts(input, input_size);
        decoder.data.extend_from_slice(input);
        *used = input_size;
        let samples = std::slice::from_raw_parts_mut(samples, 2 * FRAME_SAMPLES);
        (decoder, samples)
    };
    let data = &mut decoder.data;
    if data.len() < 7 {
        return 1;
    }
    if data[0] != 0xff || data[1] & 0xf6 != 0xf0 {
        data.remove(0);
        return 3;
    }
    let size =
        usize::from(data[3] & 3) << 11 | usize::from(data[4]) << 3 | usize::from(data[5]) >> 5;
    if data.len() < size.max(7) {
        return 1;
    }
    data.drain(..size.max(7));

    let peak = if fault("level") { 0.09 } else { 0.1 };
    for pair in samples.as_chunks_mut::<2>().0 {
        let phase = std::f64::consts::TAU * 997.0 * decoder.position as f64 / 48_000.0;
        pair[0] = (peak * phase.sin()) as f32;
        pair[1] = pair[0] / 2.0;
        decoder.position += 1;
    }
    // SAFETY: the caller obeys the rules.
    unsafe {
        *frame = Frame {
            sample_rate: 48_000,
            channels: 2,
            samples: FRAME_SAMPLES as u32,
            core_sample_rate: 48_000,
            core_channels: 2,
            object_type: 2,
            loudness: -1,
            channel_types: [1, 1, 0, 0, 0, 0, 0, 0],
            channel_indices: [0, 1, 0, 0, 0, 0, 0, 0],
            ..Frame::default()
        };
    }
    0
}

/// Closes a simulated decoder.
///
/// # Safety
///
/// The same rules as in `aac/src/lib.rs`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn overseer_aac_close(decoder: *mut c_void) {
    // SAFETY: the pointer comes from `overseer_aac_open`.
    drop(unsafe { Box::from_raw(decoder.cast::<Decoder>()) });
}
