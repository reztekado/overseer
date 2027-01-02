// SPDX-License-Identifier: AGPL-3.0-only

//! The RDS receiver: it finds the data of the 57 kHz subcarrier in the MPX signal,
//! and measures its level, frequency and phase.
//!
//! It operates in these stages:
//!
//! 1. `front` moves 57 kHz to the frequency zero and decreases the sample rate.
//! 2. `timing` has the filter of the standard and finds the time of each symbol.
//! 3. `carrier` finds the phase of the suppressed subcarrier.
//! 4. [`blocks`] finds the blocks and the groups, and corrects errors.
//! 5. [`data`] gives the meaning of the groups. Use a [`data::Decoder`] for this.
//!
//! No stage needs the pilot. The pilot is only necessary for the phase between the
//! two signals. The source is the standard IEC 62106-1:2018.

pub mod blocks;
mod carrier;
pub mod data;
pub mod frequencies;
mod front;
mod text;
mod timing;

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use crate::pilot::{Detector, SMALLEST_HZ, fit};
use blocks::{Group, Synchronizer};
use carrier::{Aligned, Carrier};
use front::{DIVISOR, Front, LENGTH};
use timing::{Symbol, Timing};

/// The nominal frequency of the subcarrier and the sample rate, in Hz.
const SUBCARRIER_HZ: f64 = 57e3;
const SAMPLE_RATE: f64 = 480e3;

/// The signal is divided into sections of this length: 10 ms for 480 kS/s.
const SECTION: usize = 4800;
/// The sections in one second.
const SECOND: usize = 100;
/// The pilot vectors of this number of sections stay in the memory. The symbols come
/// up to 0.8 s later than the pilot.
const PILOTS: usize = 250;

/// The symbols in one second.
const SYMBOLS: usize = 1188;

/// A symbol with less than this part of the mean level is weak.
const WEAK: f64 = 0.5;

/// The error of the level, as a part of the level. Without noise, it is less than
/// 0.1 % for the pulse shape of the standard. But encoders can have a different
/// shape: for one real station, the level was 0.9 % too low.
const LEVEL_ERROR: f64 = 0.02;
/// The error of the phase in degrees. It is less than 0.1 in the tests without noise.
/// The rest is a reserve, because there was no comparison with a calibrated
/// instrument.
const PHASE_ERROR: f64 = 0.5;
/// The error of the frequency in the tests, in Hz, without the error of the receiver
/// clock.
pub const FREQUENCY_UNCERTAINTY_HZ: f64 = 0.05;

/// The smallest part of the level that stays if the phase to the pilot is constant.
const LOCKED: f64 = 0.9;

/// The values of the RDS signal in the last second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measurement {
    /// The peak deviation that the RDS signal causes, in Hz, without the noise. As
    /// in the standard, this is the value for a message of zeros. The peaks of a
    /// different message are not more than 2 % higher.
    pub deviation_hz: f64,
    /// The real deviation is in this distance from `deviation_hz`, for a receiver
    /// without errors and with a probability of 95 %.
    pub deviation_uncertainty_hz: f64,
    /// The frequency of the subcarrier in Hz. Its error is that of the sample rate,
    /// and [`FREQUENCY_UNCERTAINTY_HZ`].
    pub frequency_hz: f64,
    /// The ratio of the symbols to the noise in dB. Below approximately 10 dB, the
    /// data has errors.
    pub signal_to_noise_db: f64,
    /// The phase between the subcarrier and the pilot.
    pub phase: PilotPhase,
}

/// The phase between the RDS subcarrier and the third harmonic of the pilot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PilotPhase {
    /// The station has no pilot.
    NoPilot,
    /// The phase is not constant.
    NotLocked,
    /// The phase is constant.
    Locked {
        /// The angle in degrees, from -45 to 135. The standard asks for 0 or 90. The
        /// subcarrier is suppressed, so 180 degrees more is the same phase.
        degrees: f64,
        /// The real angle is in this distance, with a probability of 95 %.
        uncertainty: f64,
    },
}

/// The RDS receiver. Refer to the description of the module. The sample rate must
/// be approximately 480 kS/s.
#[derive(Clone, Debug)]
pub struct Receiver {
    sample_rate: f64,
    /// The MPX signal. It starts at the next section.
    samples: Vec<f64>,
    /// The number of sections since the start.
    sections: usize,
    detector: Detector,
    /// The vectors of the pilot in the last sections.
    pilots: VecDeque<[f64; 2]>,
    weights: Vec<f64>,
    front: Front,
    timing: Timing,
    carrier: Carrier,
    timed: Vec<Symbol>,
    aligned: Vec<Aligned>,
    /// The symbols of the last second.
    symbols: VecDeque<Aligned>,
    /// The mean level of the last symbols.
    level: f64,
    blocks: Synchronizer,
}

