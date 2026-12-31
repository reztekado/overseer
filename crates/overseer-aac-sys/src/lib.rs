// SPDX-License-Identifier: AGPL-3.0-only

//! Opens the separate AAC library, if the user compiled it.
//!
//! overseer does not contain an AAC decoder. The folder `aac` of the repository
//! contains the source of the library, and the user puts the compiled file next
//! to the overseer program. This crate finds, opens and tests that file.
//!
//! A damaged library file can stop the full process, and no code can prevent
//! this. Thus do the first [`Library::open`] and [`Library::self_test`] of a new
//! file in a separate process.

use std::ffi::{CStr, c_char, c_int};
use std::fmt;
use std::path::Path;
use std::ptr::{NonNull, null};
use std::sync::Arc;

mod self_test;

/// The version of the C interface that this crate can use.
pub const INTERFACE_VERSION: u32 = 1;

/// The name of the library file, or `None` if there is no AAC library for this
/// type of computer.
pub const FILE_NAME: Option<&str> = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("overseer-aac-windows-x64.dll")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("liboverseer-aac-linux-x64.so")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("liboverseer-aac-linux-arm64.so")
} else {
    None
};

/// 8 channels with 4096 samples.
const SAMPLES_SIZE: usize = 8 * 4096;

const FORMAT_ADTS: u32 = 1;
const FORMAT_LOAS: u32 = 2;
const FORMAT_RAW: u32 = 3;

const FRAME: c_int = 0;
const NEED_DATA: c_int = 1;
const REPLACED_FRAME: c_int = 2;
const NO_SYNC: c_int = 3;
const UNSUPPORTED: c_int = -2;

const FLAG_SBR: u32 = 1;
const FLAG_PS: u32 = 2;
const FLAG_USAC: u32 = 4;
const FLAG_DRC: u32 = 8;

/// The reason why overseer cannot use the AAC library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenError {
    /// There is no such file. This is a usual condition, not an error.
    Missing,
    /// The file is not a library, or it is not our AAC library.
    Damaged(String),
    /// The library has a different version of the C interface.
    OtherVersion(u32),
    /// The library gives incorrect audio.
    WrongAudio(String),
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("there is no AAC library"),
            Self::Damaged(reason) => write!(f, "the AAC library is damaged: {reason}"),
            Self::OtherVersion(version) => write!(
                f,
                "the AAC library has the interface version {version}, \
                 but overseer needs the version {INTERFACE_VERSION}"
            ),
            Self::WrongAudio(reason) => {
                write!(f, "the AAC library gives incorrect audio: {reason}")
            }
        }
    }
}

impl std::error::Error for OpenError {}

/// The reason why a decoder cannot continue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The decoder does not know this type of stream.
    Unsupported,
    /// The decoder has an internal error. Open a new decoder.
    Internal,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "the AAC library cannot decode this type of stream",
            Self::Internal => "the AAC library has an internal error",
        })
    }
}

impl std::error::Error for DecodeError {}

/// The form of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format<'a> {
    /// Frames with ADTS headers, as most of the internet radio stations.
    Adts,
    /// Frames with LOAS headers and LATM.
    Loas,
    /// Packets without headers, as in MP4 files. The value is the
    /// AudioSpecificConfig. Give one full packet to each [`Decoder::decode`].
    Raw(&'a [u8]),
}

/// The data of a frame, in the form of the C interface.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct RawFrame {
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

/// The position of a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    /// Front speakers.
    Front,
    /// Side speakers.
    Side,
    /// Back speakers.
    Back,
    /// The channel for low frequency effects.
    LowFrequency,
    /// A different position, or no position.
    Other,
}

/// One decoded frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// The interleaved samples. Full scale is 1.0, and a sample can be above it.
    pub samples: &'a [f32],
    /// The data of the frame was damaged, and the samples are a replacement.
    /// Do not measure them.
    pub replaced: bool,
    data: RawFrame,
}

