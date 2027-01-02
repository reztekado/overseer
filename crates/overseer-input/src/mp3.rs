// SPDX-License-Identifier: AGPL-3.0-only

//! The MP3 decoder (MPEG-1, MPEG-2 and MPEG-2.5, layer III).
//!
//! The library mpg123 calculates the samples. This module finds the frames,
//! and it knows if the data of each frame is complete. An MP3 frame uses data
//! of the frames before it, so that one lost frame also changes the next ones.
//! [`Frame::interruption`] tells which samples are not correct.

use std::fmt;

mod header;
mod info;

pub use header::{Emphasis, Mode, Version};
pub use info::Info;

pub(crate) use header::Header;
use header::{HEADER, MAX_FRAME, Side};
pub(crate) use info::{TAG_START, tag_size};

/// The delay of each decoder that obeys the standard, in samples. The delay of
/// the encoder is not a part of it. Refer to [`Info::delay`].
pub const DELAY: u32 = 529;

/// After an interruption, the first samples also contain the audio before it:
/// one granule for the overlap, and 480 samples for the filter bank.
const SETTLING: usize = 576 + 480;

/// Free format needs the headers of three frames, and a tag start after them.
const BUFFER: usize = 4 * MAX_FRAME;

/// Larger tags are not usual. It is more probable that it is not a tag.
pub(crate) const MAX_TAG: usize = 1 << 24;

/// A peak above this limit (24 dB above full scale) comes from damaged data. One
/// of the ISO test streams has a peak of 7.9.
const MAX_SAMPLE: f32 = 16.0;

/// The decoder has an internal error. Open a new decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeError;

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the MP3 decoder has an internal error")
    }
}

impl std::error::Error for DecodeError {}

impl From<mpg123_sys::Error> for DecodeError {
    fn from(_: mpg123_sys::Error) -> Self {
        Self
    }
}

/// The reason why the samples of a frame are not correct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interruption {
    /// The stream started. The data before the start is not known.
    Start,
    /// Data is missing between this frame and the frames before it.
    Lost,
    /// The data of a frame is damaged.
    Damaged,
    /// The sample rate or the number of channels changed.
    NewFormat,
    /// An HLS station declares that two different recordings or encoders meet
    /// here. No data is missing.
    Discontinuity,
}

/// One decoded frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// The interleaved samples. Full scale is 1.0, and a sample can be above it.
    pub samples: &'a [f32],
    /// If there is a value, do not measure the samples. They are silence, or
    /// they start from silence.
    pub interruption: Option<Interruption>,
    /// The number of bytes before this frame that are not a part of a frame or
    /// of a tag.
    pub lost_bytes: u64,
    /// The result of the checksum, or `None` if the frame has no checksum. It
    /// does not include the audio data. Some encoders write incorrect values,
    /// so that only a change from correct to incorrect is an interruption.
    pub checksum: Option<bool>,
    /// The size of the frame in bytes.
    pub size: usize,
    header: Header,
}

