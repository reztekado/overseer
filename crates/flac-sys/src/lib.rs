// SPDX-License-Identifier: AGPL-3.0-only

//! Interface to the libFLAC C library, for FLAC.
//!
//! [`Decoder`] decodes one frame. It does not search for the frames, and it
//! does not know if a frame is missing. `overseer_input::stream` does this.

use std::ffi::{CStr, c_char, c_int};
use std::fmt;
use std::ptr::{self, NonNull};

/// The size of the stream information, in bytes.
pub const INFO: usize = 34;

#[repr(C)]
struct Handle {
    _private: [u8; 0],
}

/// The same as `ov_flac_block` in `adapter.h`.
#[repr(C)]
struct RawBlock {
    samples: *const f32,
    length: u32,
    channels: u32,
    sample_rate: u32,
    bits: u32,
}

unsafe extern "C" {
    fn ov_flac_version() -> *const c_char;
    fn ov_flac_open(info: *const u8) -> *mut Handle;
    fn ov_flac_decode(
        decoder: *mut Handle,
        frame: *const u8,
        size: usize,
        block: *mut RawBlock,
    ) -> c_int;
    fn ov_flac_close(decoder: *mut Handle);
}

/// The version of libFLAC.
#[must_use]
pub fn version() -> &'static str {
    // SAFETY: the function gives a constant text that ends with zero.
    let text = unsafe { CStr::from_ptr(ov_flac_version()) };
    text.to_str().unwrap_or_default()
}

/// The data is not one correct frame, or there is not sufficient memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("libFLAC has an error")
    }
}

impl std::error::Error for Error {}

/// The samples of one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block<'a> {
    /// The interleaved samples. Full scale is 1.0. They are exact if the stream
    /// has 24 bits or less.
    pub samples: &'a [f32],
    /// The number of channels.
    pub channels: u32,
    /// The sample rate, in Hz.
    pub sample_rate: u32,
    /// The number of bits of each sample.
    pub bits: u32,
}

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
    /// Opens a decoder. Without the information of the stream, it can only
    /// decode the frames that contain their sample rate and number of bits.
    pub fn new(info: Option<&[u8; INFO]>) -> Result<Self, Error> {
        let info = info.map_or(ptr::null(), |info| info.as_ptr());
        // SAFETY: the pointer is null, or there are 34 bytes, which the function
        // does not use after its end.
        NonNull::new(unsafe { ov_flac_open(info) })
            .map(Self)
            .ok_or(Error)
    }

    /// Decodes one full frame, with its header and its checksum. After an error,
    /// open a new decoder.
    pub fn decode(&mut self, frame: &[u8]) -> Result<Block<'_>, Error> {
        let mut block = RawBlock {
            samples: ptr::null(),
            length: 0,
            channels: 0,
            sample_rate: 0,
            bits: 0,
        };
        // SAFETY: the decoder is open, and each pointer is valid during the
        // call. The size is that of the slice.
        let status =
            unsafe { ov_flac_decode(self.0.as_ptr(), frame.as_ptr(), frame.len(), &mut block) };
        if status != 0 || block.samples.is_null() {
            return Err(Error);
        }
        let count = block.length as usize * block.channels as usize;
        Ok(Block {
            // SAFETY: the buffer of the decoder contains `count` values. It does
            // not change before the next call, which needs `&mut self`.
            samples: unsafe { std::slice::from_raw_parts(block.samples, count) },
            channels: block.channels,
            sample_rate: block.sample_rate,
            bits: block.bits,
        })
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the decoder is open, and nothing uses it after this call.
        unsafe { ov_flac_close(self.0.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Error, version};

    /// 192 samples of the value 0x1234, 48 kHz, mono, 16 bits. The last bytes of
    /// the header and of the frame are the checksums.
    const FRAME: [u8; 11] = [
        0xff, 0xf8, 0x1a, 0x08, 0x00, 0x07, 0x00, 0x12, 0x34, 0xfb, 0x0f,
    ];

    #[test]
    fn has_the_version_of_the_document() {
        let page = include_str!("../../../native/flac.md");
        assert!(page.contains(&format!("**Version:** {}\n", version())));
    }

    #[test]
    fn decodes_one_frame_and_refuses_damaged_data() {
        let mut decoder = Decoder::new(None).unwrap();
        for _ in 0..2 {
            let block = decoder.decode(&FRAME).unwrap();
            assert_eq!(
                (block.channels, block.sample_rate, block.bits),
                (1, 48_000, 16)
            );
            assert!(block.samples == [4660.0 / 32768.0; 192]);
        }
        let mut damaged = FRAME;
        damaged[8] = 0x35;
        for data in [&[][..], &FRAME[..10], &damaged, &[0xff; 4000]] {
            assert_eq!(Decoder::new(None).unwrap().decode(data), Err(Error));
        }
    }
}
