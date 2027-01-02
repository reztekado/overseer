// SPDX-License-Identifier: AGPL-3.0-only

//! The RDS signal of an encoder, from the standard IEC 62106-1.

use std::f64::consts::{PI, TAU};

use crate::radio::Turn;

/// The number of bits before and after a symbol that its pulse reaches.
const REACH: usize = 8;
/// The steps of the pulse table in one bit.
const STEPS: usize = 2048;

/// The values that the encoder adds to the checkwords of the blocks 1, 2, 3
/// (version A), 3 (version B) and 4.
const OFFSETS: [u32; 5] = [0x0FC, 0x198, 0x168, 0x350, 0x1B4];

/// The RDS signal of a station.
#[derive(Clone, Debug, PartialEq)]
pub struct Rds {
    /// The peak deviation in Hz, for a message that contains only zeros. This
    /// is how the standard specifies the level. Other messages have peaks that
    /// are not more than 2 % higher.
    pub deviation_hz: f64,
    /// The frequency of the suppressed subcarrier in Hz. It is usually 57 000.
    pub subcarrier_hz: f64,
    /// The number of periods of the subcarrier in one bit: 48 for 57 kHz, and
    /// more for the upper subcarriers of RDS2. Refer to [`Rds::upper`].
    pub periods: f64,
    /// The symbols are late by this part of a bit.
    pub delay: f64,
    /// The phase of the subcarrier at the start, in degrees. A pilot of
    /// [`Tone`](crate::radio::Tone) has the phase 0.
    pub phase_degrees: f64,
    /// The message. The encoder repeats it. Refer to [`bits`].
    pub bits: Vec<bool>,
}

impl Rds {
    /// A data stream of RDS2, with the number 1, 2 or 3. It has the bit rate of a
    /// stream at 57 kHz, and its own subcarrier and delay.
    ///
    /// # Panics
    ///
    /// If there is no stream with this number.
    #[must_use]
    pub fn upper(stream: usize, deviation_hz: f64, bits: Vec<bool>) -> Self {
        assert!((1..=3).contains(&stream), "the stream does not exist");
        let subcarrier_hz = [66.5e3, 71.25e3, 76e3][stream - 1];
        Self {
            deviation_hz,
            subcarrier_hz,
            periods: subcarrier_hz / 1187.5,
            delay: [0.5, 0.25, 0.75][stream - 1],
            phase_degrees: 0.0,
            bits,
        }
    }
}

/// The bits of some groups of the types A and B: for each block, 16 bits of data
/// and the checkword.
#[must_use]
pub fn bits(groups: &[[u16; 4]]) -> Vec<bool> {
    encode(groups, |group| group[1] & 0x0800 != 0)
}

/// The bits of some groups of the type C, for the upper streams of RDS2. The block
/// 2 contains only data, and does not change the offset of the block 3.
#[must_use]
pub fn bits_type_c(groups: &[[u16; 4]]) -> Vec<bool> {
    encode(groups, |_| false)
}

fn encode(groups: &[[u16; 4]], is_version_b: fn(&[u16; 4]) -> bool) -> Vec<bool> {
    let mut bits = Vec::new();
    for group in groups {
        let version_b = is_version_b(group);
        let offsets = [0, 1, if version_b { 3 } else { 2 }, 4].map(|n: usize| OFFSETS[n]);
        for (data, offset) in group.iter().zip(offsets) {
            let word = u32::from(*data) << 10 | (checkword(*data) ^ offset);
            bits.extend((0..26).rev().map(|n| word >> n & 1 == 1));
        }
    }
    bits
}

/// The check bits without the offset: the remainder of the division by
/// x^10 + x^8 + x^7 + x^5 + x^4 + x^3 + 1. This is a shift register, as in the
/// encoder of the standard.
fn checkword(data: u16) -> u32 {
    let mut register = 0;
    for n in (0..16).rev() {
        let feedback = register >> 9 & 1 ^ u32::from(data >> n & 1);
        register = register << 1 & 0x3FF;
        if feedback == 1 {
            register ^= 0x1B9;
        }
    }
    register
}

/// Calculates the samples of [`Rds`].
#[derive(Clone, Debug)]
pub struct RdsSamples {
    amplitude: f64,
    subcarrier: Turn,
    clock: Turn,
    bits: Vec<bool>,
    next_bit: usize,
    /// The signs of the symbols near this time, from old to new.
    symbols: [f64; 2 * REACH],
    /// The shape of one symbol in steps, from `-REACH` to `REACH` bits.
    pulse: Vec<f64>,
}

