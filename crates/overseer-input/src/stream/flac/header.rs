// SPDX-License-Identifier: AGPL-3.0-only

//! The header and the checksums of a FLAC frame (RFC 9639, section 9).

/// The largest header, in bytes.
pub const MAX_HEADER: usize = 16;

const fn table(polynomial: u16) -> [u16; 256] {
    let mut table = [0; 256];
    let mut number = 0;
    while number < 256 {
        let mut value = (number as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            value = value << 1 ^ if value >> 15 == 1 { polynomial } else { 0 };
            bit += 1;
        }
        table[number] = value;
        number += 1;
    }
    table
}

/// The polynomial 0x07 with 8 bits, in the upper half of each value.
const HEADER_TABLE: [u16; 256] = table(0x0700);
const FRAME_TABLE: [u16; 256] = table(0x8005);

/// Adds one byte to the checksum of a frame. The checksum of a correct frame,
/// together with its last two bytes, is 0.
pub fn checksum(value: u16, byte: u8) -> u16 {
    value << 8 ^ FRAME_TABLE[usize::from((value >> 8) as u8 ^ byte)]
}

/// The information about the full stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    pub data: [u8; flac_sys::INFO],
}

impl Info {
    fn sample_rate(&self) -> u32 {
        let data = &self.data;
        u32::from(data[10]) << 12 | u32::from(data[11]) << 4 | u32::from(data[12]) >> 4
    }

    fn bits(&self) -> u32 {
        (u32::from(self.data[12] & 1) << 4 | u32::from(self.data[13]) >> 4) + 1
    }

    /// Old encoders use different block sizes without the mark in the header.
    fn variable(&self) -> bool {
        self.data[..2] != self.data[2..4]
    }
}

/// The header of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    /// The size of the header, in bytes.
    pub size: usize,
    /// The number of samples of each channel.
    pub length: u32,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits: u32,
    /// The number of this frame, or the number of its first sample.
    pub number: u64,
    /// The same number for the next frame.
    pub next: u64,
}

impl Header {
    /// Reads a complete header with a correct checksum.
    pub fn read(data: &[u8], info: Option<&Info>) -> Option<Self> {
        let start = data.first_chunk::<4>()?;
        if start[0] != 0xff || start[1] & 0xfe != 0xf8 || start[3] & 1 != 0 {
            return None;
        }
        let mut position = 4;
        let mut next = || {
            position += 1;
            data.get(position - 1).copied().map(u32::from)
        };
        // The number has the same type of code as UTF-8, with up to 7 bytes.
        let first = next()?;
        let more = match (first as u8).leading_ones() {
            0 => 0,
            1 | 8 => return None,
            ones => ones - 1,
        };
        let mask = if more == 0 { 0x7f } else { 0x3f >> more };
        let mut number = u64::from(first & mask);
        for _ in 0..more {
            let byte = next()?;
            if byte & 0xc0 != 0x80 {
                return None;
            }
            number = number << 6 | u64::from(byte & 0x3f);
        }
        let length = match start[2] >> 4 {
            0 => return None,
            1 => 192,
            code @ 2..=5 => 144 << code,
            6 => next()? + 1,
            7 => (next()? << 8 | next()?) + 1,
            code => 1 << code,
        };
        let sample_rate = match start[2] & 15 {
            0 => info?.sample_rate(),
            1 => 88_200,
            2 => 176_400,
            3 => 192_000,
            4 => 8_000,
            5 => 16_000,
            6 => 22_050,
            7 => 24_000,
            8 => 32_000,
            9 => 44_100,
            10 => 48_000,
            11 => 96_000,
            12 => next()? * 1000,
            13 => next()? << 8 | next()?,
            14 => (next()? << 8 | next()?) * 10,
            _ => return None,
        };
        let channels = match start[3] >> 4 {
            code @ 0..=7 => u32::from(code) + 1,
            8..=10 => 2,
            _ => return None,
        };
        let bits = match start[3] >> 1 & 7 {
            0 => info?.bits(),
            1 => 8,
            2 => 12,
            4 => 16,
            5 => 20,
            6 => 24,
            7 => 32,
            _ => return None,
        };
        next()?;
        let sum = data[..position].iter().fold(0, |sum: u16, byte| {
            HEADER_TABLE[usize::from((sum >> 8) as u8 ^ byte)]
        });
        // 0 Hz shows that the stream does not contain audio.
        if sum != 0 || length > 65_535 || sample_rate == 0 {
            return None;
        }
        let variable = start[1] & 1 == 1 || info.is_some_and(Info::variable);
        Some(Self {
            size: position,
            length,
            sample_rate,
            channels,
            bits,
            number,
            next: number + if variable { u64::from(length) } else { 1 },
        })
    }

    /// A frame is not larger than this, also with a very bad encoder. Samples
    /// without compression need half of it.
    pub fn max_frame(&self) -> usize {
        let channel = self.length as usize * (self.bits as usize + 1) / 8 + 64;
        2 * self.channels as usize * channel
    }
}

#[cfg(test)]
mod tests {
    use super::{Header, Info, checksum};

    /// The frame of the test in `flac-sys`.
    const FRAME: [u8; 11] = [
        0xff, 0xf8, 0x1a, 0x08, 0x00, 0x07, 0x00, 0x12, 0x34, 0xfb, 0x0f,
    ];

    #[test]
    fn reads_a_header() {
        let header = Header::read(&FRAME, None).unwrap();
        assert_eq!(
            header,
            Header {
                size: 6,
                length: 192,
                sample_rate: 48_000,
                channels: 1,
                bits: 16,
                number: 0,
                next: 1
            }
        );
        assert_eq!(FRAME.iter().fold(0, |sum, byte| checksum(sum, *byte)), 0);
        assert_eq!(Header::read(&FRAME[..5], None), None);
        for byte in 0..6 {
            let mut damaged = FRAME;
            damaged[byte] ^= 4;
            assert_eq!(Header::read(&damaged, None), None, "byte {byte}");
        }
    }

    /// The first example of RFC 9639, appendix D.
    #[test]
    fn reads_the_example_of_the_standard() {
        let mut data = [0; 34];
        data[..18].copy_from_slice(&[
            0x10, 0, 0x10, 0, 0, 0, 0x0f, 0, 0, 0x0f, 0x0a, 0xc4, 0x42, 0xf0, 0, 0, 0, 1,
        ]);
        let info = Info { data };
        assert_eq!((info.sample_rate(), info.bits()), (44_100, 16));
        let header = Header::read(&[0xff, 0xf8, 0x69, 0x18, 0, 0, 0xbf], Some(&info)).unwrap();
        assert_eq!((header.length, header.channels), (1, 2));
    }
}
