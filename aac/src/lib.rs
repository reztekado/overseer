// SPDX-License-Identifier: MIT

//! The separate AAC library for overseer.
//!
//! It gives a small C interface to the AAC decoder of Android. The decoder
//! changes nothing in the level of the audio: loudness normalization, dynamic
//! range control and the limiter are off. Samples can thus be above 1.0.
//!
//! `crates/overseer-aac-sys` of overseer opens this library. If you change this
//! interface, increase [`INTERFACE_VERSION`] here and there.

use std::ffi::{c_char, c_float, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;

use aac::aac_dec::{
    ACFlags, AacDecoderError, AacDecoderInstance, AacDrcParameterHandling, DecoderInfo,
    DrcEffectTypeRequest, LimiterMode, Param, TransportType,
};

/// The version of this C interface.
pub const INTERFACE_VERSION: u32 = 1;

/// The name of the decoder, and its exact version. It ends with a zero.
const DESCRIPTION: &str = "Fraunhofer FDK AAC Codec Library for Android, Rust decoder, \
    commit ec82feb39662ac77e24ee9b324d5962e91bc79c5\0";

/// The necessary size of the sample buffer: 8 channels with 4096 samples.
pub const SAMPLES_SIZE: usize = 8 * 4096;

/// The stream has ADTS headers, as most of the internet radio stations.
pub const FORMAT_ADTS: u32 = 1;
/// The stream has LOAS headers and LATM.
pub const FORMAT_LOAS: u32 = 2;
/// The stream has no headers, as in MP4 files. Each call gives one full packet.
pub const FORMAT_RAW: u32 = 3;

/// There is a frame, and it is correct.
pub const FRAME: c_int = 0;
/// The decoder used all the data, and it needs more.
pub const NEED_DATA: c_int = 1;
/// The data of this frame is damaged. The samples are a replacement.
pub const REPLACED_FRAME: c_int = 2;
/// The decoder did not find a frame at this position. It continues to search.
pub const NO_SYNC: c_int = 3;
/// A parameter of the call is not correct.
pub const INVALID_ARGUMENT: c_int = -1;
/// The decoder cannot decode this type of stream.
pub const UNSUPPORTED: c_int = -2;
/// The decoder has an internal error. Close it.
pub const INTERNAL_ERROR: c_int = -3;

/// The stream uses SBR (HE-AAC).
pub const FLAG_SBR: u32 = 1;
/// The stream uses parametric stereo (HE-AAC v2).
pub const FLAG_PS: u32 = 2;
/// The stream is xHE-AAC (USAC).
pub const FLAG_USAC: u32 = 4;
/// The stream has data for dynamic range control. The decoder does not apply it.
pub const FLAG_DRC: u32 = 8;

/// The data of one decoded frame.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The sample rate of the samples, in Hz.
    pub sample_rate: u32,
    /// The number of channels of the samples.
    pub channels: u32,
    /// The number of samples for each channel.
    pub samples: u32,
    /// The delay that the decoder adds, in samples.
    pub delay: u32,
    /// The sample rate of the AAC part of the stream, in Hz.
    pub core_sample_rate: u32,
    /// The number of channels of the AAC part of the stream.
    pub core_channels: u32,
    /// The audio object type of MPEG-4, for example 2 for AAC-LC.
    pub object_type: i32,
    /// A sum of the `FLAG_` values.
    pub flags: u32,
    /// The loudness that the stream declares, in steps of -0.25 dB from full
    /// scale, or -1 if there is no value.
    pub loudness: i32,
    /// The type of each channel: 1 front, 2 side, 3 back, 4 low frequency
    /// effects. The channels are in the order of WAV files.
    pub channel_types: [u8; 8],
    /// The number of each channel in its type.
    pub channel_indices: [u8; 8],
}

/// An open decoder.
pub struct Decoder {
    instance: AacDecoderInstance,
    raw: bool,
    /// The decoder stopped with a panic, so its data can be incorrect.
    failed: bool,
}

