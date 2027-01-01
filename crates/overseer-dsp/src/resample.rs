// SPDX-License-Identifier: AGPL-3.0-only

//! Changes the sample rate by a ratio of two whole numbers.

use std::f64::consts::PI;

use crate::window::kaiser;

/// The largest number of filter phases. It limits the size of the filter.
const MAX_PHASES: u32 = 640;
/// The attenuation of the filter in dB.
const ATTENUATION: f64 = 90.0;

/// Changes the sample rate of one channel.
#[derive(Clone, Debug)]
pub struct Resampler {
    /// One filter for each position between two input samples.
    phases: Vec<Vec<f32>>,
    /// The input samples for `phases.len()` output samples.
    step: usize,
    /// The samples that the next outputs need.
    samples: Vec<f32>,
    /// The position of the next output. Its unit is the distance of two input
    /// samples divided by the number of phases.
    position: usize,
}

impl Resampler {
    /// Makes the filter. `pass` is the end of the flat range in Hz.
    ///
    /// `None` if the rates have no simple ratio, or if the flat range is too
    /// large for one of the rates.
    #[must_use]
    pub fn new(input_rate: u32, output_rate: u32, pass: f64) -> Option<Self> {
        let divisor = greatest_common_divisor(input_rate, output_rate);
        let up = output_rate.checked_div(divisor)?;
        let down = input_rate / divisor;
        let filter_rate = f64::from(up) * f64::from(input_rate);
        let stop = (f64::from(input_rate.min(output_rate)) - pass).min(filter_rate / 2.0);
        if up > MAX_PHASES || pass <= 0.0 || stop <= pass {
            return None;
        }
        let taps = lowpass(pass / filter_rate, stop / filter_rate);
        let phase_length = taps.len().div_ceil(up as usize);
        let phase = |phase: usize| {
            // The samples start with the oldest one, thus the sequence is
            // reversed.
            (0..phase_length)
                .rev()
                .map(|n| taps.get(n * up as usize + phase).copied().unwrap_or(0.0))
                .map(|tap| (tap * f64::from(up)) as f32)
                .collect()
        };
        Some(Self {
            phases: (0..up as usize).map(phase).collect(),
            step: down as usize,
            samples: vec![0.0; phase_length - 1],
            position: 0,
        })
    }

    /// Removes the stored samples. The next samples start after silence.
    pub fn restart(&mut self) {
        self.samples.clear();
        self.samples.resize(self.phases[0].len() - 1, 0.0);
        self.position = 0;
    }

    /// Adds samples, and writes the results at the end of `output`.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        self.samples.extend_from_slice(input);
        let up = self.phases.len();
        loop {
            let taps = &self.phases[self.position % up];
            let start = self.position / up;
            let Some(samples) = self.samples.get(start..start + taps.len()) else {
                break;
            };
            output.push(samples.iter().zip(taps).map(|(x, tap)| x * tap).sum());
            self.position += self.step;
        }
        let used = (self.position / up).min(self.samples.len());
        self.samples.drain(..used);
        self.position -= used * up;
    }
}

/// A low-pass filter with a Kaiser window and a gain of 1 at 0 Hz. The
/// frequencies are parts of the sample rate.
fn lowpass(pass: f64, stop: f64) -> Vec<f64> {
    // The formulas of Kaiser for the length and the shape of the window.
    let order = (ATTENUATION - 7.95) / (2.285 * 2.0 * PI * (stop - pass));
    let shape = 0.1102 * (ATTENUATION - 8.7);
    let half = ((order.ceil() as i32 + 1) | 1) / 2;
    let limit = pass + stop;
    let tap = |n: i32| {
        let x = PI * limit * f64::from(n);
        let sinc = if n == 0 { 1.0 } else { x.sin() / x };
        sinc * kaiser(shape, f64::from(n) / f64::from(half))
    };
    let taps: Vec<f64> = (-half..=half).map(tap).collect();
    let sum: f64 = taps.iter().sum();
    taps.iter().map(|tap| tap / sum).collect()
}

fn greatest_common_divisor(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        greatest_common_divisor(b, a % b)
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::Resampler;

    fn resample(rate: u32, frequency: f64, size: usize) -> Vec<f32> {
        let tone = |n: u32| (TAU * frequency / f64::from(rate) * f64::from(n)).sin() as f32;
        let input: Vec<f32> = (0..rate).map(tone).collect();
        let mut resampler = Resampler::new(rate, 16_000, 7600.0).unwrap();
        let mut output = Vec::new();
        for block in input.chunks(size) {
            resampler.process(block, &mut output);
        }
        output
    }

    #[test]
    fn keeps_the_level_of_tones_and_removes_higher_ones() {
        for rate in [22_050, 32_000, 44_100, 48_000, 96_000, 192_000, 384_000] {
            for frequency in [100.0, 997.0, 5000.0, 7600.0, 8401.0, 10_500.0] {
                let output = resample(rate, frequency, 777);
                assert!((15_999..=16_001).contains(&output.len()), "{rate}");
                // The mean of the squares in 0.5 s, without the start.
                let middle = &output[4000..12_000];
                let power: f64 = middle.iter().map(|&x| f64::from(x).powi(2)).sum();
                let level = 10.0 * (power / 4000.0).log10();
                if frequency <= 7600.0 {
                    assert!(level.abs() < 0.01, "{rate} {frequency}: {level}");
                } else {
                    assert!(level < -85.0, "{rate} {frequency}: {level}");
                }
            }
        }
    }

    #[test]
    fn block_sizes_and_a_restart_do_not_change_a_bit() {
        let expected = resample(44_100, 997.0, 44_100);
        assert_eq!(resample(44_100, 997.0, 1), expected);
        let mut resampler = Resampler::new(44_100, 16_000, 7600.0).unwrap();
        let input = [1.0; 1001];
        let mut outputs = [Vec::new(), Vec::new()];
        for output in &mut outputs {
            resampler.process(&input, output);
            resampler.restart();
        }
        assert_eq!(outputs[0], outputs[1]);
    }

    #[test]
    fn refuses_rates_that_are_not_suitable() {
        assert!(Resampler::new(0, 16_000, 7600.0).is_none());
        assert!(Resampler::new(8000, 16_000, 7600.0).is_none());
        assert!(Resampler::new(48_001, 16_000, 7600.0).is_none());
    }
}
