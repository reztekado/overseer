// SPDX-License-Identifier: AGPL-3.0-only

//! The first stage of the RDS receiver: it moves 57 kHz to the frequency zero and
//! divides the sample rate by 40.

use std::f64::consts::TAU;

use overseer_cpu::Instructions;
use overseer_dsp::sums::dot;
use overseer_dsp::window::kaiser;

/// The sample rate after this stage is the MPX rate divided by this number. It
/// is 12 kS/s for 480 kS/s.
pub const DIVISOR: usize = 40;

/// The number of samples that make one output sample. The number is odd, so the
/// middle is exactly at one sample.
pub const LENGTH: usize = 337;

/// 57 kHz has exactly this number of periods in [`PERIOD`] samples of 480 kS/s.
const TURNS: usize = 19;
const PERIOD: usize = 160;

/// The middle of the filter slope, as a part of the sample rate: 6 kHz. The
/// filter keeps the signals to 2.4 kHz. It removes those from 9.6 kHz, which the
/// division of the rate would move into this part.
const EDGE: f64 = 6.0 / 480.0;

/// The shape of the Kaiser window, for approximately 80 dB.
const KAISER: f64 = 7.9;

/// Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Front {
    /// The low-pass filter, multiplied by the wave of 57 kHz.
    cos: Vec<f64>,
    sin: Vec<f64>,
    instructions: Instructions,
    /// The quarter turns of the next output.
    quarter: u8,
}

impl Front {
    pub fn new() -> Self {
        let middle = (LENGTH / 2) as f64;
        let filter: Vec<f64> = (0..LENGTH)
            .map(|n| {
                let time = n as f64 - middle;
                let x = TAU * EDGE * time;
                let sinc = if time == 0.0 { 1.0 } else { x.sin() / x };
                sinc * kaiser(KAISER, time / (middle + 1.0))
            })
            .collect();
        // The amplitude of a real wave is two times the result of the product.
        let factor = 2.0 / filter.iter().sum::<f64>();
        let wave = |function: fn(f64) -> f64| {
            let angle = |n: usize| TAU * (n * TURNS % PERIOD) as f64 / PERIOD as f64;
            (0..LENGTH)
                .map(|n| factor * filter[n] * function(angle(n)))
                .collect()
        };
        Self {
            cos: wave(f64::cos),
            sin: wave(f64::sin),
            instructions: Instructions::best(),
            quarter: 0,
        }
    }

    /// Calculates an output sample from the next [`LENGTH`] samples. The start of
    /// these samples must move by [`DIVISOR`] each time.
    ///
    /// The phase of the result is that of the signal, compared with a cosine of
    /// 57 kHz that started at the first sample of all.
    pub fn next(&mut self, samples: &[f64]) -> [f64; 2] {
        let re = dot(self.instructions, samples, &self.cos);
        let im = -dot(self.instructions, samples, &self.sin);
        // 40 samples are 4.75 periods, so this rotation has no rounding error.
        let quarter = self.quarter;
        self.quarter = (quarter + 1) % 4;
        match quarter {
            0 => [re, im],
            1 => [-im, re],
            2 => [-re, -im],
            _ => [im, -re],
        }
    }

    /// Starts again at the first sample.
    pub fn restart(&mut self) {
        self.quarter = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::{DIVISOR, Front, LENGTH};
    use std::f64::consts::TAU;

    /// The largest error for a wave at this distance from 57 kHz.
    fn error(distance: f64, wanted: f64) -> f64 {
        let phase = |n: f64| TAU * distance * n / 480e3 + 0.3;
        let wave: Vec<f64> = (0..48_000)
            .map(|n| (TAU * 57.0 / 480.0 * f64::from(n) + phase(f64::from(n))).cos())
            .collect();
        let mut front = Front::new();
        (0..(wave.len() - LENGTH) / DIVISOR)
            .map(|n| {
                let start = n * DIVISOR;
                let [re, im] = front.next(&wave[start..][..LENGTH]);
                let (sin, cos) = phase((start + LENGTH / 2) as f64).sin_cos();
                (re - wanted * cos).hypot(im - wanted * sin)
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn keeps_the_amplitude_and_the_phase_of_rds() {
        for distance in [-2400.0, -1187.5, 0.0, 6.0, 1187.5, 2400.0] {
            let error = error(distance, 1.0);
            assert!(error < 3e-4, "{distance}: {error}");
        }
    }

    #[test]
    fn removes_the_pilot_and_the_stereo_signal() {
        for distance in [-56e3, -38e3, -14.4e3, -9.6e3, 9.6e3, 12e3, 25e3] {
            let error = error(distance, 0.0);
            assert!(error < 3e-4, "{distance}: {error}");
        }
    }
}
