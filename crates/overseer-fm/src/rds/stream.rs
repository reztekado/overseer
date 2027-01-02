// SPDX-License-Identifier: AGPL-3.0-only

//! One data stream: from the MPX signal to the groups and the level. The stream 0
//! is that of 57 kHz. RDS2 adds the streams 1 to 3.

use std::collections::VecDeque;
use std::f64::consts::TAU;

use super::blocks::{Block, Group, Synchronizer};
use super::carrier::{Aligned, Carrier};
use super::front::Front;
pub(crate) use super::front::{DIVISOR, LENGTH, SUBCARRIERS_HZ};
use super::timing::{Symbol, Timing};

const SAMPLE_RATE: f64 = 480e3;

/// The signal is divided into sections of this length: 10 ms for 480 kS/s.
pub(crate) const SECTION: usize = 4800;

/// The symbols in one second.
const SYMBOLS: usize = 1188;

/// A symbol with less than this part of the mean level is weak.
const WEAK: f64 = 0.5;

/// The number of groups for the comparison of two streams.
const COMPARED: usize = 12;

/// The error of the level, as a part of the level. Without noise, it is less than
/// 0.1 % for the pulse shape of the standard. But encoders can have a different
/// shape: for one real station, the level was 0.9 % too low.
const LEVEL_ERROR: f64 = 0.02;

/// The values of the last second. Refer to [`Measurement`](super::Measurement).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Values {
    pub deviation_hz: f64,
    pub deviation_uncertainty_hz: f64,
    pub frequency_hz: f64,
    pub signal_to_noise_db: f64,
    /// The mean time of the symbols.
    pub middle: f64,
}

/// Refer to the description of the module.
#[derive(Clone, Debug)]
pub(crate) struct Stream {
    subcarrier_hz: f64,
    front: Front,
    timing: Timing,
    carrier: Carrier,
    timed: Vec<Symbol>,
    aligned: Vec<Aligned>,
    /// The symbols of the last second.
    pub symbols: VecDeque<Aligned>,
    /// The mean level of the last symbols.
    level: f64,
    pub blocks: Synchronizer,
    /// The correct data of the block 1 in the last groups.
    first_blocks: VecDeque<u16>,
}

impl Stream {
    /// `number` is from 0 to 3.
    pub fn new(number: usize) -> Self {
        Self {
            subcarrier_hz: SUBCARRIERS_HZ[number],
            front: Front::new(number),
            timing: Timing::new(),
            carrier: Carrier::new(),
            timed: Vec::new(),
            aligned: Vec::new(),
            symbols: VecDeque::with_capacity(SYMBOLS + 1),
            level: 0.0,
            blocks: if number == 0 {
                Synchronizer::new()
            } else {
                Synchronizer::type_c()
            },
            first_blocks: VecDeque::with_capacity(COMPARED),
        }
    }

    /// Discards the stored signal, but not the counts.
    pub fn restart(&mut self) {
        self.front.restart();
        self.timing.restart();
        self.carrier.restart();
        self.symbols.clear();
        self.level = 0.0;
        self.blocks.restart();
        self.first_blocks.clear();
    }

    /// If the signal contains the blocks of the standard.
    pub fn is_rds(&self) -> bool {
        self.blocks.error_rate().is_some_and(|rate| rate < 0.9)
    }

    /// If this stream is a copy of `other`, the stream 0. All the groups there start
    /// with the programme identification. In RDS2, the block 1 starts with the type
    /// of the group.
    pub fn has_the_data_of(&self, other: &Self) -> bool {
        other.first_blocks.back().is_some_and(|first| {
            let same = self.first_blocks.iter().filter(|x| *x == first).count();
            2 * same > self.first_blocks.len()
        })
    }

    /// Adds a section. `samples` has [`LENGTH`] more samples than that, which are
    /// the start of the next section.
    pub fn section(&mut self, samples: &[f64], mut output: impl FnMut(Group)) {
        for start in (0..SECTION).step_by(DIVISOR) {
            let sample = self.front.next(&samples[start..][..LENGTH]);
            self.timing.add(sample, &mut self.timed);
        }
        for symbol in self.timed.drain(..) {
            self.carrier.add(symbol, &mut self.aligned);
        }
        for symbol in self.aligned.drain(..) {
            let level = symbol.level.abs();
            self.level += (level - self.level) / 128.0;
            let last = self.symbols.back().copied();
            if self.symbols.len() == SYMBOLS {
                self.symbols.pop_front();
            }
            self.symbols.push_back(symbol);
            if let Some(last) = last {
                // The encoder changes the symbol for a 1 (differential coding).
                let bit = (symbol.level < 0.0) != (last.level < 0.0);
                if let Some(group) = self.blocks.add(bit, level < WEAK * self.level) {
                    if let Block::Correct(first) = group[0] {
                        if self.first_blocks.len() == COMPARED {
                            self.first_blocks.pop_front();
                        }
                        self.first_blocks.push_back(first);
                    }
                    output(group);
                }
            }
        }
    }

    /// The values of the last second, or `None` without a known position of the
    /// blocks. `sample_rate` is that of the MPX signal.
    pub fn values(&self, sample_rate: f64) -> Option<Values> {
        if !self.blocks.is_synchronized() || self.symbols.len() < SYMBOLS {
            return None;
        }
        let count = SYMBOLS as f64;
        let mean = |f: &dyn Fn(&Aligned) -> f64| self.symbols.iter().map(f).sum::<f64>() / count;
        // The noise at a right angle to the carrier has the same power as the noise
        // in the level. The difference is the level without noise. A mean of the
        // magnitudes would be too high for a weak signal.
        let noise_power = mean(&|x| x.noise * x.noise);
        let level = (mean(&|x| x.level * x.level) - noise_power).max(0.0).sqrt();
        let noise = noise_power.sqrt();
        let magnitude = mean(&|x| x.level.abs());
        let spread = (mean(&|x| x.level * x.level) - magnitude * magnitude)
            .max(0.0)
            .sqrt();
        if level == 0.0 {
            return None;
        }

        // The line through the phases gives the frequency.
        let middle = mean(&|x| x.time);
        let phase = mean(&|x| x.phase);
        let slope =
            mean(&|x| (x.time - middle) * (x.phase - phase)) / mean(&|x| (x.time - middle).powi(2));
        let factor = sample_rate / SAMPLE_RATE;
        let rate = SAMPLE_RATE / DIVISOR as f64;
        Some(Values {
            deviation_hz: level,
            deviation_uncertainty_hz: LEVEL_ERROR * level + 2.0 * spread / count.sqrt(),
            frequency_hz: (self.subcarrier_hz + slope * rate / TAU) * factor,
            signal_to_noise_db: 20.0 * (level / noise).log10(),
            middle,
        })
    }
}
