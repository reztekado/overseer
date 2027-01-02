// SPDX-License-Identifier: AGPL-3.0-only

//! FLAC (RFC 9639), in Ogg or without a container.
//!
//! Each frame has a number and two checksums, so that each loss and each damage
//! can be found. A frame does not need the frames before it. Thus the samples
//! are correct immediately, but the first frame after an interruption shows that
//! the audio before it is not continuous.

mod header;

use flac_sys::INFO;

use super::decoder::{Audio, later};
use super::ogg::Page;
use super::{Interruption, Position};
use crate::mp3::{MAX_TAG, TAG_START, tag_size};
pub use header::Info;
use header::{Header, MAX_HEADER, checksum};

/// This number of bytes is sufficient to know each type of start.
const START: usize = if MAX_HEADER > TAG_START {
    MAX_HEADER
} else {
    TAG_START
};

/// Larger tags are ignored. Pictures are in a different block.
const MAX_TAGS: usize = 1 << 20;

/// The types of the metadata blocks.
const STREAM_INFO: u8 = 0;
const TAGS: u8 = 4;

/// The positions of the channels, if the stream does not declare others.
fn positions(channels: u32) -> [Position; 8] {
    use Position::{Back as B, Front as F, LowFrequency as L, Side as S};
    match channels {
        4 => [F, F, B, B, F, F, F, F],
        5 => [F, F, F, B, B, F, F, F],
        6 => [F, F, F, L, B, B, F, F],
        7 => [F, F, F, L, B, S, S, F],
        8 => [F, F, F, L, B, B, S, S],
        _ => [F; 8],
    }
}

/// Decodes complete frames. Each container can use it.
#[derive(Debug)]
pub struct Frames {
    info: Option<Info>,
    /// Opens with the next frame.
    library: Option<flac_sys::Decoder>,
    /// The number that the next frame must have.
    next: u64,
    interruption: Option<Interruption>,
}

impl Frames {
    pub fn new(info: Option<Info>, interruption: Option<Interruption>) -> Self {
        Self {
            info,
            library: None,
            next: 0,
            interruption,
        }
    }

    pub fn interrupt(&mut self, reason: Interruption) {
        self.interruption = later(self.interruption, reason);
    }

    /// Decodes one frame.
    pub fn decode(&mut self, frame: &[u8], give: &mut impl FnMut(Audio<'_>)) -> Result<(), String> {
        let header = Header::read(frame, self.info.as_ref())
            .filter(|_| frame.iter().fold(0, |sum, byte| checksum(sum, *byte)) == 0);
        let Some(header) = header else {
            self.interrupt(Interruption::Damaged);
            return Ok(());
        };
        if header.number != self.next {
            self.interrupt(Interruption::Lost);
        }
        self.next = header.next;
        let library = match &mut self.library {
            Some(library) => library,
            none => none.insert(
                flac_sys::Decoder::new(self.info.as_ref().map(|info| &info.data))
                    .map_err(|_| "the FLAC decoder does not open".to_owned())?,
            ),
        };
        let Ok(block) = library.decode(frame) else {
            self.library = None;
            self.interrupt(Interruption::Damaged);
            return Ok(());
        };
        give(Audio {
            samples: block.samples,
            sample_rate: block.sample_rate,
            channels: block.channels as usize,
            codec: "FLAC",
            bit_rate: None,
            bits: Some(block.bits),
            interruption: self.interruption.take(),
            positions: positions(block.channels),
        });
        Ok(())
    }
}

/// Decodes one FLAC stream in Ogg. Each packet contains one frame or one block
/// of metadata.
#[derive(Debug)]
pub struct OggDecoder(Frames);

impl OggDecoder {
    /// Opens a decoder with the first packet of the stream. `interruption` tells
    /// if the audio continues from the stream before.
    pub fn new(packet: &[u8], interruption: Option<Interruption>) -> Result<Self, String> {
        // The version, the number of packets with metadata, and the usual start.
        let info = packet
            .strip_prefix(b"\x7fFLAC\x01")
            .and_then(|data| data.get(3..))
            .and_then(|data| data.strip_prefix(b"fLaC"))
            .filter(|data| data[0] & 0x7f == STREAM_INFO)
            .and_then(|data| data.get(4..)?.first_chunk::<INFO>())
            .ok_or("the FLAC header is not correct")?;
        Ok(Self(Frames::new(Some(Info { data: *info }), interruption)))
    }

    /// The tags are in a packet before the audio.
    pub fn tags<'a>(&self, packet: &'a [u8]) -> Option<&'a [u8]> {
        (packet.first()? & 0x7f == TAGS).then(|| packet.get(4..))?
    }

    /// Decodes the frames of a page.
    pub fn decode(&mut self, page: &Page, give: &mut impl FnMut(Audio<'_>)) -> Result<(), String> {
        if page.lost {
            self.0.interrupt(Interruption::Lost);
        }
        // The first byte of metadata is never 0xff.
        for packet in page
            .packets
            .iter()
            .filter(|data| data.first() == Some(&0xff))
        {
            self.0.decode(packet, give)?;
        }
        Ok(())
    }
}

/// The result of the search for the end of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The frame has this size, and its checksum is correct.
    Correct(usize),
    /// The next frame starts here, but the checksum is not correct.
    Damaged(usize),
    /// This is no frame, or its end is missing.
    Missing,
    NeedData,
}

/// The state of the search, because the data comes in blocks.
#[derive(Clone, Copy, Debug, Default)]
struct Search {
    position: usize,
    sum: u16,
}

