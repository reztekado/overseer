// SPDX-License-Identifier: AGPL-3.0-only

//! The header and the side information of a layer III frame.

/// The number of bytes of a header.
pub const HEADER: usize = 4;

/// The largest frame that overseer accepts: 640 kbit/s at 32 kHz. Only free
/// format frames can be larger than 1441 bytes.
pub const MAX_FRAME: usize = 2881;

/// The version of the MPEG standard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    /// MPEG-1: 32, 44.1 and 48 kHz.
    Mpeg1,
    /// MPEG-2: 16, 22.05 and 24 kHz.
    Mpeg2,
    /// MPEG-2.5, which is not a part of the standard: 8, 11.025 and 12 kHz.
    Mpeg25,
}

/// How a frame contains the channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Two channels, each with its own data.
    Stereo,
    /// Two channels with common data.
    Joint {
        /// The frame contains the sum and the difference of the channels.
        mid_side: bool,
        /// The high frequencies have one signal and a level for each channel.
        /// This changes the stereo image.
        intensity: bool,
    },
    /// Two channels that are not related, for example two languages.
    Dual,
    /// One channel.
    Mono,
}

/// The pre-emphasis that the header declares. The decoder does not correct it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    /// No pre-emphasis. This is usual.
    None,
    /// 50/15 microseconds.
    Us50,
    /// CCITT J.17.
    J17,
    /// The header has the reserved value.
    Reserved,
}

/// The header of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header(u32);

impl Header {
    /// Reads a header, or gives `None` if these bytes are not a header of
    /// layer III.
    pub fn read(data: &[u8]) -> Option<Self> {
        let header = Self(u32::from_be_bytes(*data.first_chunk()?));
        let correct = header.bits(21, 11) == 0x7ff
            && header.bits(19, 2) != 1
            && header.bits(17, 2) == 1
            && header.bits(12, 4) != 15
            && header.bits(10, 2) != 3;
        correct.then_some(header)
    }

    fn bits(self, first: u32, count: u32) -> u32 {
        self.0 >> first & ((1 << count) - 1)
    }

    pub fn version(self) -> Version {
        match self.bits(19, 2) {
            0 => Version::Mpeg25,
            2 => Version::Mpeg2,
            _ => Version::Mpeg1,
        }
    }

    pub fn sample_rate(self) -> u32 {
        let rate = [44_100, 48_000, 32_000, 0][self.bits(10, 2) as usize];
        match self.version() {
            Version::Mpeg1 => rate,
            Version::Mpeg2 => rate / 2,
            Version::Mpeg25 => rate / 4,
        }
    }

    /// The declared bit rate in kbit/s, or `None` for free format.
    pub fn bit_rate(self) -> Option<u32> {
        const MPEG1: [u32; 16] = [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ];
        const MPEG2: [u32; 16] = [
            0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ];
        let table = match self.version() {
            Version::Mpeg1 => MPEG1,
            _ => MPEG2,
        };
        Some(table[self.bits(12, 4) as usize]).filter(|rate| *rate != 0)
    }

    pub fn has_checksum(self) -> bool {
        self.bits(16, 1) == 0
    }

    /// The number of padding bytes, 0 or 1.
    pub fn padding(self) -> usize {
        self.bits(9, 1) as usize
    }

    /// The size of the frame in bytes, with the header. `free` is the size
    /// without padding of the free format frames of this stream.
    pub fn size(self, free: Option<usize>) -> Option<usize> {
        let size = match self.bit_rate() {
            Some(rate) => {
                let bytes = self.samples() as u32 / 8 * rate * 1000 / self.sample_rate();
                bytes as usize
            }
            None => free?,
        };
        Some(size + self.padding())
    }

    /// The number of samples of one channel.
    pub fn samples(self) -> usize {
        match self.version() {
            Version::Mpeg1 => 1152,
            _ => 576,
        }
    }

    pub fn mode(self) -> Mode {
        match self.bits(6, 2) {
            0 => Mode::Stereo,
            1 => Mode::Joint {
                mid_side: self.bits(5, 1) == 1,
                intensity: self.bits(4, 1) == 1,
            },
            2 => Mode::Dual,
            _ => Mode::Mono,
        }
    }

    pub fn channels(self) -> usize {
        match self.mode() {
            Mode::Mono => 1,
            _ => 2,
        }
    }

    pub fn copyright(self) -> bool {
        self.bits(3, 1) == 1
    }

    pub fn original(self) -> bool {
        self.bits(2, 1) == 1
    }

    pub fn emphasis(self) -> Emphasis {
        match self.bits(0, 2) {
            0 => Emphasis::None,
            1 => Emphasis::Us50,
            3 => Emphasis::J17,
            _ => Emphasis::Reserved,
        }
    }

    /// True if the two frames give audio with the same format.
    pub fn same_format(self, other: Self) -> bool {
        self.version() == other.version()
            && self.sample_rate() == other.sample_rate()
            && self.channels() == other.channels()
    }

    /// True if the two frames can be from the same encoder.
    pub fn same_stream(self, other: Self) -> bool {
        self.same_format(other)
            && self.has_checksum() == other.has_checksum()
            && self.emphasis() == other.emphasis()
            && self.bit_rate().is_none() == other.bit_rate().is_none()
    }

    /// The position of the side information in the frame.
    pub fn side_start(self) -> usize {
        HEADER + if self.has_checksum() { 2 } else { 0 }
    }

