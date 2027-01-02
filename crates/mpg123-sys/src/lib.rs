// SPDX-License-Identifier: AGPL-3.0-only

//! Interface to the mpg123 C library, for MP3 (MPEG audio layer III).
//!
//! [`Decoder`] decodes one frame. It does not search for the frames, and it
//! does not know if a frame is missing. `overseer_input::mp3` does this.

use std::ffi::{CStr, c_char, c_int, c_uchar};
use std::fmt;
use std::ptr::{self, NonNull};

#[repr(C)]
struct Handle {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn ov_mpg123_version() -> *const c_char;
    fn ov_mpg123_open() -> *mut Handle;
    fn ov_mpg123_reset(decoder: *mut Handle) -> c_int;
    fn ov_mpg123_decode(
        decoder: *mut Handle,
        frame: *const c_uchar,
        size: usize,
        samples: *mut *const f32,
        count: *mut usize,
    ) -> c_int;
    fn ov_mpg123_close(decoder: *mut Handle);
}

/// The version of mpg123.
#[must_use]
pub fn version() -> &'static str {
    // SAFETY: the function gives a constant text that ends with zero.
    let text = unsafe { CStr::from_ptr(ov_mpg123_version()) };
    text.to_str().unwrap_or_default()
}

/// mpg123 cannot continue: there is not sufficient memory, or the frame is not
/// a layer III frame with the correct size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("mpg123 has an error")
    }
}

impl std::error::Error for Error {}

/// An open decoder for one stream.
pub struct Decoder(NonNull<Handle>);

// SAFETY: the decoder has no data that belongs to a thread. Each call needs
// `&mut self`, so that two threads cannot use it at the same time.
unsafe impl Send for Decoder {}

impl fmt::Debug for Decoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Decoder")
    }
}

impl Decoder {
    /// Opens a decoder.
    pub fn new() -> Result<Self, Error> {
        // SAFETY: the function has no conditions.
        NonNull::new(unsafe { ov_mpg123_open() })
            .map(Self)
            .ok_or(Error)
    }

    /// Removes all that the decoder knows from the frames before.
    pub fn reset(&mut self) -> Result<(), Error> {
        // SAFETY: the decoder is open.
        match unsafe { ov_mpg123_reset(self.0.as_ptr()) } {
            0 => Ok(()),
            _ => Err(Error),
        }
    }

    /// Decodes one full frame, with its header. Gives the interleaved samples.
    /// Full scale is 1.0, and a sample can be above it.
    ///
    /// If the data is damaged, there are fewer samples than the frame must
    /// have, but mpg123 does not find all the damage.
    pub fn decode(&mut self, frame: &[u8]) -> Result<&[f32], Error> {
        let mut samples = ptr::null();
        let mut count = 0;
        // SAFETY: the decoder is open, and each pointer is valid during the
        // call. The size is that of the slice.
        let status = unsafe {
            ov_mpg123_decode(
                self.0.as_ptr(),
                frame.as_ptr(),
                frame.len(),
                &mut samples,
                &mut count,
            )
        };
        if status != 0 || samples.is_null() {
            return Err(Error);
        }
        // SAFETY: the buffer of the decoder contains `count` values. It is
        // aligned to 16 bytes, and it does not change before the next call,
        // which needs `&mut self`.
        Ok(unsafe { std::slice::from_raw_parts(samples, count) })
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the decoder is open, and nothing uses it after this call.
        unsafe { ov_mpg123_close(self.0.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Error, version};

    #[test]
    fn has_the_version_of_the_document() {
        let page = include_str!("../../../native/mpg123.md");
        assert!(page.contains(&format!("**Version:** {}\n", version())));
    }

    #[test]
    fn refuses_data_that_is_not_one_frame() {
        let mut decoder = Decoder::new().unwrap();
        // Layer III, 48 kHz, 128 kbit/s: the correct size is 384 bytes.
        let mut frame = vec![0; 384];
        frame[..4].copy_from_slice(&[0xff, 0xfb, 0x94, 0xc0]);
        assert_eq!(decoder.decode(&frame).unwrap().len(), 1152);
        assert_eq!(decoder.decode(&frame[..300]), Err(Error));
        decoder.reset().unwrap();
        for damaged in [&[][..], &[0xff, 0xfb], &[0; 384], &[0xff; 4000]] {
            assert_eq!(decoder.decode(damaged), Err(Error));
            decoder.reset().unwrap();
        }
        assert_eq!(decoder.decode(&frame).unwrap().len(), 1152);
    }
}
