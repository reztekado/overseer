// SPDX-License-Identifier: AGPL-3.0-only

//! The highest and the lowest value of the MPX signal, also between the samples.
//!
//! The highest value is almost always between two samples. The distance from it
//! to the nearest sample is not more than half a sample. The signal has no
//! frequencies above 120 kHz, so at 480 kS/s that sample has 70.7 % of the
//! highest value or more: a signal cannot decrease faster from its maximum than
//! a sine with its highest frequency. Thus it is sufficient to calculate the
//! curve at the few samples above this part.

use overseer_dsp::window::kaiser;
use std::f64::consts::PI;

/// The number of samples that one point of the curve needs.
const LENGTH: usize = 25;

/// The number of samples before and after a section that the curve needs.
pub const MARGIN: usize = LENGTH / 2;

/// The steps of the curve between two samples.
const STEPS: usize = 8;

/// The shape of the Kaiser window. The curve needs a very small error,
/// because the parabola uses the small differences between its points.
const KAISER: f64 = 12.0;

/// The smallest part of the peak that its nearest sample can have. It is
/// cos(45 degrees), with a small reserve for rounding.
const SMALLEST_PART: f64 = 0.707;

/// Calculates the curve through the samples.
#[derive(Clone, Debug)]
pub struct Curve {
    /// The filters for the points from -1/2 to 1/2 sample. There is one more
    /// point on each side for the parabola.
    filters: [[f64; LENGTH]; STEPS + 3],
}

impl Curve {
    pub fn new() -> Self {
        let filters = std::array::from_fn(|step| {
            let point = (step as f64 - 1.0) / STEPS as f64 - 0.5;
            let filter: [f64; LENGTH] = std::array::from_fn(|n| {
                // The sample `n` is at this time. The middle sample is at 0.
                let time = n as f64 - MARGIN as f64 - point;
                let sinc = if time == 0.0 {
                    1.0
                } else {
                    (PI * time).sin() / (PI * time)
                };
                sinc * kaiser(KAISER, time / (MARGIN as f64 + 0.7))
            });
            let sum: f64 = filter.iter().sum();
            filter.map(|value| value / sum)
        });
        Self { filters }
    }

    /// The highest value of the signal above `zero`, for the sign 1, or the
    /// largest distance below it, for the sign -1.
    ///
    /// `samples` contains the section, and [`MARGIN`] samples before and after
    /// it. `best` is the largest distance of a sample of the section.
    pub fn peak(&self, samples: &[f64], zero: f64, sign: f64, mut best: f64) -> f64 {
        let end = samples.len() - MARGIN;
        for n in MARGIN..end {
            let value = (samples[n] - zero) * sign;
            // The first test is false for almost all the samples.
            if value > best * SMALLEST_PART
                && value >= (samples[n - 1] - zero) * sign
                && value >= (samples[n + 1] - zero) * sign
            {
                best = best.max(self.near(&samples[n - MARGIN..][..LENGTH], zero, sign));
            }
        }
        best
    }

    /// The highest value of the curve from -1/2 to 1/2 sample.
    fn near(&self, samples: &[f64], zero: f64, sign: f64) -> f64 {
        let points = self.filters.map(|filter| {
            let sum: f64 = samples.iter().zip(filter).map(|(x, h)| x * h).sum();
            (sum - zero) * sign
        });
        let mut top = 0;
        for (n, point) in points.iter().enumerate() {
            if *point > points[top] {
                top = n;
            }
        }
        if top == 0 || top == STEPS + 2 {
            return points[top];
        }
        // A parabola through the highest point and the two points beside it.
        let (a, b, c) = (points[top - 1], points[top], points[top + 1]);
        let bend = 2.0 * b - a - c;
        if bend > 0.0 {
            b + (c - a) * (c - a) / (8.0 * bend)
        } else {
            b
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Curve, MARGIN};
    use std::f64::consts::TAU;

    #[test]
    fn finds_the_peak_of_a_tone_at_each_phase() {
        let curve = Curve::new();
        for frequency in [400.0, 19e3, 57e3, 76e3, 100e3, 120e3] {
            for phase in 0..100 {
                let phase = f64::from(phase) / 100.0;
                let samples: Vec<f64> = (0..400 + 2 * MARGIN)
                    .map(|n| 500.0 + 1000.0 * (TAU * (frequency / 480e3 * n as f64 + phase)).sin())
                    .collect();
                let section = &samples[MARGIN..][..400];
                for sign in [1.0, -1.0] {
                    let best = section
                        .iter()
                        .fold(0.0_f64, |best, x| best.max((x - 500.0) * sign));
                    let peak = curve.peak(&samples, 500.0, sign, best);
                    // The 400 samples do not contain a full period of 400 Hz.
                    let expected = if frequency < 1000.0 { best } else { 1000.0 };
                    let error = peak - expected;
                    assert!(error.abs() < 0.05, "{frequency} Hz, {phase}: {error}");
                }
            }
        }
    }
}
