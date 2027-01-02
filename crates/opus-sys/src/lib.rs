// SPDX-License-Identifier: AGPL-3.0-only

//! Interface to the libopus C library, for Opus.
//!
//! [`Decoder`] decodes one packet. It does not read Ogg, and it does not know if
//! a packet is missing. `overseer_input::stream` does this.

use std::ffi::{CStr, c_char, c_int};
use std::fmt;
use std::ptr::NonNull;

/// The sample rate of the decoder, in Hz. Opus always uses it.
pub const SAMPLE_RATE: u32 = 48_000;

/// The largest number of samples of each channel in one packet (120 ms).
pub const MAX_SAMPLES: usize = 5760;

const OK: c_int = 0;
const SET_GAIN: c_int = 4034;

#[repr(C)]
struct Handle {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn opus_get_version_string() -> *const c_char;
    fn opus_packet_get_nb_samples(packet: *const u8, size: i32, sample_rate: i32) -> c_int;
    fn opus_multistream_decoder_create(
        sample_rate: i32,
        channels: c_int,
        streams: c_int,
        coupled: c_int,
        mapping: *const u8,
        error: *mut c_int,
    ) -> *mut Handle;
    fn opus_multistream_decoder_ctl(decoder: *mut Handle, request: c_int, ...) -> c_int;
    fn opus_multistream_decode_float(
        decoder: *mut Handle,
        packet: *const u8,
        size: i32,
        samples: *mut f32,
        frame_size: c_int,
        decode_fec: c_int,
    ) -> c_int;
    fn opus_multistream_decoder_destroy(decoder: *mut Handle);
}

/// The version of libopus.
#[must_use]
pub fn version() -> &'static str {
    // SAFETY: the function gives a constant text that ends with zero.
    let text = unsafe { CStr::from_ptr(opus_get_version_string()) };
    let text = text.to_str().unwrap_or_default();
    text.strip_prefix("libopus ").unwrap_or(text)
}

/// The data is not a correct packet, or there is not sufficient memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("libopus has an error")
    }
}

impl std::error::Error for Error {}

/// The number of samples of each channel in a packet, or `None` if the packet is
/// not correct.
#[must_use]
pub fn packet_samples(packet: &[u8]) -> Option<usize> {
    let size = i32::try_from(packet.len()).ok()?;
    // SAFETY: the pointer and the size are those of the slice. The function
    // refuses a size of 0.
    let count = unsafe { opus_packet_get_nb_samples(packet.as_ptr(), size, SAMPLE_RATE as i32) };
    usize::try_from(count).ok().filter(|count| *count > 0)
}

/// An open decoder for one stream.
pub struct Decoder {
    handle: NonNull<Handle>,
    samples: Vec<f32>,
    channels: usize,
}

// SAFETY: the decoder has no data that belongs to a thread. Each call needs
// `&mut self`, so that two threads cannot use it at the same time.
unsafe impl Send for Decoder {}

impl fmt::Debug for Decoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Decoder")
    }
}

impl Decoder {
    /// Opens a decoder. A packet contains `streams` streams, and the first
    /// `coupled` ones are stereo. `mapping` has one value for each channel: the
    /// number of the decoded channel, or 255 for silence. The decoder multiplies
    /// the samples with the gain, in steps of 1/256 dB.
    pub fn new(streams: u8, coupled: u8, mapping: &[u8], gain: i16) -> Result<Self, Error> {
        let channels = c_int::try_from(mapping.len()).map_err(|_| Error)?;
        let mut error = OK;
        // SAFETY: the mapping has one value for each channel. The function
        // examines all the values.
        let handle = unsafe {
            opus_multistream_decoder_create(
                SAMPLE_RATE as i32,
                channels,
                c_int::from(streams),
                c_int::from(coupled),
                mapping.as_ptr(),
                &mut error,
            )
        };
        let decoder = Self {
            handle: NonNull::new(handle).ok_or(Error)?,
            samples: vec![0.0; MAX_SAMPLES * mapping.len()],
            channels: mapping.len(),
        };
        // SAFETY: the decoder is open, and this request has one value of the C
        // type opus_int32, which is an int on all our systems.
        let status = unsafe {
            opus_multistream_decoder_ctl(decoder.handle.as_ptr(), SET_GAIN, c_int::from(gain))
        };
        if error == OK && status == OK {
            Ok(decoder)
        } else {
            Err(Error)
        }
    }

    /// Decodes one packet. Gives the interleaved samples. Full scale is 1.0, and
    /// a sample can be above it.
    pub fn decode(&mut self, packet: &[u8]) -> Result<&[f32], Error> {
        let size = i32::try_from(packet.len()).map_err(|_| Error)?;
        // An empty packet would start the concealment of a lost one.
        if size == 0 {
            return Err(Error);
        }
        // SAFETY: the decoder is open, and the pointer and the size are those of
        // the packet. The buffer has space for MAX_SAMPLES of each channel.
        let count = unsafe {
            opus_multistream_decode_float(
                self.handle.as_ptr(),
                packet.as_ptr(),
                size,
                self.samples.as_mut_ptr(),
                MAX_SAMPLES as c_int,
                0,
            )
        };
        let count = usize::try_from(count).map_err(|_| Error)?;
        self.samples.get(..count * self.channels).ok_or(Error)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the decoder is open, and nothing uses it after this call.
        unsafe { opus_multistream_decoder_destroy(self.handle.as_ptr()) }
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Error, packet_samples, version};

    #[test]
    fn has_the_version_of_the_document() {
        let page = include_str!("../../../native/opus.md");
        assert!(page.contains(&format!("**Version:** {}\n", version())));
    }

    #[test]
    fn refuses_data_that_is_not_a_packet() {
        // CELT, 20 ms, stereo, one frame without data.
        let silence = [0xfc];
        assert_eq!(packet_samples(&silence), Some(960));
        let mut decoder = Decoder::new(1, 1, &[0, 1], 0).unwrap();
        assert_eq!(decoder.decode(&silence).unwrap(), [0.0; 1920]);
        // No data, and two frames of the same size with an odd number of bytes.
        for damaged in [&[][..], &[0xfd, 1]] {
            assert_eq!(decoder.decode(damaged), Err(Error));
        }
        assert_eq!(packet_samples(&[]), None);
        assert_eq!(decoder.decode(&silence).unwrap(), [0.0; 1920]);
    }

    /// The library must survive all data from the network.
    #[test]
    fn survives_random_packets() {
        let mut random = 1_u32;
        let mut next = || {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (random >> 16) as u8
        };
        let mut decoder = Decoder::new(1, 1, &[0, 1], 0).unwrap();
        let mut correct = 0;
        for _ in 0..3000 {
            let packet: Vec<_> = (0..next()).map(|_| next()).collect();
            if let Ok(samples) = decoder.decode(&packet) {
                assert!(samples.iter().all(|sample| sample.is_finite()));
                correct += 1;
            }
        }
        assert!(correct > 100, "{correct}");
    }

    #[test]
    fn refuses_an_incorrect_mapping() {
        for (streams, coupled, mapping) in [
            (0, 0, &[0][..]),
            (1, 2, &[0, 1]),
            (1, 0, &[0, 1]),
            (1, 0, &[]),
        ] {
            assert!(Decoder::new(streams, coupled, mapping, 0).is_err());
        }
        assert!(Decoder::new(1, 0, &[0, 255], 0).is_ok());
    }
}