impl Frame<'_> {
    /// The sample rate of the samples, in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.data.sample_rate
    }

    /// The number of channels.
    pub fn channels(&self) -> usize {
        self.data.channels as usize
    }

    /// The position of a channel. The channels are in the order of WAV files.
    pub fn position(&self, channel: usize) -> Position {
        match self.data.channel_types.get(channel) {
            Some(1) => Position::Front,
            Some(2) => Position::Side,
            Some(3) => Position::Back,
            Some(4) => Position::LowFrequency,
            _ => Position::Other,
        }
    }

    /// The delay that the decoder adds, in samples.
    pub fn delay(&self) -> u32 {
        self.data.delay
    }

    /// The sample rate of the AAC part of the stream, in Hz. With HE-AAC, it is
    /// frequently one half of the output sample rate.
    pub fn core_sample_rate(&self) -> u32 {
        self.data.core_sample_rate
    }

    /// The number of channels of the AAC part of the stream.
    pub fn core_channels(&self) -> u32 {
        self.data.core_channels
    }

    /// The loudness that the stream declares, in dB below full scale. The
    /// decoder does not change the level to agree with it.
    pub fn declared_loudness(&self) -> Option<f32> {
        (self.data.loudness >= 0).then_some(self.data.loudness as f32 * -0.25)
    }

    /// The stream has data for dynamic range control. The decoder ignores it.
    pub fn has_range_control(&self) -> bool {
        self.data.flags & FLAG_DRC != 0
    }

    /// The usual name of the type of AAC.
    pub fn codec(&self) -> &'static str {
        let flags = self.data.flags;
        if flags & FLAG_USAC != 0 {
            "xHE-AAC"
        } else if flags & FLAG_PS != 0 {
            "HE-AAC v2"
        } else if flags & FLAG_SBR != 0 {
            "HE-AAC"
        } else {
            match self.data.object_type {
                2 => "AAC-LC",
                23 => "AAC-LD",
                39 => "AAC-ELD",
                _ => "AAC",
            }
        }
    }
}

/// The result of one step of the decoder.
#[derive(Clone, Copy, Debug)]
pub enum Output<'a> {
    /// There is a frame.
    Frame(Frame<'a>),
    /// The decoder used all the data, and it needs more.
    NeedData,
    /// There is no frame at this position. The decoder continues to search.
    NoSync,
}

type Handle = std::ffi::c_void;

/// The C functions of the library. They stay in the memory until the program
/// stops, because the library has data for each thread.
struct Functions {
    description: unsafe extern "C" fn() -> *const c_char,
    open: unsafe extern "C" fn(u32, *const u8, usize) -> *mut Handle,
    decode: unsafe extern "C" fn(
        *mut Handle,
        *const u8,
        usize,
        *mut usize,
        *mut f32,
        usize,
        *mut RawFrame,
    ) -> c_int,
    close: unsafe extern "C" fn(*mut Handle),
}

/// The open AAC library.
#[derive(Clone)]
pub struct Library(Arc<Functions>);

impl fmt::Debug for Library {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Library")
    }
}

