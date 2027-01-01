// SPDX-License-Identifier: AGPL-3.0-only

//! A low-pass filter for audio with a high sample rate. It can also divide the
//! sample rate.
//!
//! At 96 kHz, and with the limit 24 kHz, the filter values are those of Table 6
//! in Recommendation ITU-R BS.1770-6: a sinc function with a Blackman-Harris
//! window and 301 values. At other sample rates, the filter has the same shape
//! and the same duration.

use std::f64::consts::PI;

use overseer_cpu::{Instructions, Kernel};

use crate::sums::dot_inline;
use crate::window::blackman_harris;

/// The length of the filter in periods of the limit frequency.
const PERIODS: f64 = 75.0;

/// The filter for one channel.
#[derive(Clone, Debug)]
pub struct Lowpass {
    filter: Vec<f64>,
    divisor: usize,
    /// The samples that the next output needs.
    samples: Vec<f64>,
    instructions: Instructions,
}

impl Lowpass {
    /// Makes the filter.
    ///
    /// `limit` is the frequency where the amplitude is one half, as a part of
    /// the sample rate. The filter gives one output for `divisor` samples.
    ///
    /// # Panics
    ///
    /// If `limit` is not between 0 and 0.5, or if `divisor` is 0.
    #[must_use]
    pub fn new(limit: f64, divisor: usize) -> Self {
        assert!(limit > 0.0 && limit < 0.5, "the limit is not possible");
        assert!(divisor > 0, "the divisor is 0");
        let half = (PERIODS / limit / 2.0).round() as i32;
        let filter = (-half..=half)
            .map(|n| {
                let x = 2.0 * limit * f64::from(n);
                let sinc = if n == 0 {
                    1.0
                } else {
                    (PI * x).sin() / (PI * x)
                };
                2.0 * limit * sinc * blackman_harris(f64::from(n) / f64::from(half))
            })
            .collect();
        let mut filter = Self {
            filter,
            divisor,
            samples: Vec::new(),
            instructions: Instructions::best(),
        };
        filter.restart();
        filter
    }

    /// The delay of the filter in input samples.
    #[must_use]
    pub fn delay(&self) -> usize {
        self.filter.len() / 2
    }

    /// Removes the stored samples. The next samples start after silence.
    pub fn restart(&mut self) {
        self.samples.clear();
        self.samples.resize(self.filter.len() - 1, 0.0);
    }

    /// Reserves the memory for blocks of this number of samples. Then
    /// `process` does not reserve memory for them.
    pub fn reserve(&mut self, samples: usize) {
        self.samples.reserve(samples);
    }

    /// Adds samples, and writes the results at the end of `output`.
    pub fn process(&mut self, input: &[f64], output: &mut Vec<f64>) {
        self.samples.extend_from_slice(input);
        let count = (self.samples.len() + self.divisor)
            .saturating_sub(self.filter.len())
            .div_euclid(self.divisor);
        self.instructions.run(Filter {
            filter: &self.filter,
            divisor: self.divisor,
            samples: &self.samples,
            count,
            output,
        });
        let used = count * self.divisor;
        self.samples.copy_within(used.., 0);
        self.samples.truncate(self.samples.len() - used);
    }
}

struct Filter<'a> {
    filter: &'a [f64],
    divisor: usize,
    samples: &'a [f64],
    count: usize,
    output: &'a mut Vec<f64>,
}

impl Kernel for Filter<'_> {
    type Output = ();
    const AVX512: bool = true;

    #[inline(always)]
    fn run(self) {
        for n in 0..self.count {
            // The filter is symmetrical, so its direction is not important.
            let samples = &self.samples[n * self.divisor..][..self.filter.len()];
            self.output.push(dot_inline(samples, self.filter));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Lowpass;
    use overseer_cpu::Instructions;
    use std::f64::consts::TAU;

    #[test]
    fn has_the_values_of_the_itu_table_at_96_khz() {
        let filter = Lowpass::new(0.25, 2).filter;
        assert_eq!(filter.len(), 301);
        // Recommendation ITU-R BS.1770-6, Table 6. The first number is 1.
        for (number, value) in [
            (2, 1.414_477_580_420_08e-7),
            (4, -2.520_033_145_327_89e-7),
            (6, 4.813_210_590_867_42e-7),
            (10, 1.368_123_202_522_36e-6),
            (142, 3.464_667_347_538_93e-2),
            (144, -4.490_989_921_115_83e-2),
            (146, 6.325_875_051_279_77e-2),
            (148, -1.058_609_078_609_01e-1),
            (150, 3.182_290_149_602_83e-1),
            (151, 0.5),
        ] {
            for index in [number - 1, 301 - number] {
                assert!((filter[index] - value).abs() < 1e-12, "{number}");
            }
        }
    }

    fn amplitude(filter: &[f64], frequency: f64) -> f64 {
        let half = filter.len() as f64 / 2.0 - 0.5;
        filter
            .iter()
            .enumerate()
            .map(|(n, value)| value * (TAU * frequency * (n as f64 - half)).cos())
            .sum()
    }

    #[test]
    fn keeps_the_audio_and_removes_higher_frequencies_at_each_rate() {
        for rate in [64_000.0, 88_200.0, 96_000.0, 192_000.0, 384_000.0] {
            let filter = Lowpass::new(24_000.0 / rate, 1).filter;
            for frequency in (0..20_000).step_by(500) {
                let amplitude = amplitude(&filter, f64::from(frequency) / rate);
                assert!((amplitude - 1.0).abs() < 1e-4, "{rate} {frequency}");
            }
            let mut frequency = 26_500.0;
            while frequency < rate / 2.0 {
                let amplitude = amplitude(&filter, frequency / rate);
                assert!(amplitude.abs() < 1e-4, "{rate} {frequency} {amplitude}");
                frequency += 250.0;
            }
        }
    }

    #[test]
    fn block_sizes_and_instructions_do_not_change_a_bit() {
        let input: Vec<f64> = (0..3000).map(|n| f64::from(n * n % 1009) / 1e3).collect();
        for divisor in [1, 2, 3] {
            let mut expected = Vec::new();
            Lowpass::new(0.25, divisor).process(&input, &mut expected);
            assert_eq!(expected.len(), 3000 / divisor);
            for instructions in Instructions::available() {
                for size in [1, 2, 7, 480, 3000] {
                    let mut filter = Lowpass::new(0.25, divisor);
                    filter.instructions = instructions;
                    let mut output = Vec::new();
                    for block in input.chunks(size) {
                        filter.process(block, &mut output);
                    }
                    assert!(output == expected, "{instructions:?} {divisor} {size}");
                }
            }
        }
    }
}
