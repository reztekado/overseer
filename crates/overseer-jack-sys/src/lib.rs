// SPDX-License-Identifier: AGPL-3.0-only

//! One function of the JACK library that the crate `jack` does not have.
//!
//! PipeWire has a library that replaces the JACK library. This crate tells which
//! one the computer uses. On Windows, this crate is empty.

#![cfg(target_os = "linux")]

use std::ffi::{CStr, c_char};

/// The version text of the JACK library, or `None` if the library is not there or
/// does not have this function.
///
/// The library of PipeWire has the word "PipeWire" in this text.
pub fn version() -> Option<String> {
    let library = jack::jack_sys::library().ok()?;
    // SAFETY: the types agree with <jack/jack.h>:
    // const char *jack_get_version_string(void);
    let function = unsafe {
        library.get::<unsafe extern "C" fn() -> *const c_char>(b"jack_get_version_string\0")
    }
    .ok()?;
    // SAFETY: the function has no conditions.
    let text = unsafe { function() };
    if text.is_null() {
        return None;
    }
    // SAFETY: the text ends with zero. It is static memory of the library, which
    // stays open until the end of the program.
    let text = unsafe { CStr::from_ptr(text) };
    Some(text.to_string_lossy().into_owned())
}
