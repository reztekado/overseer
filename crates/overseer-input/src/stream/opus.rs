// SPDX-License-Identifier: AGPL-3.0-only

//! Opus in Ogg (RFC 6716 and RFC 7845).

use opus_sys::{MAX_SAMPLES, SAMPLE_RATE, packet_samples};

use super::decoder::{Audio, later};
use super::ogg::Page;
use super::{Interruption, Position};

/// A decoder that starts in the middle of a stream needs 0.5 s until its samples
/// are correct. RFC 7845 recommends 80 ms, which is sufficient to listen, but not
/// to measure. The document flac-opus.md describes the test.
const SETTLING: usize = 24_000;

/// The decoder settings in the first packet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Head {
    /// The number of samples at the start that are not a part of the audio.
    pre_skip: usize,
    /// The level change that each player must do, in steps of 1/256 dB.
    gain: i16,
    streams: u8,
    coupled: u8,
    mapping: Vec<u8>,
    positions: [Position; 8],
}

impl Head {
    fn read(packet: &[u8]) -> Result<Self, String> {
        let damaged = || "the Opus header is not correct".to_owned();
        let data = packet.strip_prefix(b"OpusHead").ok_or_else(damaged)?;
        let (head, rest) = data.split_first_chunk::<11>().ok_or_else(damaged)?;
        let (version, channels, family) = (head[0], head[1], head[10]);
        // The next versions with the same high bits stay compatible.
        if version & 0xf0 != 0 || channels == 0 {
            return Err(damaged());
        }
        let count = usize::from(channels);
        let (streams, coupled, mapping) = match family {
            0 if count <= 2 => (1, channels - 1, vec![0, 1][..count].to_vec()),
            1 | 255 if count <= 8 => {
                let (numbers, mapping) = rest.split_first_chunk::<2>().ok_or_else(damaged)?;
                let mapping = mapping.get(..count).ok_or_else(damaged)?;
                (numbers[0], numbers[1], mapping.to_vec())
            }
            _ => {
                return Err(format!(
                    "overseer does not support Opus with {channels} channels of the type {family}"
                ));
            }
        };
        Ok(Self {
            pre_skip: usize::from(u16::from_le_bytes([head[2], head[3]])),
            gain: i16::from_le_bytes([head[8], head[9]]),
            streams,
            coupled,
            mapping,
            positions: if family == 255 {
                [Position::Other; 8]
            } else {
                positions(count)
            },
        })
    }

    fn open(&self) -> Result<opus_sys::Decoder, String> {
        opus_sys::Decoder::new(self.streams, self.coupled, &self.mapping, self.gain)
            .map_err(|_| "the Opus decoder does not open".to_owned())
    }
}

/// The positions of the channels, in the sequence of Vorbis.
fn positions(channels: usize) -> [Position; 8] {
    use Position::{Back as B, Front as F, LowFrequency as L, Side as S};
    match channels {
        4 => [F, F, B, B, F, F, F, F],
        5 => [F, F, F, B, B, F, F, F],
        6 => [F, F, F, B, B, L, F, F],
        7 => [F, F, F, S, S, B, L, F],
        8 => [F, F, F, S, S, B, B, L],
        _ => [F; 8],
    }
}

/// Decodes one Opus stream.
#[derive(Debug)]
pub struct Decoder {
    head: Head,
    library: opus_sys::Decoder,
    /// The remaining samples that are not a part of the audio.
    pre_skip: usize,
    /// The position after the last page, in samples of each channel. `None`
    /// before the first audio page.
    position: Option<u64>,
    interruption: Option<Interruption>,
    /// The number of samples that are not correct after the interruption.
    settling: usize,
}

impl Decoder {
    /// Opens a decoder with the first packet of the stream. `interruption` tells
    /// if the audio continues from the stream before.
    pub fn new(packet: &[u8], interruption: Option<Interruption>) -> Result<Self, String> {
        let head = Head::read(packet)?;
        Ok(Self {
            library: head.open()?,
            pre_skip: head.pre_skip,
            head,
            position: None,
            interruption,
            settling: 0,
        })
    }

