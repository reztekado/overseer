// SPDX-License-Identifier: AGPL-3.0-only

//! The deviation and the frequency of the stereo pilot.

use std::f64::consts::TAU;

use overseer_cpu::Instructions;
use overseer_dsp::sums::dot;

/// The pilot has exactly this number of periods in [`PERIOD`] samples.
const TURNS: usize = 19;
/// This is 1 ms for 480 kS/s.
const PERIOD: usize = 480;

/// The distance in sections between two values that give the frequency. It is
/// 0.1 s, so the largest frequency error is 5 Hz.
const DISTANCE: usize = 10;

/// Below this deviation in Hz, the frequency is not sure. It is 1 % of 75 kHz.
const SMALLEST_HZ: f64 = 750.0;

/// The values of the stereo pilot in the last second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pilot {
    /// The peak deviation that the pilot causes, in Hz. Without a pilot, this
    /// is a small value that comes from the noise.
    pub deviation_hz: f64,
    /// The frequency in Hz, or `None` if the deviation is less than 750 Hz. Its
    /// error is that of the sample rate.
    pub frequency_hz: Option<f64>,
}

/// Compares the signal with a tone of 19 kHz.
#[derive(Clone, Debug)]
pub struct Detector {
    cos: Vec<f64>,
    sin: Vec<f64>,
    instructions: Instructions,
}

impl Detector {
    /// `section` is the number of samples in a section. It must be a multiple
    /// of 480, so that each section starts with the same phase of the tone.
    pub fn new(section: usize) -> Self {
        assert!(section.is_multiple_of(PERIOD), "the length is not possible");
        // The whole numbers remove the rounding errors of a long signal.
        let angle = |n: usize| TAU * (n * TURNS % PERIOD) as f64 / PERIOD as f64;
        Self {
            cos: (0..section).map(|n| angle(n).cos()).collect(),
            sin: (0..section).map(|n| -angle(n).sin()).collect(),
            instructions: Instructions::best(),
        }
    }

    /// The mean vector of the pilot in one section. Its length is the deviation.
    pub fn section(&self, samples: &[f64]) -> [f64; 2] {
        [&self.cos, &self.sin]
            .map(|tone| 2.0 * dot(self.instructions, samples, tone) / samples.len() as f64)
    }
}

/// Calculates the pilot from the vectors of one second, from old to new.
/// `weights` has the sum 1. It removes the audio near the pilot.
pub fn pilot(vectors: &[[f64; 2]], weights: &[f64], sample_rate: f64, section: usize) -> Pilot {
    // The mean rotation of the vector shows the frequency error.
    let (mut re, mut im) = (0.0, 0.0);
    for (a, b) in vectors.iter().zip(&vectors[DISTANCE..]) {
        re += a[0] * b[0] + a[1] * b[1];
        im += a[0] * b[1] - a[1] * b[0];
    }
    let turn = im.atan2(re) / DISTANCE as f64;
    // Without this rotation, a frequency error makes the deviation too small.
    let (mut x, mut y) = (0.0, 0.0);
    for (n, ([a, b], weight)) in vectors.iter().zip(weights).enumerate() {
        let (sin, cos) = (turn * n as f64).sin_cos();
        x += weight * (a * cos + b * sin);
        y += weight * (b * cos - a * sin);
    }
    // The rotation in each section also decreases the value a little.
    let half = turn / 2.0;
    let loss = if half == 0.0 { 1.0 } else { half.sin() / half };
    let deviation_hz = x.hypot(y) / loss;
    let nominal = TURNS as f64 / PERIOD as f64;
    let frequency = (nominal + turn / TAU / section as f64) * sample_rate;
    Pilot {
        deviation_hz,
        frequency_hz: (deviation_hz >= SMALLEST_HZ).then_some(frequency),
    }
}