impl Receiver {
    /// Makes the receiver. `sample_rate` is that of the tuner, in Hz.
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let weight = |n: usize| (PI * (n as f64 + 0.5) / SECOND as f64).sin().powi(2);
        let sum: f64 = (0..SECOND).map(weight).sum();
        Self {
            sample_rate,
            samples: Vec::with_capacity(SECTION + LENGTH),
            sections: 0,
            detector: Detector::new(SECTION),
            pilots: VecDeque::with_capacity(PILOTS + 1),
            weights: (0..SECOND).map(|n| weight(n) / sum).collect(),
            front: Front::new(),
            timing: Timing::new(),
            carrier: Carrier::new(),
            timed: Vec::new(),
            aligned: Vec::new(),
            symbols: VecDeque::with_capacity(SYMBOLS + 1),
            level: 0.0,
            blocks: Synchronizer::new(),
        }
    }

    /// Discards the stored signal, but not the counts. Call this before the first
    /// block after a gap.
    pub fn restart(&mut self) {
        self.samples.clear();
        self.sections = 0;
        self.pilots.clear();
        self.front.restart();
        self.timing.restart();
        self.carrier.restart();
        self.symbols.clear();
        self.level = 0.0;
        self.blocks.restart();
    }

    /// The position and the errors of the blocks.
    #[must_use]
    pub fn blocks(&self) -> &Synchronizer {
        &self.blocks
    }

    /// If the signal contains RDS. This is also `true` for a signal that is too weak
    /// for most of the data, but noise does not give `true`.
    #[must_use]
    pub fn has_rds(&self) -> bool {
        self.blocks.error_rate().is_some_and(|rate| rate < 0.9)
    }

    /// Starts the counts of the blocks again.
    pub fn reset(&mut self) {
        self.blocks.reset();
    }

    /// Adds the output of the tuner, in Hz. The function gives each group to
    /// `output`, approximately 0.9 s after its time.
    pub fn process(&mut self, mut mpx: &[f64], mut output: impl FnMut(Group)) {
        const FULL: usize = SECTION + LENGTH;
        while !mpx.is_empty() {
            let count = (FULL - self.samples.len()).min(mpx.len());
            self.samples.extend_from_slice(&mpx[..count]);
            mpx = &mpx[count..];
            if self.samples.len() == FULL {
                self.section(&mut output);
                self.samples.copy_within(SECTION.., 0);
                self.samples.truncate(LENGTH);
            }
        }
    }

    fn section(&mut self, output: &mut impl FnMut(Group)) {
        if self.pilots.len() == PILOTS {
            self.pilots.pop_front();
        }
        self.pilots
            .push_back(self.detector.section(&self.samples[..SECTION]));
        self.sections += 1;
        for start in (0..SECTION).step_by(DIVISOR) {
            let sample = self.front.next(&self.samples[start..][..LENGTH]);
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
                    output(group);
                }
            }
        }
    }

    /// The values of the last second. They are `None` if the receiver does not know
    /// the position of the blocks, because without RDS the values have no sense.
    #[must_use]
    pub fn measurement(&self) -> Option<Measurement> {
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
        let factor = self.sample_rate / SAMPLE_RATE;
        let rate = SAMPLE_RATE / DIVISOR as f64;
        Some(Measurement {
            deviation_hz: level,
            deviation_uncertainty_hz: LEVEL_ERROR * level + 2.0 * spread / count.sqrt(),
            frequency_hz: (SUBCARRIER_HZ + slope * rate / TAU) * factor,
            signal_to_noise_db: 20.0 * (level / noise).log10(),
            phase: self.phase(middle, level, noise),
        })
    }

    /// The phase to the pilot. `middle` is the mean time of the symbols.
    fn phase(&self, middle: f64, level: f64, noise: f64) -> PilotPhase {
        // The time in samples of the MPX signal. A section has the time of its
        // middle.
        let time = |symbol: f64| symbol * DIVISOR as f64 + (LENGTH / 2) as f64;
        let sections = |time: f64| (time - (SECTION - 1) as f64 / 2.0) / SECTION as f64;
        // The second of the pilot with the same middle as the symbols.
        let first = self.sections - self.pilots.len();
        let start = (sections(time(middle)) - (SECOND - 1) as f64 / 2.0).round();
        let start = (start.max(0.0) as usize).clamp(first, first.max(self.sections - SECOND));
        let vectors: Vec<[f64; 2]> = self
            .pilots
            .iter()
            .skip(start - first)
            .take(SECOND)
            .copied()
            .collect();
        if vectors.len() < SECOND {
            return PilotPhase::NoPilot;
        }
        let pilot = fit(&vectors, &self.weights);
        if pilot.deviation_hz < SMALLEST_HZ {
            return PilotPhase::NoPilot;
        }
        let (mut re, mut im) = (0.0, 0.0);
        for symbol in &self.symbols {
            let section = sections(time(symbol.time)) - start as f64;
            let angle = symbol.phase - 3.0 * (pilot.phase + pilot.turn * section);
            let (sin, cos) = angle.sin_cos();
            re += symbol.level.abs() * cos;
            im += symbol.level.abs() * sin;
        }
        let count = self.symbols.len() as f64;
        if re.hypot(im) / count < LOCKED * level {
            return PilotPhase::NotLocked;
        }
        let degrees = im.atan2(re).to_degrees();
        let rds = noise / level / count.sqrt();
        PilotPhase::Locked {
            degrees: (degrees + 45.0).rem_euclid(180.0) - 45.0,
            uncertainty: PHASE_ERROR + 2.0 * rds.hypot(3.0 * pilot.phase_noise).to_degrees(),
        }
    }
}
