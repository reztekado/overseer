// SPDX-License-Identifier: AGPL-3.0-only

//! A block of samples.

use crate::{Encoding, Error};

/// The samples of one block, exactly as the device supplied them.
///
/// Make one block with [`Block::default`] and use it for all the calls of
/// [`crate::InputStream::read`]. Its memory is then used again.
#[derive(Clone, Debug)]
pub struct Block {
    pub(crate) encoding: Encoding,
    pub(crate) channels: u16,
    pub(crate) first_frame: u64,
    pub(crate) time_ns: Option<u64>,
    pub(crate) words: Vec<u32>,
}

impl Default for Block {
    fn default() -> Self {
        Self {
            encoding: Encoding::F32,
            channels: 1,
            first_frame: 0,
            time_ns: None,
            words: Vec::new(),
        }
    }
}

impl Block {
    /// The sample format.
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// The number of channels.
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// The number of frames. A frame contains one sample of each channel.
    pub fn frames(&self) -> usize {
        self.words.len() / usize::from(self.channels)
    }

    /// The position of the first frame. The stream starts at 0, and lost frames
    /// also count.
    pub fn first_frame(&self) -> u64 {
        self.first_frame
    }

    /// The time of the first frame in nanoseconds, if the sound system gives
    /// it. Only the difference between two times has a meaning.
    pub fn time_ns(&self) -> Option<u64> {
        self.time_ns
    }

    /// The samples of all the channels, frame after frame. An integer sample is
    /// an `i32` with the same bits. A floating point sample is an `f32` with the
    /// same bits.
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// Adds the samples of one channel to the end of `out`. The first channel
    /// is 0. The conversion is always exact.
    pub fn channel_f64(&self, channel: u16, out: &mut Vec<f64>) -> Result<(), Error> {
        let words = self.channel(channel)?;
        match self.encoding {
            Encoding::I16 => out.extend(words.map(|word| Encoding::I16.to_f64(word))),
            Encoding::I24 => out.extend(words.map(|word| Encoding::I24.to_f64(word))),
            Encoding::I32 => out.extend(words.map(|word| Encoding::I32.to_f64(word))),
            Encoding::F32 => out.extend(words.map(|word| Encoding::F32.to_f64(word))),
        }
        Ok(())
    }

    /// Adds the samples of one channel to the end of `out`. The first channel
    /// is 0.
    ///
    /// The conversion is exact. For 32-bit integers it cannot be exact, so the
    /// result is an error. Use [`Block::channel_f64`] for these.
    pub fn channel_f32(&self, channel: u16, out: &mut Vec<f32>) -> Result<(), Error> {
        let words = self.channel(channel)?;
        // An `f32` has 24 bits of precision, and the scale is a power of 2.
        // Thus the two integer conversions do not round.
        match self.encoding {
            Encoding::I16 => out.extend(words.map(|word| word.cast_signed() as f32 / 32_768.0)),
            Encoding::I24 => out.extend(words.map(|word| word.cast_signed() as f32 / 8_388_608.0)),
            Encoding::F32 => out.extend(words.map(f32::from_bits)),
            Encoding::I32 => return Err(Error::NotExact(self.encoding)),
        }
        Ok(())
    }

    fn channel(&self, channel: u16) -> Result<impl Iterator<Item = u32>, Error> {
        if channel >= self.channels {
            return Err(Error::Channels {
                requested: channel.saturating_add(1),
                available: self.channels,
            });
        }
        let step = usize::from(self.channels);
        Ok(self
            .words
            .iter()
            .skip(usize::from(channel))
            .step_by(step)
            .copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(encoding: Encoding, channels: u16, words: Vec<u32>) -> Block {
        Block {
            encoding,
            channels,
            words,
            ..Block::default()
        }
    }

    #[test]
    fn both_conversions_are_exact_for_all_16_bit_values() {
        let words = (i16::MIN..=i16::MAX).map(|value| i32::from(value).cast_unsigned());
        check_exact(Encoding::I16, words.collect());
    }

    #[test]
    fn both_conversions_are_exact_for_24_bit_values() {
        // Each 61st value, and all the values near the limits and near zero.
        let limit = 1 << 23;
        let values = (-limit..limit)
            .step_by(61)
            .chain(-limit..-limit + 300)
            .chain(limit - 300..limit)
            .chain(-300..300);
        check_exact(Encoding::I24, values.map(i32::cast_unsigned).collect());
    }

    /// The reference is the division in 64-bit floating point.
    fn check_exact(encoding: Encoding, words: Vec<u32>) {
        let block = block(encoding, 1, words);
        let (mut short, mut long) = (Vec::new(), Vec::new());
        block.channel_f32(0, &mut short).unwrap();
        block.channel_f64(0, &mut long).unwrap();
        assert_eq!(short.len(), block.words().len());
        assert_eq!(long.len(), block.words().len());
        let full_scale = 2_f64.powi(encoding.integer_bits().unwrap() as i32 - 1);
        for ((word, short), long) in block.words().iter().zip(short).zip(long) {
            assert_eq!(long * full_scale, f64::from(word.cast_signed()));
            assert_eq!(f64::from(short), long);
        }
    }

    #[test]
    fn separates_the_channels() {
        let block = block(Encoding::I16, 3, vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(block.frames(), 2);
        let mut out = Vec::new();
        block.channel_f32(1, &mut out).unwrap();
        assert_eq!(out, [2.0 / 32_768.0, 5.0 / 32_768.0]);
        assert_eq!(
            block.channel_f32(3, &mut out),
            Err(Error::Channels {
                requested: 4,
                available: 3
            })
        );
    }

    #[test]
    fn refuses_a_conversion_that_is_not_exact() {
        let block = block(Encoding::I32, 1, vec![0x7fff_ffff]);
        let mut short = Vec::new();
        assert_eq!(
            block.channel_f32(0, &mut short),
            Err(Error::NotExact(Encoding::I32))
        );
        let mut long = Vec::new();
        block.channel_f64(0, &mut long).unwrap();
        assert_eq!(long, [2_147_483_647.0 / 2_147_483_648.0]);
    }
}