impl RdsSamples {
    /// Starts the signal for a sample rate in Hz.
    ///
    /// # Panics
    ///
    /// If the message has no bits.
    #[must_use]
    pub fn new(rds: &Rds, sample_rate: f64) -> Self {
        assert!(!rds.bits.is_empty(), "the message is empty");
        // The amplitude of the sine for a message of zeros.
        let sine = 4.0 * (PI / 4.0).cos();
        let mut samples = Self {
            amplitude: rds.deviation_hz / sine,
            subcarrier: Turn::with_phase(
                rds.subcarrier_hz / sample_rate,
                rds.phase_degrees / 360.0,
            ),
            clock: Turn::with_phase(rds.subcarrier_hz / rds.periods / sample_rate, -rds.delay),
            bits: rds.bits.clone(),
            next_bit: 0,
            symbols: [1.0; 2 * REACH],
            pulse: (0..=2 * REACH * STEPS + 1)
                .map(|n| n as f64 / STEPS as f64 - REACH as f64)
                .map(|t| impulse(t) - impulse(t - 0.5))
                .collect(),
        };
        for _ in 0..2 * REACH {
            samples.add_symbol();
        }
        samples
    }

    /// The next bit changes the symbol if it is 1 (differential coding).
    fn add_symbol(&mut self) {
        let last = self.symbols[2 * REACH - 1];
        self.symbols.rotate_left(1);
        let bit = self.bits[self.next_bit];
        self.symbols[2 * REACH - 1] = if bit { -last } else { last };
        self.next_bit = (self.next_bit + 1) % self.bits.len();
    }

    /// The deviation in Hz at the next sample.
    pub fn next_sample(&mut self) -> f64 {
        let before = self.clock.turns();
        let position = before * STEPS as f64;
        let (step, part) = (position as usize, position.fract());
        // The newest symbol has its centre one bit before the end of its table.
        let sum: f64 = (0..2 * REACH)
            .map(|n| {
                let at = (2 * REACH - 1 - n) * STEPS + step;
                let value = self.pulse[at] + part * (self.pulse[at + 1] - self.pulse[at]);
                self.symbols[n] * value
            })
            .sum();
        self.clock.advance();
        if self.clock.turns() < before {
            self.add_symbol();
        }
        let phase = TAU * self.subcarrier.turns();
        self.subcarrier.advance();
        self.amplitude * sum * phase.cos()
    }
}

/// An impulse after the filter cos(pi f / 4), which stops at f = 2. The time is
/// in bits. This is the exact integral.
fn impulse(t: f64) -> f64 {
    // The integral of cos(a f) cos(b f) from -2 to 2.
    let (a, b) = (PI / 4.0, TAU * t);
    let part = |x: f64| {
        if x.abs() < 1e-9 {
            2.0
        } else {
            (2.0 * x).sin() / x
        }
    };
    part(a - b) + part(a + b)
}

#[cfg(test)]
mod tests {
    use super::{Rds, RdsSamples, bits, checkword};

    #[test]
    fn the_checkwords_are_those_of_the_standard() {
        assert_eq!(checkword(0x0001), 0b01_1011_1001);
        assert_eq!(checkword(0xFFFF), 0b00_1100_1101);
        // Block 2 has the offset B.
        let bits = bits(&[[0, 0xFFFF, 0, 0]]);
        let sent = bits[42..52].iter().fold(0, |x, &b| x << 1 | u32::from(b));
        assert_eq!(sent, 0b01_0101_0101);
    }

    #[test]
    fn the_level_is_that_of_a_message_of_zeros() {
        for (message, limits) in [
            (vec![false], 1999.0..2000.5),
            (bits(&[[0x1234, 0x5678, 0x9ABC, 0xDEF0]]), 1950.0..2042.0),
        ] {
            let rds = Rds {
                deviation_hz: 2000.0,
                subcarrier_hz: 57e3,
                periods: 48.0,
                delay: 0.0,
                phase_degrees: 0.0,
                bits: message,
            };
            let mut samples = RdsSamples::new(&rds, 2.4e6);
            let peak = (0..2_400_000)
                .map(|_| samples.next_sample().abs())
                .fold(0.0, f64::max);
            assert!(limits.contains(&peak), "{peak}");
        }
    }
}
