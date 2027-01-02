// SPDX-License-Identifier: AGPL-3.0-only

//! The FM tuner: it changes the samples of a receiver into the MPX signal of
//! one station.
//!
//! It connects the first stage ([`overseer_dsp::decimate`]) to the
//! [demodulator](crate::demodulator). It adds no filter for the audio and no
//! de-emphasis, because the measurements need the original signal.

use std::fmt;

use overseer_dsp::decimate::{DIVISOR, Decimator, Position};

use crate::demodulator::Demodulator;

/// The largest distance in Hz between the station and the position that the
/// first stage selects. It is sufficient for a crystal error of 100 ppm, and the
/// full FM channel stays in the filter.
const LARGEST_OFFSET_HZ: f64 = 20e3;

/// The tuner for one station. Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Tuner {
    stage: Decimator,
    demodulator: Demodulator,
    sample_rate: f64,
    offset_hz: f64,
    station: Vec<[i32; 2]>,
}

impl Tuner {
    /// Makes the tuner.
    ///
    /// - `station_hz` is the nominal frequency of the station.
    /// - `centre_hz` and `sample_rate` are the real values of the receiver. If
    ///   the crystal error is known, use the corrected values.
    /// - `response` is the amplitude of the filter in the receiver, for a
    ///   distance in Hz from the centre. Use `|_| 1.0` for no correction.
    ///
    /// # Errors
    ///
    /// If the station is not at one quarter of the sample rate from the centre.
    pub fn new(
        station_hz: f64,
        centre_hz: f64,
        sample_rate: f64,
        response: impl Fn(f64) -> f64,
    ) -> Result<Self, WrongPosition> {
        let distance_hz = station_hz - centre_hz;
        let wanted_hz = sample_rate / 4.0;
        let offset_hz = distance_hz.abs() - wanted_hz;
        if offset_hz.is_nan() || offset_hz.abs() > LARGEST_OFFSET_HZ {
            return Err(WrongPosition {
                distance_hz,
                wanted_hz,
            });
        }
        let position = if distance_hz < 0.0 {
            Position::Below
        } else {
            Position::Above
        };
        let rate = sample_rate / DIVISOR as f64;
        Ok(Self {
            stage: Decimator::new(position, |f| response(f * sample_rate)),
            demodulator: Demodulator::new(rate),
            sample_rate: rate,
            offset_hz: offset_hz * distance_hz.signum(),
            station: Vec::new(),
        })
    }

    /// The sample rate of the MPX signal in Hz.
    #[must_use]
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// Discards the stored samples. Call this before the first block after a
    /// gap, with the number of the first receiver sample in the block.
    pub fn restart(&mut self, first_sample: u64) {
        self.stage.restart(first_sample);
        self.demodulator.restart(self.stage.next_output());
    }

    /// The number of the next output sample.
    ///
    /// The output sample `n` has the time of the receiver sample `5 n + 79.5`.
    #[must_use]
    pub fn next_output(&self) -> u64 {
        self.demodulator.next_output()
    }

    /// Adds samples with 8 bits, I and Q in turn, and writes the MPX signal at
    /// the end of `output`.
    ///
    /// The values are in Hz, compared with the nominal frequency of the station.
    /// Thus the mean is the frequency error of the carrier, and the difference
    /// from the mean is the deviation.
    ///
    /// # Panics
    ///
    /// If `bytes` contains only a part of a sample.
    pub fn process(&mut self, bytes: &[u8], output: &mut Vec<f64>) {
        self.station.clear();
        self.stage.process(bytes, &mut self.station);
        let start = output.len();
        self.demodulator.process(&self.station, output);
        for hz in &mut output[start..] {
            *hz -= self.offset_hz;
        }
    }

    /// The I and Q samples of the station that the last call of
    /// [`process`](Self::process) calculated. Use them for the level of the
    /// station. Multiply them by [`scale`](Self::scale).
    #[must_use]
    pub fn station(&self) -> &[[i32; 2]] {
        &self.station
    }

    /// Multiply the samples of [`station`](Self::station) by this number. A
    /// carrier that just reaches the limits of the converter then has the
    /// amplitude 1.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.stage.scale()
    }
}

/// The station is not at the position that the tuner needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WrongPosition {
    /// The distance between the station and the centre, in Hz.
    pub distance_hz: f64,
    /// The necessary distance in Hz, below or above the centre.
    pub wanted_hz: f64,
}

impl fmt::Display for WrongPosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the station is {:.0} Hz from the centre of the receiver, but it must be {:.0} Hz below or above it",
            self.distance_hz, self.wanted_hz
        )
    }
}

impl std::error::Error for WrongPosition {}