impl Search {
    /// Searches for the end of the frame at the start of the data. The header
    /// does not contain the size. Thus the checksum must be correct, and a
    /// known start must come directly after the frame.
    fn end(&mut self, data: &[u8], header: &Header, info: Option<&Info>) -> End {
        while let Some(byte) = data.get(self.position) {
            if matches!(byte, 0xff | b'f' | b'I' | b'T' | b'A') && self.position > header.size {
                let after = &data[self.position..];
                if after.len() < START {
                    return End::NeedData;
                }
                let correct = self.sum == 0;
                match Header::read(after, info) {
                    Some(_) if correct => return End::Correct(self.position),
                    Some(next) if next.number == header.next => {
                        return End::Damaged(self.position);
                    }
                    _ if correct && (after.starts_with(b"fLaC") || tag_size(after).is_some()) => {
                        return End::Correct(self.position);
                    }
                    _ => {}
                }
            }
            if self.position > header.max_frame() {
                return End::Missing;
            }
            self.sum = checksum(self.sum, *byte);
            self.position += 1;
        }
        End::NeedData
    }
}

/// True if a complete frame starts here. `None` if more data is necessary.
pub fn is_frame(data: &[u8]) -> Option<bool> {
    let Some(header) = Header::read(data, None) else {
        return Some(false);
    };
    match Search::default().end(data, &header, None) {
        End::Correct(_) => Some(true),
        End::NeedData => None,
        End::Damaged(_) | End::Missing => Some(false),
    }
}

/// A part of a stream without a container.
enum Part {
    Frame(usize),
    /// The start of a stream: `fLaC`.
    Marker,
    /// A block of metadata, with its type and the size of its data.
    Metadata(u8, usize),
    /// Data without use.
    Skip(usize),
}

/// Decodes FLAC without a container.
#[derive(Debug)]
pub struct Decoder {
    frames: Frames,
    buffer: Vec<u8>,
    /// The remaining bytes of a tag or of metadata.
    skip: usize,
    /// The next data is a block of metadata.
    metadata: bool,
    search: Search,
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            frames: Frames::new(None, Some(Interruption::Start)),
            buffer: Vec::new(),
            skip: 0,
            metadata: false,
            search: Search::default(),
        }
    }

    /// Decodes the data, and gives the samples and the tags.
    pub fn decode(
        &mut self,
        data: &[u8],
        mut on_part: impl FnMut(Found<'_>),
    ) -> Result<(), String> {
        let skipped = self.skip.min(data.len());
        self.skip -= skipped;
        self.buffer.extend_from_slice(&data[skipped..]);
        let mut start = 0;
        while let Some(part) = self.next(start) {
            let data = &self.buffer[start..];
            let size = match part {
                Part::Frame(size) => {
                    let mut give = |audio: Audio<'_>| on_part(Found::Audio(audio));
                    self.frames.decode(&data[..size], &mut give)?;
                    size
                }
                Part::Marker => {
                    self.metadata = true;
                    // The frame before is complete, so that no audio is missing.
                    self.frames = Frames::new(None, self.frames.interruption);
                    4
                }
                Part::Metadata(kind, size) => {
                    self.metadata = data[0] & 0x80 == 0;
                    let data = data.get(4..4 + size);
                    match (kind, data) {
                        (STREAM_INFO, Some(data)) => {
                            self.frames.info = data.first_chunk().map(|data| Info { data: *data });
                        }
                        (TAGS, Some(data)) => on_part(Found::Tags(data)),
                        _ => {}
                    }
                    4 + size
                }
                Part::Skip(size) => size,
            };
            let available = size.min(self.buffer.len() - start);
            start += available;
            self.skip = size - available;
        }
        self.buffer.drain(..start);
        Ok(())
    }

    /// The next part of the data, or `None` if more data is necessary.
    fn next(&mut self, start: usize) -> Option<Part> {
        let data = &self.buffer[start..];
        if self.metadata {
            let header = data.first_chunk::<4>()?;
            let kind = header[0] & 0x7f;
            let size = u32::from_be_bytes([0, header[1], header[2], header[3]]) as usize;
            // The type 127 is not permitted, so that no frame can start here.
            if kind != 127 {
                let necessary = kind == STREAM_INFO || (kind == TAGS && size <= MAX_TAGS);
                if necessary && data.len() < 4 + size {
                    return None;
                }
                return Some(Part::Metadata(kind, size));
            }
            self.metadata = false;
        }
        let mut position = 0;
        loop {
            let data = &data[position..];
            // The data before this position is not a part of a frame.
            let skip = (position > 0).then_some(Part::Skip(position));
            if data.len() < START {
                return skip;
            }
            if data.starts_with(b"fLaC") {
                return skip.or(Some(Part::Marker));
            }
            if let Some(size) = tag_size(data).filter(|size| *size <= MAX_TAG) {
                return skip.or(Some(Part::Skip(size)));
            }
            let info = self.frames.info.as_ref();
            if let Some(header) = Header::read(data, info) {
                if skip.is_some() {
                    return skip;
                }
                match self.search.end(data, &header, info) {
                    End::NeedData => return None,
                    End::Correct(size) => {
                        self.search = Search::default();
                        return Some(Part::Frame(size));
                    }
                    End::Damaged(size) => {
                        self.search = Search::default();
                        self.frames.interrupt(Interruption::Damaged);
                        return Some(Part::Skip(size));
                    }
                    End::Missing => self.search = Search::default(),
                }
            }
            self.frames.interrupt(Interruption::Lost);
            position += 1;
        }
    }
}

/// What the decoder found.
pub enum Found<'a> {
    Audio(Audio<'a>),
    Tags(&'a [u8]),
}