    /// The size of the side information in bytes.
    pub fn side_size(self) -> usize {
        match (self.version(), self.channels()) {
            (Version::Mpeg1, 1) => 17,
            (Version::Mpeg1, _) => 32,
            (_, 1) => 9,
            _ => 17,
        }
    }
}

/// The parts of the side information that show if the data is complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    /// The data of the frame starts this number of bytes before the frame.
    pub begin: usize,
    /// The number of bytes at the end of the frame that it does not use. The
    /// next frame can use them.
    pub unused: usize,
}

impl Side {
    /// Reads the side information of a full frame. Gives `None` if it has a
    /// value that the standard does not permit, or if the frame uses more data
    /// than it can have.
    pub fn read(header: Header, frame: &[u8]) -> Option<Self> {
        let start = header.side_start();
        let mut reader = Bits {
            data: frame.get(start..start + header.side_size())?,
            position: 0,
        };
        let channels = header.channels();
        let mpeg1 = header.version() == Version::Mpeg1;
        let begin = reader.take(if mpeg1 { 9 } else { 8 });
        // The private bits, and the scale factor selection of MPEG-1.
        reader.position += match (mpeg1, channels) {
            (true, 1) => 5 + 4,
            (true, _) => 3 + 8,
            (false, 1) => 1,
            (false, _) => 2,
        };
        let parts = channels * if mpeg1 { 2 } else { 1 };
        let mut bits = 0;
        for _ in 0..parts {
            let next = reader.position + if mpeg1 { 59 } else { 63 };
            bits += reader.take(12);
            let big_values = reader.take(9);
            // The gain and the scale factor compression.
            reader.position += if mpeg1 { 8 + 4 } else { 8 + 9 };
            let window_switching = reader.take(1) == 1;
            let block_type = reader.take(2);
            if big_values > 288 || (window_switching && block_type == 0) {
                return None;
            }
            reader.position = next;
        }
        let body = frame.len() - start - header.side_size();
        let unused = (begin + body).checked_sub(bits.div_ceil(8))?;
        Some(Self { begin, unused })
    }
}

struct Bits<'a> {
    data: &'a [u8],
    position: usize,
}

impl Bits<'_> {
    fn take(&mut self, count: usize) -> usize {
        (0..count).fold(0, |value, _| {
            let bit = self.data[self.position / 8] >> (7 - self.position % 8) & 1;
            self.position += 1;
            value << 1 | usize::from(bit)
        })
    }
}

/// Compares the checksum of a full frame with its data. Gives `None` if the
/// frame has no checksum. The checksum is only for the last two bytes of the
/// header and the side information, not for the audio data.
pub fn checksum(header: Header, frame: &[u8]) -> Option<bool> {
    if !header.has_checksum() {
        return None;
    }
    let start = header.side_start();
    let side = frame.get(start..start + header.side_size())?;
    let calculated = frame[2..HEADER]
        .iter()
        .chain(side)
        .fold(0xffff_u16, |sum, byte| {
            (0..8).fold(sum ^ u16::from(*byte) << 8, |sum, _| {
                sum << 1 ^ if sum & 0x8000 != 0 { 0x8005 } else { 0 }
            })
        });
    Some(frame[HEADER..start] == calculated.to_be_bytes())
}

#[cfg(test)]
mod tests {
    use super::{Emphasis, Header, Mode, Version};

    #[test]
    fn reads_a_header() {
        let header = Header::read(&[0xff, 0xfb, 0x92, 0x64]).unwrap();
        assert_eq!(header.version(), Version::Mpeg1);
        assert_eq!(header.sample_rate(), 44_100);
        assert_eq!(header.bit_rate(), Some(128));
        assert_eq!(header.size(None), Some(418));
        assert_eq!(header.samples(), 1152);
        assert!(!header.has_checksum());
        assert!(header.original() && !header.copyright());
        assert_eq!(header.emphasis(), Emphasis::None);
        let (mid_side, intensity) = (true, false);
        assert_eq!(
            header.mode(),
            Mode::Joint {
                mid_side,
                intensity
            }
        );
    }

    #[test]
    fn calculates_the_sizes_of_the_lower_rates() {
        // MPEG-2, 24 kHz, 64 kbit/s, and MPEG-2.5, 11.025 kHz, 32 kbit/s.
        for (bytes, rate, size) in [
            ([0xff, 0xf3, 0x84, 0xc4], 24_000, 192),
            ([0xff, 0xe3, 0x40, 0xc4], 11_025, 208),
        ] {
            let header = Header::read(&bytes).unwrap();
            assert_eq!(header.sample_rate(), rate);
            assert_eq!(header.size(None), Some(size));
            assert_eq!((header.samples(), header.channels()), (576, 1));
        }
    }

    #[test]
    fn refuses_incorrect_headers() {
        for bytes in [
            [0xff, 0x1b, 0x92, 0x64], // No sync word
            [0xff, 0xeb, 0x92, 0x64], // Reserved version
            [0xff, 0xfd, 0x92, 0x64], // Layer II
            [0xff, 0xfb, 0xf2, 0x64], // Reserved bit rate
            [0xff, 0xfb, 0x9e, 0x64], // Reserved sample rate
        ] {
            assert_eq!(Header::read(&bytes), None);
        }
        assert_eq!(Header::read(&[0xff, 0xfb, 0x92]), None);
    }
}
