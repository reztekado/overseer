// SPDX-License-Identifier: AGPL-3.0-only

//! The peak of the signal between the samples (true peak).
//!
//! The method is that of Recommendation ITU-R BS.1770-6, Annex 2: calculate
//! more samples between the input samples, and find the largest magnitude. The
//! Recommendation uses 192 kHz at the minimum, which can show a tone of 20 kHz
//! 0.5 dB too low. For input from 44.1 kHz, this module uses 400 kHz or more, and
//! 705.6 kHz or more for the usual sample rates. The error is less than 0.05 dB.

use std::f64::consts::PI;

use overseer_cpu::{Instructions, Kernel};

use crate::window::kaiser;

/// The number of input samples for one calculated sample.
const LENGTH: usize = 64;

/// The shape of the Kaiser window.
const KAISER: f64 = 7.0;

/// The number of input samples that the processor calculates together.
/// With 4, AVX2 and AVX-512 are faster than with 3. It does not change the
/// results.
const GROUP: usize = if cfg!(target_arch = "x86_64") { 4 } else { 3 };

/// Finds the true peak of one channel.
#[derive(Clone, Debug)]
pub struct TruePeak {
    /// The calculated samples for each input sample.
    factor: usize,
    /// For each input sample, from old to new, `factor` filter values.
    filter: Vec<f32>,
    /// The last input samples. The calculation has 24 bits of precision, which
    /// changes the result by less than 0.00001 dB.
    samples: Vec<f32>,
    instructions: Instructions,
}

impl TruePeak {
    /// Makes the filter for a sample rate in Hz.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        let factor = match sample_rate {
            0..=50_000 => 16,
            50_001..=100_000 => 8,
            100_001..=200_000 => 4,
            _ => 2,
        };
        let half = LENGTH as f64 / 2.0;
        let mut filter = vec![0.0; LENGTH * factor];
        for phase in 0..factor {
            // The time from each input sample to the calculated sample.
            let time = |n: usize| half - 1.0 - n as f64 + phase as f64 / factor as f64;
            let value = |n: usize| {
                let time = time(n);
                let sinc = if time == 0.0 {
                    1.0
                } else if phase == 0 {
                    0.0
                } else {
                    (PI * time).sin() / (PI * time)
                };
                sinc * kaiser(KAISER, time / half)
            };
            let sum: f64 = (0..LENGTH).map(value).sum();
            for n in 0..LENGTH {
                filter[n * factor + phase] = (value(n) / sum) as f32;
            }
        }
        Self {
            factor,
            filter,
            samples: Vec::new(),
            instructions: Instructions::best(),
        }
    }

    /// Removes the stored samples. Call this after a gap in the signal.
    pub fn restart(&mut self) {
        self.samples.clear();
    }

    /// Reserves the memory for blocks of this number of samples. Then
    /// `process` does not reserve memory for them.
    pub fn reserve(&mut self, samples: usize) {
        self.samples.reserve(LENGTH - 1 + samples);
    }

    /// Adds samples, and gives the largest magnitude. The result has a delay of
    /// 32 samples.
    ///
    /// The calculation starts when 64 samples are available. It makes no
    /// assumption about the signal before the start, after the end and in a gap:
    /// silence there would be a sudden step, which has a higher peak. Thus the
    /// result does not include the first and the last 32 samples. Use the
    /// sample peak for these.
    pub fn process(&mut self, input: &[f64]) -> f64 {
        self.samples.extend(input.iter().map(|&x| x as f32));
        let used = self.samples.len().saturating_sub(LENGTH - 1);
        if used == 0 {
            return 0.0;
        }
        let peak = match self.factor {
            16 => self.run::<16>(),
            8 => self.run::<8>(),
            4 => self.run::<4>(),
            _ => self.run::<2>(),
        };
        self.samples.copy_within(used.., 0);
        self.samples.truncate(LENGTH - 1);
        f64::from(peak)
    }

    fn run<const FACTOR: usize>(&self) -> f32 {
        let (filter, _) = self.filter.as_chunks::<FACTOR>();
        self.instructions.run(Peak {
            filter: filter.try_into().expect("the length is constant"),
            samples: &self.samples,
        })
    }
}

