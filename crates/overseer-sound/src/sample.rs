// SPDX-License-Identifier: AGPL-3.0-only

//! The sample formats, and the exact conversion between them.
//!
//! The library keeps each sample as one 32-bit word: the integer that the
//! device supplied, or the bits of the floating point number. This is the same
//! for all devices, and it loses no information.

use std::fmt;

/// The values that a sample can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    /// Integer with 16 bits.
    I16,
    /// Integer with 24 bits.
    I24,
    /// Integer with 32 bits.
    I32,
    /// Floating point with 32 bits. Full scale is 1.0.
    F32,
}

impl Encoding {
    /// The number of bits of an integer format.
    pub fn integer_bits(self) -> Option<u32> {
        match self {
            Self::I16 => Some(16),
            Self::I24 => Some(24),
            Self::I32 => Some(32),
            Self::F32 => None,
        }
    }

    /// The number of bits of the resolution. For floating point, it is 24.
    pub fn resolution_bits(self) -> u32 {
        self.integer_bits().unwrap_or(24)
    }

    /// Converts a word to 64-bit floating point. The result is always exact.
    ///
    /// The lowest integer gives -1.0. The highest integer is one step below 1.0.
    pub fn to_f64(self, word: u32) -> f64 {
        match self {
            Self::I16 => f64::from(word.cast_signed()) / 32_768.0,
            Self::I24 => f64::from(word.cast_signed()) / 8_388_608.0,
            Self::I32 => f64::from(word.cast_signed()) / 2_147_483_648.0,
            Self::F32 => f64::from(f32::from_bits(word)),
        }
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::I16 => "16-bit integer",
            Self::I24 => "24-bit integer",
            Self::I32 => "32-bit integer",
            Self::F32 => "32-bit floating point",
        })
    }
}

/// The bytes of a sample in the memory of the device. The lowest byte is first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    /// 16 bits in 2 bytes.
    I16,
    /// 24 bits in 3 bytes.
    I24,
    /// 24 bits in the low part of 4 bytes. The high byte has no meaning.
    I24Low,
    /// 24 bits in the high part of 4 bytes. The low byte has no meaning.
    I24High,
    /// 32 bits in 4 bytes.
    I32,
    /// Floating point in 4 bytes.
    F32,
}

impl Layout {
    /// The number of bytes of one sample.
    pub fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I24Low | Self::I24High | Self::I32 | Self::F32 => 4,
        }
    }

    /// The values that a sample in this layout can have.
    pub fn encoding(self) -> Encoding {
        match self {
            Self::I16 => Encoding::I16,
            Self::I24 | Self::I24Low | Self::I24High => Encoding::I24,
            Self::I32 => Encoding::I32,
            Self::F32 => Encoding::F32,
        }
    }

    /// Gives each sample to `store` as a word, in the same sequence.
    ///
    /// The layout is selected one time for the full slice, so that the compiler
    /// can make a fast loop for each layout.
    pub(crate) fn decode(self, bytes: &[u8], store: impl FnMut(u32)) {
        match self {
            Self::I16 => each(bytes, store, |b: [u8; 2]| i32::from(i16::from_le_bytes(b))),
            Self::I24 => each(bytes, store, |[a, b, c]| {
                i32::from_le_bytes([0, a, b, c]) >> 8
            }),
            Self::I24Low => each(bytes, store, |b: [u8; 4]| (i32::from_le_bytes(b) << 8) >> 8),
            Self::I24High => each(bytes, store, |b: [u8; 4]| i32::from_le_bytes(b) >> 8),
            Self::I32 | Self::F32 => each(bytes, store, i32::from_le_bytes),
        }
    }
}

fn each<const N: usize>(bytes: &[u8], mut store: impl FnMut(u32), value: impl Fn([u8; N]) -> i32) {
    for sample in bytes.as_chunks::<N>().0 {
        store(value(*sample).cast_unsigned());
    }
}

/// Finds how many bits the source really uses.
///
/// For example, a source with 16 bits in a 24-bit format always has 8 empty
/// low bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BitUse {
    /// The used bits, as in an integer with 32 bits.
    all: u32,
}

impl BitUse {
    /// Includes the samples of a block, or of a part of it.
    pub fn add(&mut self, encoding: Encoding, words: &[u32]) {
        let shift = match encoding {
            Encoding::I16 => 16,
            Encoding::I24 => 8,
            Encoding::I32 => 0,
            Encoding::F32 => {
                let bits = |word: &u32| {
                    // The multiplication by a power of 2 is exact. If the number
                    // is not an integer now, the source has more than 32 bits.
                    let value = f64::from(f32::from_bits(*word)) * 2_147_483_648.0;
                    let integer = value as i64;
                    integer as u32 | u32::from(integer as f64 != value)
                };
                self.all = words.iter().fold(self.all, |all, word| all | bits(word));
                return;
            }
        };
        let used = words.iter().fold(0, |all, word| all | word);
        self.all |= used << shift;
    }