    /// The tags are in the second packet of the stream.
    pub fn tags<'a>(&self, packet: &'a [u8]) -> Option<&'a [u8]> {
        packet.strip_prefix(b"OpusTags")
    }

    /// Removes all that the library knows from the packets before.
    pub fn interrupt(&mut self, reason: Interruption) -> Result<(), String> {
        self.library = self.head.open()?;
        self.interruption = later(self.interruption, reason);
        self.settling = SETTLING;
        Ok(())
    }

    /// Decodes the audio packets of a page.
    pub fn decode(&mut self, page: &Page, give: &mut impl FnMut(Audio<'_>)) -> Result<(), String> {
        let packets = || {
            let packets = page.packets.iter();
            packets.filter(|packet| !page.start && !packet.starts_with(b"OpusTags"))
        };
        if packets().next().is_none() {
            // The tags can be on many pages, and only the numbers of the audio
            // pages are important.
            if page.lost && self.position.is_some() {
                self.interrupt(Interruption::Lost)?;
            }
            return Ok(());
        }
        // A damaged packet has no samples, and the position then shows a loss.
        let count: usize = packets().filter_map(|packet| packet_samples(packet)).sum();
        let end = page.granule.unwrap_or_else(|| {
            let start = self.position.unwrap_or(0);
            start.saturating_add(count as u64)
        });
        // A stream can end inside its last packet. The position then is less.
        let start = end.checked_sub(count as u64);
        let (lost, before) = match self.position {
            Some(position) if page.end => (start > Some(position), position),
            Some(position) => (start != Some(position), position),
            // The station started the stream before this connection.
            None => (start.is_some_and(|start| start > 0), start.unwrap_or(0)),
        };
        if lost || page.lost {
            self.interrupt(Interruption::Lost)?;
        }
        let before = if lost { start.unwrap_or(0) } else { before };
        self.position = Some(end);
        let mut left = if page.end {
            usize::try_from(end.saturating_sub(before)).unwrap_or(usize::MAX)
        } else {
            usize::MAX
        };
        for packet in packets() {
            self.packet(packet, &mut left, give)?;
        }
        Ok(())
    }

    /// Decodes one packet. Gives not more than `left` samples of each channel.
    pub fn packet(
        &mut self,
        packet: &[u8],
        left: &mut usize,
        give: &mut impl FnMut(Audio<'_>),
    ) -> Result<(), String> {
        let Ok(samples) = self.library.decode(packet) else {
            return self.interrupt(Interruption::Damaged);
        };
        let channels = self.head.mapping.len();
        let count = samples.len() / channels;
        debug_assert!(count <= MAX_SAMPLES);
        let end = count.min(*left);
        *left -= end;
        let start = self.pre_skip.min(end);
        self.pre_skip -= start;
        if start == end {
            return Ok(());
        }
        give(Audio {
            samples: &samples[start * channels..end * channels],
            sample_rate: SAMPLE_RATE,
            channels,
            codec: "Opus",
            bit_rate: None,
            bits: None,
            interruption: self.interruption,
            positions: self.head.positions,
        });
        self.settling = self.settling.saturating_sub(end - start);
        if self.settling == 0 {
            self.interruption = None;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Decoder, Head, Position};

    fn head(channels: u8, family: u8, rest: &[u8]) -> Vec<u8> {
        let mut head = b"OpusHead\x01".to_vec();
        head.push(channels);
        head.extend([0x38, 1, 0x80, 0xbb, 0, 0, 0, 0xff, family]);
        head.extend_from_slice(rest);
        head
    }

    #[test]
    fn reads_the_header() {
        let stereo = Head::read(&head(2, 0, &[])).unwrap();
        assert_eq!((stereo.pre_skip, stereo.gain), (312, -256));
        assert_eq!((stereo.streams, stereo.coupled), (1, 1));
        let surround = head(6, 1, &[4, 2, 0, 4, 1, 2, 3, 5]);
        let surround = Head::read(&surround).unwrap();
        assert_eq!(surround.mapping, [0, 4, 1, 2, 3, 5]);
        assert_eq!(surround.positions[5], Position::LowFrequency);
    }

    #[test]
    fn refuses_an_incorrect_header() {
        let mut version = head(2, 0, &[]);
        version[8] = 16;
        for data in [
            &head(2, 0, &[])[..18],
            &head(0, 0, &[]),
            &head(3, 0, &[]),
            &head(6, 1, &[4, 2, 0, 4, 1]),
            &head(4, 2, &[4, 0, 0, 1, 2, 3]),
            &head(9, 255, &[9, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]),
            // More channels than the streams contain.
            &head(2, 1, &[1, 0, 0, 1]),
            &version,
        ] {
            assert!(Decoder::new(data, None).is_err());
        }
    }
}