struct Peak<'a, const FACTOR: usize> {
    filter: &'a [[f32; FACTOR]; LENGTH],
    samples: &'a [f32],
}

impl<const FACTOR: usize> Kernel for Peak<'_, FACTOR> {
    type Output = f32;
    const AVX512: bool = true;

    #[inline(always)]
    fn run(self) -> f32 {
        let mut peaks = [0.0_f32; FACTOR];
        let count = self.samples.len() - (LENGTH - 1);
        for start in (0..count / GROUP * GROUP).step_by(GROUP) {
            self.group::<GROUP>(start, &mut peaks);
        }
        for start in count / GROUP * GROUP..count {
            self.group::<1>(start, &mut peaks);
        }
        peaks.into_iter().fold(0.0, f32::max)
    }
}

impl<const FACTOR: usize> Peak<'_, FACTOR> {
    /// The calculated samples for `SIZE` input samples. The processor starts a
    /// new addition before the last one is complete, so a group is faster.
    #[inline(always)]
    fn group<const SIZE: usize>(&self, start: usize, peaks: &mut [f32; FACTOR]) {
        let samples = &self.samples[start..][..LENGTH + SIZE - 1];
        let mut sums = [[0.0_f32; FACTOR]; SIZE];
        for (n, values) in self.filter.iter().enumerate() {
            for (position, sums) in sums.iter_mut().enumerate() {
                let sample = samples[n + position];
                for (sum, value) in sums.iter_mut().zip(values) {
                    *sum += sample * value;
                }
            }
        }
        for sums in sums {
            for (peak, sum) in peaks.iter_mut().zip(sums) {
                let sum = sum.abs();
                *peak = if sum > *peak { sum } else { *peak };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TruePeak;
    use overseer_cpu::Instructions;
    use std::f64::consts::TAU;

    /// The error in dB for a sine tone. The phase changes slowly against the
    /// samples, or not at all for a simple part of the sample rate.
    fn error(rate: u32, frequency: f64, phase: f64) -> f64 {
        let mut peak = TruePeak::new(rate);
        let samples: Vec<f64> = (0..3000)
            .map(|n| 0.5 * (TAU * (frequency / f64::from(rate) * f64::from(n) + phase)).sin())
            .collect();
        20.0 * (peak.process(&samples) / 0.5).log10()
    }

    #[test]
    fn shows_the_correct_level_up_to_20_khz_at_each_rate() {
        for rate in [44_100, 48_000, 88_200, 96_000, 192_000, 384_000] {
            let mut frequency = 20.0;
            while frequency <= 20_000.0 {
                let error = error(rate, frequency, 0.123);
                assert!(error.abs() < 0.05, "{rate} Hz, {frequency} Hz: {error} dB");
                frequency *= 1.3;
            }
            let error = error(rate, 20_000.0, 0.0);
            assert!(error.abs() < 0.05, "{rate} Hz, 20 kHz: {error} dB");
        }
    }

    #[test]
    fn finds_the_peak_when_each_sample_is_lower() {
        // At one quarter of the sample rate and 45 degrees, each sample is 3 dB
        // below the peak of the sine.
        for rate in [44_100, 48_000, 96_000, 192_000] {
            let error = error(rate, f64::from(rate) / 4.0, 0.125);
            assert!(error.abs() < 0.001, "{error}");
        }
    }

    #[test]
    fn is_not_less_than_a_single_sample() {
        let mut peak = TruePeak::new(48_000);
        let mut samples = [0.0; 100];
        samples[50] = -0.75;
        assert_eq!(peak.process(&samples), 0.75);
    }

    #[test]
    fn block_sizes_and_instructions_do_not_change_a_bit() {
        let input: Vec<f64> = (0..2000).map(|n| f64::from(n * n % 1009) / 1e3).collect();
        for rate in [48_000, 96_000, 192_000, 384_000] {
            let expected = TruePeak::new(rate).process(&input);
            for instructions in Instructions::available() {
                for size in [1, 63, 64, 480, 2000] {
                    let mut peak = TruePeak::new(rate);
                    peak.instructions = instructions;
                    let result = input
                        .chunks(size)
                        .map(|block| peak.process(block))
                        .fold(0.0, f64::max);
                    assert_eq!(result, expected, "{instructions:?} {rate} {size}");
                }
            }
        }
    }
}