impl Library {
    /// Opens the library file. The path must be absolute, so that the system
    /// does not search in other folders.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        let damaged = |error: libloading::Error| OpenError::Damaged(error.to_string());
        if !path.is_absolute() {
            return Err(OpenError::Damaged("the path is not absolute".to_owned()));
        }
        if !path.exists() {
            return Err(OpenError::Missing);
        }
        // SAFETY: the user made this file for overseer. The library of the
        // folder `aac` does nothing when it opens.
        let library = unsafe { libloading::Library::new(path) }.map_err(damaged)?;
        // The version comes first, because the other functions can be different.
        // SAFETY: this function has the same type in all the versions.
        let version = unsafe {
            let version: libloading::Symbol<unsafe extern "C" fn() -> u32> = library
                .get(b"overseer_aac_interface_version\0")
                .map_err(damaged)?;
            version()
        };
        if version != INTERFACE_VERSION {
            // Not closed, for the same reason as below.
            std::mem::forget(library);
            return Err(OpenError::OtherVersion(version));
        }
        // SAFETY: the types agree with this version of `aac/src/lib.rs`.
        let functions = unsafe {
            Functions {
                description: *library
                    .get(b"overseer_aac_description\0")
                    .map_err(damaged)?,
                open: *library.get(b"overseer_aac_open\0").map_err(damaged)?,
                decode: *library.get(b"overseer_aac_decode\0").map_err(damaged)?,
                close: *library.get(b"overseer_aac_close\0").map_err(damaged)?,
            }
        };
        std::mem::forget(library);
        Ok(Self(Arc::new(functions)))
    }

    /// The name and the version of the decoder, for the report.
    pub fn description(&self) -> String {
        // SAFETY: the function gives a constant text that ends with zero.
        unsafe {
            let text = (self.0.description)();
            if text.is_null() {
                return String::new();
            }
            CStr::from_ptr(text).to_string_lossy().into_owned()
        }
    }

    /// Decodes a signal with a known level and frequency, and examines the
    /// result. Do this before the first use of a library.
    pub fn self_test(&self) -> Result<(), OpenError> {
        self_test::run(self).map_err(OpenError::WrongAudio)
    }

    /// Opens a decoder.
    pub fn decoder(&self, format: Format<'_>) -> Result<Decoder, DecodeError> {
        let (number, config): (_, &[u8]) = match format {
            Format::Adts => (FORMAT_ADTS, &[]),
            Format::Loas => (FORMAT_LOAS, &[]),
            Format::Raw(config) => (FORMAT_RAW, config),
        };
        let pointer = if config.is_empty() {
            null()
        } else {
            config.as_ptr()
        };
        // SAFETY: the pointer and the size are those of one slice.
        let handle = unsafe { (self.0.open)(number, pointer, config.len()) };
        Ok(Decoder {
            handle: NonNull::new(handle).ok_or(DecodeError::Unsupported)?,
            functions: Arc::clone(&self.0),
            samples: vec![0.0; SAMPLES_SIZE].into(),
        })
    }
}

/// An open decoder for one stream.
pub struct Decoder {
    handle: NonNull<Handle>,
    functions: Arc<Functions>,
    samples: Box<[f32]>,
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
    /// Decodes one frame at most. Gives the result and the number of bytes that
    /// the decoder used. Call it again with the other bytes, until the result is
    /// [`Output::NeedData`].
    pub fn decode(&mut self, input: &[u8]) -> Result<(Output<'_>, usize), DecodeError> {
        let mut used = 0;
        let mut data = RawFrame::default();
        // SAFETY: the handle is open, each pointer is valid during the call, and
        // each size is that of its slice.
        let status = unsafe {
            (self.functions.decode)(
                self.handle.as_ptr(),
                input.as_ptr(),
                input.len(),
                &mut used,
                self.samples.as_mut_ptr(),
                self.samples.len(),
                &mut data,
            )
        };
        if used > input.len() || (status == NEED_DATA && used < input.len()) {
            return Err(DecodeError::Internal);
        }
        let output = match status {
            FRAME | REPLACED_FRAME => {
                let size = (data.channels as usize).saturating_mul(data.samples as usize);
                let samples = self.samples.get(..size).filter(|s| !s.is_empty());
                Output::Frame(Frame {
                    samples: samples.ok_or(DecodeError::Internal)?,
                    replaced: status == REPLACED_FRAME,
                    data,
                })
            }
            NEED_DATA => Output::NeedData,
            NO_SYNC => Output::NoSync,
            UNSUPPORTED => return Err(DecodeError::Unsupported),
            _ => return Err(DecodeError::Internal),
        };
        Ok((output, used))
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and nothing uses it after this call.
        unsafe { (self.functions.close)(self.handle.as_ptr()) }
    }
}