impl Decoder {
    fn open(format: u32, config: &[u8]) -> Option<Self> {
        let transport = match format {
            FORMAT_ADTS => TransportType::Mp4Adts,
            FORMAT_LOAS => TransportType::Mp4Loas,
            FORMAT_RAW => TransportType::Mp4Raw,
            _ => return None,
        };
        // Only a stream without headers has a separate configuration.
        if (format == FORMAT_RAW) == config.is_empty() {
            return None;
        }
        let mut instance = AacDecoderInstance::new(transport);
        for param in [
            Param::DrcReferenceLevel(-1),
            Param::DrcBoostFactor(0),
            Param::DrcAttenuationFactor(0),
            Param::DrcHeavyCompression(false),
            Param::DrcDefaultPresentationMode(AacDrcParameterHandling::Disabled),
            Param::UnidrcSetEffect(DrcEffectTypeRequest::Off),
            Param::PcmLimiterEnable(LimiterMode::Off),
        ] {
            instance.set_param(param).ok()?;
        }
        if !config.is_empty() {
            instance.config_raw(config).ok()?;
        }
        Some(Self {
            instance,
            raw: format == FORMAT_RAW,
            failed: false,
        })
    }

    /// Decodes one frame. Gives the status and the number of used input bytes.
    fn decode(&mut self, input: &[u8], samples: &mut [f32], frame: &mut Frame) -> (c_int, usize) {
        if self.raw && input.is_empty() {
            return (NEED_DATA, 0);
        }
        let mut used = 0;
        loop {
            let rest = &input[used..];
            let filled = if rest.is_empty() {
                0
            } else {
                match self.instance.fill(rest, rest.len()) {
                    Ok(left) => rest.len() - left,
                    // The packet is larger than the buffer of the decoder.
                    Err(_) => return (UNSUPPORTED, input.len()),
                }
            };
            used += filled;
            match self.instance.decode(samples) {
                Ok(info) => {
                    *frame = describe(&info);
                    return (FRAME, used);
                }
                Err((AacDecoderError::NotEnoughBits, _)) => {
                    if self.raw {
                        return (NO_SYNC, used);
                    }
                    if used == input.len() {
                        return (NEED_DATA, used);
                    }
                    if filled == 0 {
                        // The buffer of the decoder is full, but it contains no
                        // full frame. Only damaged data can cause this.
                        return match self.instance.clear() {
                            Ok(()) => (NO_SYNC, used),
                            Err(_) => (INTERNAL_ERROR, used),
                        };
                    }
                }
                Err((AacDecoderError::TransportSyncError, _)) => return (NO_SYNC, used),
                Err((error, info)) if error.is_decode_error() => {
                    *frame = describe(&info);
                    let status = if frame.samples == 0 || frame.channels == 0 {
                        NO_SYNC
                    } else {
                        REPLACED_FRAME
                    };
                    return (status, used);
                }
                Err((error, _)) if error.is_init_error() => return (UNSUPPORTED, used),
                Err(_) => return (NO_SYNC, used),
            }
        }
    }
}

fn describe(info: &DecoderInfo) -> Frame {
    let output = &info.output_info;
    let mut frame = Frame {
        sample_rate: output.sampling_rate,
        channels: output.num_channels.into(),
        samples: output.frame_size.into(),
        delay: output.output_delay,
        loudness: output.output_loudness.into(),
        channel_types: output.channel_type.map(|kind| kind as u8),
        channel_indices: output.channel_indices,
        ..Frame::default()
    };
    if let Some(stream) = info.bs_info.stream_info() {
        frame.core_sample_rate = stream.sample_rate;
        frame.core_channels = stream.num_channels.into();
        frame.object_type = stream.aot as i32;
        for (part, flag) in [
            (ACFlags::SBR_PRESENT, FLAG_SBR),
            (ACFlags::PS_PRESENT, FLAG_PS),
            (ACFlags::USAC, FLAG_USAC),
            (ACFlags::DRC_PRESENT, FLAG_DRC),
        ] {
            if stream.flags.contains(part) {
                frame.flags |= flag;
            }
        }
    }
    frame
}