    /// The number of used bits, or `None` if all the samples are zero. The
    /// highest result is 32.
    pub fn used_bits(self) -> Option<u32> {
        (self.all != 0).then(|| 32 - self.all.trailing_zeros())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAYOUTS: [Layout; 6] = [
        Layout::I16,
        Layout::I24,
        Layout::I24Low,
        Layout::I24High,
        Layout::I32,
        Layout::F32,
    ];

    /// The reference version: slow and simple, with 64-bit arithmetic only.
    fn reference(layout: Layout, sample: &[u8]) -> f64 {
        let used = match layout {
            Layout::I24Low => &sample[..3],
            Layout::I24High => &sample[1..],
            _ => sample,
        };
        let mut unsigned = 0_i64;
        for byte in used.iter().rev() {
            unsigned = unsigned * 256 + i64::from(*byte);
        }
        if layout == Layout::F32 {
            return f64::from(f32::from_bits(u32::try_from(unsigned).unwrap()));
        }
        let full_scale = 1_i64 << (8 * used.len() - 1);
        let signed = if unsigned >= full_scale {
            unsigned - 2 * full_scale
        } else {
            unsigned
        };
        signed as f64 / full_scale as f64
    }

    #[test]
    fn decodes_as_the_reference_version() {
        // All the byte values, and the limits of each format.
        let mut data: Vec<u8> = Vec::new();
        for step in [1_u32, 7, 13, 101, 255] {
            data.extend((0..3 * 256_u32).map(|n| (n * step % 256) as u8));
        }
        for limit in [[0; 4], [0xff; 4], [0, 0, 0, 0x80], [0xff, 0xff, 0xff, 0x7f]] {
            data.extend([0; 8]);
            data.extend(limit);
        }
        for layout in LAYOUTS {
            // Different start positions give more combinations of bytes.
            for start in 0..layout.bytes() {
                let bytes = &data[start..];
                let mut words = Vec::new();
                layout.decode(bytes, |word| words.push(word));
                let samples = bytes.chunks_exact(layout.bytes());
                assert_eq!(words.len(), samples.len());
                for (word, sample) in words.iter().zip(samples) {
                    let value = layout.encoding().to_f64(*word);
                    let expected = reference(layout, sample);
                    assert!(
                        value == expected || (value.is_nan() && expected.is_nan()),
                        "{layout:?} {sample:?}: {value} and {expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn full_scale_is_correct() {
        assert_eq!(
            Encoding::I16.to_f64(i32::from(i16::MIN).cast_unsigned()),
            -1.0
        );
        assert_eq!(Encoding::I16.to_f64(32_767), 32_767.0 / 32_768.0);
        assert_eq!(Encoding::I24.to_f64((-8_388_608_i32).cast_unsigned()), -1.0);
        assert_eq!(Encoding::I32.to_f64(i32::MIN.cast_unsigned()), -1.0);
        assert_eq!(Encoding::F32.to_f64(1.0_f32.to_bits()), 1.0);
    }

    #[test]
    fn finds_the_used_bits() {
        let mut bits = BitUse::default();
        assert_eq!(bits.used_bits(), None);
        bits.add(Encoding::I24, &[0x1200, (-0x3400_i32).cast_unsigned()]);
        assert_eq!(bits.used_bits(), Some(15));
        bits.add(Encoding::I24, &[0x100]);
        assert_eq!(bits.used_bits(), Some(16));
        bits.add(Encoding::I24, &[1]);
        assert_eq!(bits.used_bits(), Some(24));
        bits.add(Encoding::I32, &[1]);
        assert_eq!(bits.used_bits(), Some(32));
    }

    #[test]
    fn finds_the_used_bits_of_floating_point() {
        for (value, expected) in [
            (0.0, None),
            (-1.0, Some(1)),
            (-0.75, Some(3)),
            (12_345.0 / 32_768.0, Some(16)),
            (-8_388_607.0 / 8_388_608.0, Some(24)),
            (0.1, Some(28)),
            (1e-12, Some(32)),
        ] {
            let mut bits = BitUse::default();
            bits.add(Encoding::F32, &[f32::to_bits(value)]);
            assert_eq!(bits.used_bits(), expected, "{value}");
        }
    }
}