impl Frame<'_> {
    /// The sample rate, in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.header.sample_rate()
    }

    /// The number of channels. If there are two, the left one is the first.
    pub fn channels(&self) -> usize {
        self.header.channels()
    }

    /// The bit rate that the header declares, in kbit/s, or `None` for free
    /// format. With a variable bit rate, each frame can have a different value.
    pub fn bit_rate(&self) -> Option<u32> {
        self.header.bit_rate()
    }

    /// The version of the MPEG standard.
    pub fn version(&self) -> Version {
        self.header.version()
    }

    /// How the frame contains the channels.
    pub fn mode(&self) -> Mode {
        self.header.mode()
    }

    /// The pre-emphasis that the frame declares. The decoder does not correct it.
    pub fn emphasis(&self) -> Emphasis {
        self.header.emphasis()
    }

    /// The frame declares that it has a copyright.
    pub fn copyright(&self) -> bool {
        self.header.copyright()
    }

    /// The frame declares that it is not a copy.
    pub fn original(&self) -> bool {
        self.header.original()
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

/// The data of a frame that is ready.
struct Ready {
    header: Header,
    size: usize,
    interruption: Option<Interruption>,
    lost_bytes: u64,
    checksum: Option<bool>,
}

enum Step {
    Frame(Ready),
    NeedData,
    NoSync,
    /// The decoder used a tag or an information frame.
    Again,
}

/// The result of the search for a frame at one position.
enum Found {
    Frame(Header, usize),
    NoFrame,
    NeedData,
}

/// The library, and what we know about the data that it has.
#[derive(Debug)]
struct Calculation {
    library: mpg123_sys::Decoder,
    /// The data of the last frames without an interruption, which the next
    /// frame can use. The frames before it did not use these bytes.
    unused: usize,
    /// The reason of the last interruption, and the number of samples that it
    /// continues to change.
    interruption: Option<Interruption>,
    settling: usize,
}

impl Calculation {
    /// Removes all that the library knows from the frames before.
    fn interrupt(&mut self, reason: Interruption) -> Result<(), DecodeError> {
        self.library.reset()?;
        self.unused = 0;
        self.interruption = Some(reason);
        self.settling = SETTLING;
        Ok(())
    }
}

/// An open decoder for one stream.
#[derive(Debug)]
pub struct Decoder {
    calculation: Calculation,
    /// The data that waits, from `start`.
    buffer: Vec<u8>,
    start: usize,
    /// The remaining bytes of a tag.
    skip: usize,
    /// There is no more data.
    ended: bool,
    /// The header of the last frame.
    last: Option<Header>,
    /// The size of the free format frames, without padding.
    free: Option<usize>,
    lost_bytes: u64,
    /// There was a frame with a correct checksum.
    checksum_seen: bool,
    info: Option<Info>,
    samples: Vec<f32>,
}

impl Decoder {
    /// Opens a decoder.
    pub fn new() -> Result<Self, DecodeError> {
        Ok(Self {
            calculation: Calculation {
                library: mpg123_sys::Decoder::new()?,
                unused: 0,
                interruption: Some(Interruption::Start),
                settling: SETTLING,
            },
            buffer: Vec::with_capacity(BUFFER),
            start: 0,
            skip: 0,
            ended: false,
            last: None,
            free: None,
            lost_bytes: 0,
            checksum_seen: false,
            info: None,
            samples: Vec::with_capacity(2 * 1152),
        })
    }

    /// The last information frame of the stream.
    pub fn info(&self) -> Option<&Info> {
        self.info.as_ref()
    }

    /// Decodes one frame at most. Gives the result and the number of bytes that
    /// the decoder used. Call it again with the other bytes, until the result is
    /// [`Output::NeedData`].
    ///
    /// The decoder gives a frame when it has the header of the next frame.
    /// Thus it can find a frame with missing bytes.
    pub fn decode(&mut self, input: &[u8]) -> Result<(Output<'_>, usize), DecodeError> {
        let mut used = 0;
        loop {
            used += self.add(&input[used..]);
            match self.step()? {
                Step::NeedData if used < input.len() => {}
                Step::Again => {}
                step => return Ok((self.output(step), used)),
            }
        }
    }

    /// Decodes the last frames, at the end of the stream. Call it until the
    /// result is [`Output::NeedData`]. A live stream does not need it.
    pub fn finish(&mut self) -> Result<Output<'_>, DecodeError> {
        self.ended = true;
        loop {
            match self.step()? {
                Step::Again => {}
                step => return Ok(self.output(step)),
            }
        }
    }

    /// Tells the decoder that data is missing between the last input and the
    /// next one, for example after a new connection. The decoder finds most of
    /// the losses itself, but it cannot always find the loss of full frames.
    pub fn data_lost(&mut self) -> Result<(), DecodeError> {
        self.lost_bytes += (self.buffer.len() - self.start) as u64;
        self.buffer.clear();
        self.start = 0;
        self.skip = 0;
        // Before the first frame, the reason stays the start of the stream.
        if self.last.is_some() {
            self.calculation.interrupt(Interruption::Lost)?;
        }
        Ok(())
    }

    fn output(&self, step: Step) -> Output<'_> {
        match step {
            Step::Frame(ready) => Output::Frame(Frame {
                samples: &self.samples,
                interruption: ready.interruption,
                lost_bytes: ready.lost_bytes,
                checksum: ready.checksum,
                size: ready.size,
                header: ready.header,
            }),
            Step::NoSync => Output::NoSync,
            Step::NeedData | Step::Again => Output::NeedData,
        }
    }

    /// Copies data to the buffer, and gives the number of bytes that it used.
    fn add(&mut self, input: &[u8]) -> usize {
        let skipped = self.skip.min(input.len());
        self.skip -= skipped;
        let input = &input[skipped..];
        if self.buffer.len() + input.len() > BUFFER {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        let count = input.len().min(BUFFER - self.buffer.len());
        self.buffer.extend_from_slice(&input[..count]);
        skipped + count
    }

    /// Removes a tag or a frame from the buffer. The remaining part of a large
    /// tag comes later.
    fn remove(&mut self, size: usize) {
        let available = self.buffer.len() - self.start;
        self.start += size.min(available);
        self.skip = size.saturating_sub(available);
    }

    fn step(&mut self) -> Result<Step, DecodeError> {
        let data = &self.buffer[self.start..];
        let mut position = 0;
        let found = loop {
            let data = &data[position..];
            if data.len() < info::TAG_START && !self.ended {
                break Found::NeedData;
            }
            if data.len() < HEADER {
                break Found::NeedData;
            }
            if let Some(size) = info::tag_size(data).filter(|size| *size <= MAX_TAG) {
                self.lost_bytes += position as u64;
                self.remove(position + size);
                return Ok(Step::Again);
            }
            match self.find(data, position > 0 || self.lost_bytes > 0) {
                Found::NoFrame => position += 1,
                found => break found,
            }
        };
        self.start += position;
        self.lost_bytes += position as u64;
        match found {
            Found::Frame(header, size) => self.frame(header, size),
            _ if position > 0 => Ok(Step::NoSync),
            _ => Ok(Step::NeedData),
        }
    }

    /// Examines if a frame starts here. The next frame or a tag must come
    /// directly after it. If not, some bytes of the frame are missing, or it is
    /// not a frame. `searching` is true if this is not the end of a frame. The
    /// data of a frame can look like a header, and with a test tone, this can
    /// occur at the same position in each frame. Thus the decoder then needs
    /// three headers of the same type, and the data between them must agree.
    fn find(&self, data: &[u8], searching: bool) -> Found {
        let Some(header) = Header::read(data) else {
            return Found::NoFrame;
        };
        let continues = !searching && self.last.is_some_and(|last| last.same_format(header));
        let free = match (header.bit_rate(), self.free) {
            (Some(_), _) => None,
            (None, Some(free)) if continues => Some(free),
            (None, _) => match self.free_size(header, data) {
                Ok(Some(size)) => Some(size - header.padding()),
                Ok(None) => return Found::NoFrame,
                Err(()) => return Found::NeedData,
            },
        };
        let (mut position, mut current) = (0, header);
        let mut unused = usize::MAX;
        for _ in 0..if continues { 1 } else { 2 } {
            let start = position;
            match current.size(free) {
                Some(size) if size >= current.side_start() + current.side_size() => {
                    position += size;
                }
                _ => return Found::NoFrame,
            }
            let after = data.get(position..).unwrap_or_default();
            if after.len() < info::TAG_START && !self.ended {
                return Found::NeedData;
            }
            if !continues {
                let Some(frame) = data.get(start..position) else {
                    return Found::NoFrame;
                };
                let damaged = header::checksum(current, frame) == Some(false);
                match Side::read(current, frame) {
                    Some(side) if side.begin <= unused && !(damaged && self.checksum_seen) => {
                        unused = side.unused;
                    }
                    _ => return Found::NoFrame,
                }
            }
            if info::tag_size(after).is_some() || (self.ended && position == data.len()) {
                break;
            }
            match Header::read(after) {
                Some(next) if continues || next.same_stream(header) => current = next,
                // Some bytes after the last frame, which are not a header.
                None if continues && self.ended && !after.is_empty() && after.len() < HEADER => {}
                _ => return Found::NoFrame,
            }
        }
        match header.size(free) {
            Some(size) => Found::Frame(header, size),
            None => Found::NoFrame,
        }
    }

    /// Finds the size of the first free format frame, with its padding. Three
    /// headers must have the same distance. Gives an error if it needs more data.
    fn free_size(&self, header: Header, data: &[u8]) -> Result<Option<usize>, ()> {
        let same = |position: usize| {
            data.get(position..)
                .and_then(Header::read)
                .filter(|next| next.same_format(header) && next.bit_rate().is_none())
        };
        for size in header.side_start() + header.side_size()..=MAX_FRAME {
            if let Some(second) = same(size) {
                let third = 2 * size - header.padding() + second.padding();
                if same(third).is_some() {
                    return Ok(Some(size));
                }
            }
        }
        if data.len() < 2 * MAX_FRAME + HEADER + 1 && !self.ended {
            return Err(());
        }
        Ok(None)
    }

    fn frame(&mut self, header: Header, size: usize) -> Result<Step, DecodeError> {
        let range = self.start..self.start + size;
        self.remove(size);
        let frame = &self.buffer[range];
        if let Some(info) = Info::read(header, frame) {
            self.info = Some(info);
            return Ok(Step::Again);
        }

        let lost_bytes = std::mem::take(&mut self.lost_bytes);
        let changed = self.last.is_some_and(|last| !last.same_format(header));
        let start = self.last.is_none();
        self.last = Some(header);
        if header.bit_rate().is_none() {
            self.free = Some(size - header.padding());
        }
        let checksum = header::checksum(header, frame);
        // Some encoders always write an incorrect checksum. Their frames are
        // not damaged.
        let damaged = checksum == Some(false) && self.checksum_seen;
        self.checksum_seen |= checksum == Some(true);

        let state = &mut self.calculation;
        let body = size - header.side_start() - header.side_size();
        let side = Side::read(header, frame).filter(|_| !damaged);
        self.samples.clear();
        if let Some(side) = side {
            if (lost_bytes > 0 && !start) || (side.begin > state.unused && state.settling == 0) {
                // The second condition is true if a full frame is missing.
                state.interrupt(Interruption::Lost)?;
            } else if changed {
                state.interruption = Some(Interruption::NewFormat);
                state.settling = SETTLING;
            }
            let complete = side.begin <= state.unused;
            // If the data is not complete, mpg123 only keeps this frame, because
            // the next ones can use it.
            let samples = state.library.decode(frame)?;
            let correct = samples.len() == header.samples() * header.channels()
                && samples.iter().all(|sample| sample.abs() <= MAX_SAMPLE);
            state.unused = side.unused.min(state.unused + body);
            if complete && correct {
                self.samples.extend_from_slice(samples);
            } else if complete {
                state.interrupt(Interruption::Damaged)?;
            }
        } else {
            state.interrupt(Interruption::Damaged)?;
        }

        let ready = Ready {
            header,
            size,
            interruption: state.interruption,
            lost_bytes,
            checksum,
        };
        if self.samples.is_empty() {
            let silence = header.samples() * header.channels();
            self.samples.resize(silence, 0.0);
        } else {
            state.settling = state.settling.saturating_sub(header.samples());
            if state.settling == 0 {
                state.interruption = None;
            }
        }
        Ok(Step::Frame(ready))
    }
}