/// Does a task, and changes a panic into `failed`. A panic must not go through
/// the C interface.
fn guard<T>(failed: T, task: impl FnOnce() -> T) -> T {
    catch_unwind(AssertUnwindSafe(task)).unwrap_or(failed)
}

/// The version of this interface.
#[unsafe(no_mangle)]
pub extern "C" fn overseer_aac_interface_version() -> u32 {
    INTERFACE_VERSION
}

/// The name and the version of the decoder, as UTF-8 text that ends with zero.
#[unsafe(no_mangle)]
pub extern "C" fn overseer_aac_description() -> *const c_char {
    DESCRIPTION.as_ptr().cast()
}

/// Opens a decoder. `config` is the AudioSpecificConfig, only for
/// [`FORMAT_RAW`]. Gives a null pointer if this is not possible.
///
/// # Safety
///
/// `config` must point to `config_size` bytes, or be null with the size 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn overseer_aac_open(
    format: u32,
    config: *const u8,
    config_size: usize,
) -> *mut Decoder {
    guard(null_mut(), || {
        let config = if config.is_null() {
            &[]
        } else {
            // SAFETY: the caller obeys the rule above.
            unsafe { std::slice::from_raw_parts(config, config_size) }
        };
        Decoder::open(format, config).map_or(null_mut(), |decoder| Box::into_raw(Box::new(decoder)))
    })
}

/// Decodes one frame. Call it again with the data that it did not use, until
/// the result is [`NEED_DATA`]. For [`FORMAT_RAW`], each call must have one full
/// packet.
///
/// The samples have 32-bit floating point, and full scale is 1.0. The channels
/// are interleaved.
///
/// # Safety
///
/// `decoder` must come from [`overseer_aac_open`], and only one thread can use
/// it at the same time. `input` must point to `input_size` bytes, or be null
/// with the size 0. `samples` must point to `samples_size` values, and the size
/// must be [`SAMPLES_SIZE`] or more. `used` and `frame` must be valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn overseer_aac_decode(
    decoder: *mut Decoder,
    input: *const u8,
    input_size: usize,
    used: *mut usize,
    samples: *mut c_float,
    samples_size: usize,
    frame: *mut Frame,
) -> c_int {
    // SAFETY: the caller obeys the rule above, and a null pointer gives None.
    let (Some(decoder), Some(used), Some(frame)) =
        (unsafe { (decoder.as_mut(), used.as_mut(), frame.as_mut()) })
    else {
        return INVALID_ARGUMENT;
    };
    *used = 0;
    *frame = Frame::default();
    if samples.is_null() || samples_size < SAMPLES_SIZE || (input.is_null() && input_size != 0) {
        return INVALID_ARGUMENT;
    }
    if decoder.failed {
        return INTERNAL_ERROR;
    }
    let input = if input.is_null() {
        &[]
    } else {
        // SAFETY: the caller obeys the rule above.
        unsafe { std::slice::from_raw_parts(input, input_size) }
    };
    // SAFETY: the caller obeys the rule above.
    let samples = unsafe { std::slice::from_raw_parts_mut(samples, samples_size) };
    match guard(None, || Some(decoder.decode(input, samples, frame))) {
        Some((status, count)) => {
            *used = count;
            status
        }
        None => {
            decoder.failed = true;
            INTERNAL_ERROR
        }
    }
}

/// Closes a decoder. A null pointer has no effect.
///
/// # Safety
///
/// `decoder` must come from [`overseer_aac_open`]. Do not use it again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn overseer_aac_close(decoder: *mut Decoder) {
    if !decoder.is_null() {
        // SAFETY: the caller obeys the rule above.
        let decoder = unsafe { Box::from_raw(decoder) };
        guard((), || drop(decoder));
    }
}
