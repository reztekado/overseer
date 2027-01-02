// SPDX-License-Identifier: AGPL-3.0-only

//! The FM demodulator: it changes the I and Q samples of one station into the
//! MPX signal in Hz.
//!
//! It has two parts:
//!
//! 1. The angle between each two samples. This is the exact mean of the
//!    frequency in that time, so strong modulation causes no distortion.
//! 2. A filter that keeps the MPX signal up to 100 kHz. The mean of part 1
//!    decreases the high frequencies a little (0.2 dB at 57 kHz for
//!    480 kS/s). The filter corrects this.
//!
//! The angle has its own calculation, because `atan2` of the operating system
//! is slower and can give different last digits on each system.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

use overseer_cpu::{Instructions, Kernel};
use overseer_dsp::window::kaiser;

/// The number of angles that make one output sample.
///
/// The number is even. An angle is between two samples, so the middle of an
/// even number of angles is exactly at one sample.
const LENGTH: usize = 128;

/// The MPX signal up to this part of the sample rate has the correct level. It
/// is 100 kHz for 480 kS/s.
pub const PASS: f64 = 100.0 / 480.0;

/// From this part of the sample rate, the filter removes the noise. It is
/// 120 kHz for 480 kS/s.
pub const STOP: f64 = 120.0 / 480.0;

/// The shape of the Kaiser window, for approximately 80 dB.
const KAISER: f64 = 7.9;

/// The number of terms of the arctangent. The next term is less than 1e-16.
pub(crate) const TERMS: usize = 11;

/// The tangent of a quarter of a right angle. The arctangent needs only values
/// up to here.
const LIMIT: f64 = std::f64::consts::SQRT_2 - 1.0;

/// The number of samples that one step calculates. The results stay in the fast
/// memory of the processor.
const STEP: usize = 1024;

/// The number of angles that one step of the loop calculates.
const LANES: usize = 8;

/// The number of outputs that the filter calculates at the same time.
const GROUP: usize = 32;

/// The demodulator. Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Demodulator {
    /// The filter. It also changes the angles into Hz.
    filter: [f64; LENGTH],
    arctangent: [f64; TERMS],
    instructions: Instructions,
    /// The last sample of the block before.
    last: Option<[i32; 2]>,
    /// The angles that the next output needs.
    angles: Vec<f64>,
    next_output: u64,
}

impl Demodulator {
    /// The number of samples before the first output. The output sample `n` has
    /// the same time as the input sample `n`.
    pub const DELAY: u64 = LENGTH as u64 / 2;

    /// Makes the demodulator for a sample rate in Hz.
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        Self {
            filter: design().map(|value| value * sample_rate / TAU),
            arctangent: arctangent_terms(),
            instructions: Instructions::best(),
            last: None,
            angles: Vec::with_capacity(LENGTH + STEP),
            next_output: Self::DELAY,
        }
    }

    /// Discards the stored samples. Call this before the first block after a
    /// gap, with the number of the first sample in the block.
    pub fn restart(&mut self, first_sample: u64) {
        self.last = None;
        self.angles.clear();
        self.next_output = first_sample + Self::DELAY;
    }

    /// The number of the next output sample.
    #[must_use]
    pub fn next_output(&self) -> u64 {
        self.next_output
    }

    /// Adds samples, I and Q, and writes the frequency in Hz at the end of
    /// `output`. The level of the samples has no effect.
    ///
    /// The result contains the constant difference between the carrier and the
    /// frequency zero of the samples.
    ///
    /// The function reserves no memory if `output` has sufficient space: one
    /// result for each sample.
    pub fn process(&mut self, samples: &[[i32; 2]], output: &mut Vec<f64>) {
        for part in samples.chunks(STEP) {
            let before = self.last.replace(part[part.len() - 1]);
            if let Some(before) = before {
                self.add_angles(&[before, part[0]]);
            }
            self.add_angles(part);
            let count = (self.angles.len() + 1).saturating_sub(LENGTH);
            self.instructions.run(Filter {
                filter: &self.filter,
                angles: &self.angles,
                count,
                output,
            });
            self.next_output += count as u64;
            self.angles.copy_within(count.., 0);
            self.angles.truncate(self.angles.len() - count);
        }
    }

    fn add_angles(&mut self, samples: &[[i32; 2]]) {
        self.instructions.run(Angles {
            samples,
            arctangent: &self.arctangent,
            output: &mut self.angles,
        });
    }
}

struct Angles<'a> {
    samples: &'a [[i32; 2]],
    arctangent: &'a [f64; TERMS],
    output: &'a mut Vec<f64>,
}

impl Kernel for Angles<'_> {
    const AVX512: bool = true;
    type Output = ();

    #[inline(always)]
    fn run(self) {
        let start = self.output.len();
        self.output.resize(start + self.samples.len() - 1, 0.0);
        let (groups, rest) = self.output[start..].as_chunks_mut::<LANES>();
        let mut samples = self.samples;
        for group in groups {
            *group = angles(samples, self.arctangent);
            samples = &samples[LANES..];
        }
        for output in rest {
            [*output] = angles(samples, self.arctangent);
            samples = &samples[1..];
        }
    }
}

/// Calculates the angles between each two of the first `N + 1` samples.
#[inline(always)]
fn angles<const N: usize>(samples: &[[i32; 2]], terms: &[f64; TERMS]) -> [f64; N] {
    let (before, now) = (&samples[..N], &samples[1..][..N]);
    let (mut re, mut im) = ([0.0; N], [0.0; N]);
    for lane in 0..N {
        let [a, b] = [before[lane], now[lane]].map(|s| [f64::from(s[0]), f64::from(s[1])]);
        // The second sample, multiplied by the conjugate of the first one.
        re[lane] = b[0] * a[0] + b[1] * a[1];
        im[lane] = b[1] * a[0] - b[0] * a[1];
    }
    let mut angles = [0.0; N];
    for lane in 0..N {
        angles[lane] = angle(im[lane], re[lane], terms);
    }
    angles
}

struct Filter<'a> {
    filter: &'a [f64; LENGTH],
    angles: &'a [f64],
    count: usize,
    output: &'a mut Vec<f64>,
}

impl Kernel for Filter<'_> {
    type Output = ();
    const AVX512: bool = true;

    #[inline(always)]
    fn run(self) {
        let start = self.output.len();
        self.output.resize(start + self.count, 0.0);
        let (groups, rest) = self.output[start..].as_chunks_mut::<GROUP>();
        let mut first = 0;
        for group in groups {
            *group = filter(&self.angles[first..], self.filter);
            first += GROUP;
        }
        for output in rest {
            [*output] = filter(&self.angles[first..], self.filter);
            first += 1;
        }
    }
}

/// Calculates `N` outputs at the same time. This is faster than one output
/// after the other, and the operations for each output are the same.
#[inline(always)]
fn filter<const N: usize>(angles: &[f64], filter: &[f64; LENGTH]) -> [f64; N] {
    let angles = &angles[..LENGTH + N - 1];
    let mut sums = [0.0; N];
    // The filter is symmetrical, so two angles have the same filter value.
    for (k, value) in filter[..LENGTH / 2].iter().enumerate() {
        let left = &angles[k..][..N];
        let right = &angles[LENGTH - 1 - k..][..N];
        for lane in 0..N {
            sums[lane] += (left[lane] + right[lane]) * value;
        }
    }
    sums
}

/// The angle of the point (`x`, `y`) from -PI to PI. It is 0 for the point (0, 0).
///
/// There are no branches, so the processor can calculate some angles at the
/// same time.
#[inline(always)]
pub(crate) fn angle(y: f64, x: f64, terms: &[f64; TERMS]) -> f64 {
    let (width, height) = (x.abs(), y.abs());
    // First, turn the point into the part from 0 to 45 degrees.
    let steep = height > width;
    let (short, long) = if steep {
        (width, height)
    } else {
        (height, width)
    };
    // Then, turn it by 45 degrees if it is above 22.5 degrees.
    let (short, long, base) = if short > long * LIMIT {
        (short - long, short + long, FRAC_PI_4)
    } else {
        (short, long, 0.0)
    };
    let ratio = short / if long == 0.0 { 1.0 } else { long };
    let square = ratio * ratio;
    let mut sum = terms[TERMS - 1];
    for term in terms[..TERMS - 1].iter().rev() {
        sum = sum * square + term;
    }
    let angle = base + ratio * sum;
    let angle = if steep { FRAC_PI_2 - angle } else { angle };
    let angle = if x < 0.0 { PI - angle } else { angle };
    angle.copysign(y)
}

/// The factors of x, x^3, x^5 ... for the arctangent, from -[`LIMIT`] to
/// [`LIMIT`].
///
/// They come from the Chebyshev series of the arctangent:
/// `atan(x) = 2 * sum((-1)^k * q^(2 k + 1) / (2 k + 1) * T(2 k + 1, x / LIMIT))`,
/// where `q` is the tangent of one half of the largest angle.
pub(crate) fn arctangent_terms() -> [f64; TERMS] {
    let q = ((1.0 + LIMIT * LIMIT).sqrt() - 1.0) / LIMIT;
    let mut terms = [0.0; TERMS];
    // The factors of T(n - 1) and T(n), for the powers 0, 1, 2 ...
    let mut before = [0.0; 2 * TERMS];
    let mut now = [0.0; 2 * TERMS];
    before[0] = 1.0;
    now[1] = 1.0;
    let mut factor = 2.0 * q;
    for k in 0..TERMS {
        for (n, term) in terms.iter_mut().enumerate() {
            *term += factor / (2 * k + 1) as f64 * now[2 * n + 1];
        }
        factor *= -q * q;
        for _ in 0..2 {
            // T(n + 1) = 2 x T(n) - T(n - 1)
            let next = std::array::from_fn(|power| {
                let higher = if power == 0 { 0.0 } else { now[power - 1] };
                2.0 * higher - before[power]
            });
            before = now;
            now = next;
        }
    }
    let mut power = LIMIT;
    terms.map(|term| {
        let result = term / power;
        power *= LIMIT * LIMIT;
        result
    })
}

/// Calculates the filter with the window method. Its gain is 1 at 0 Hz.
fn design() -> [f64; LENGTH] {
    /// The number of steps of the integral.
    const STEPS: usize = 2000;
    let edge = (PASS + STOP) / 2.0;
    let centre = (LENGTH - 1) as f64 / 2.0;
    let filter: [f64; LENGTH] = std::array::from_fn(|n| {
        let time = n as f64 - centre;
        let sum: f64 = (0..STEPS)
            .map(|step| (step as f64 + 0.5) / STEPS as f64 * edge)
            // The mean between two samples has the gain sin(PI f) / (PI f).
            .map(|f| PI * f / (PI * f).sin() * (TAU * f * time).cos())
            .sum();
        sum * kaiser(KAISER, time / (centre + 0.5))
    });
    let gain: f64 = filter.iter().sum();
    filter.map(|value| value / gain)
}

#[cfg(test)]
mod tests {
    use super::{Demodulator, LENGTH, PASS, STOP, angle, arctangent_terms, design};
    use overseer_cpu::Instructions;
    use std::f64::consts::{PI, TAU};

    const RATE: f64 = 480e3;

    /// The tones of a complete MPX signal: frequency and peak deviation in Hz.
    /// The sum of the deviations is 75 kHz.
    const MPX: [(f64, f64); 6] = [
        (40.0, 10e3),
        (1000.0, 25e3),
        (19_000.0, 7.5e3),
        (53_000.0, 20e3),
        (57_000.0, 5e3),
        (99_000.0, 7.5e3),
    ];

    /// The exact frequency at the time of a sample.
    fn frequency(offset: f64, tones: &[(f64, f64)], sample: u64) -> f64 {
        let time = sample as f64 / RATE;
        tones.iter().fold(offset, |sum, (f, deviation)| {
            sum + deviation * (TAU * f * time).cos()
        })
    }

    /// The samples of a station, from the exact equation of the phase.
    fn station(offset: f64, tones: &[(f64, f64)], samples: u64) -> Vec<[i32; 2]> {
        (0..samples)
            .map(|n| {
                let time = n as f64 / RATE;
                let phase = tones
                    .iter()
                    .fold(TAU * offset * time, |sum, (f, deviation)| {
                        sum + deviation / f * (TAU * f * time).sin()
                    });
                [phase.cos(), phase.sin()].map(|x| (x * 1e9).round() as i32)
            })
            .collect()
    }

    #[test]
    fn the_angle_agrees_with_atan2() {
        let terms = arctangent_terms();
        for radius in [1.0, 3e-9, 4e18] {
            for n in -100_000..=100_000 {
                let (y, x) = (f64::from(n) / 100_000.0 * PI).sin_cos();
                let (y, x) = (radius * y, radius * x);
                let error = angle(y, x, &terms) - y.atan2(x);
                assert!(error.abs() < 1e-15, "{x} {y} {error}");
            }
        }
        for (y, x, expected) in [
            (0.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, -1.0, PI),
            (1.0, 0.0, PI / 2.0),
            (-1.0, 0.0, -PI / 2.0),
            (1.0, 1.0, PI / 4.0),
            (-1.0, -1.0, -3.0 * PI / 4.0),
        ] {
            assert!((angle(y, x, &terms) - expected).abs() < 1e-15, "{x} {y}");
        }
    }

    #[test]
    fn keeps_the_mpx_signal_and_removes_the_noise_above_it() {
        let filter = design();
        let (mut error, mut leak) = (0.0_f64, 0.0_f64);
        for step in 1..=5000 {
            let f = f64::from(step) / 10_000.0;
            let sum: f64 = filter
                .iter()
                .enumerate()
                .map(|(n, value)| value * (TAU * f * (n as f64 - 63.5)).cos())
                .sum();
            // Together with the mean between two samples
            let gain = sum * (PI * f).sin() / (PI * f);
            if f <= PASS {
                error = error.max((20.0 * gain.log10()).abs());
            } else if f >= STOP {
                leak = leak.max(gain.abs());
            }
        }
        assert!(error < 0.002, "{error} dB");
        assert!(leak < 1e-4, "{} dB", 20.0 * leak.log10());
    }

    #[test]
    fn gives_the_exact_mpx_signal_of_a_station() {
        for offset in [0.0, -1234.5, 20_000.0] {
            let mut output = Vec::new();
            let mut demodulator = Demodulator::new(RATE);
            demodulator.process(&station(offset, &MPX, 100_000), &mut output);
            assert_eq!(output.len(), 100_000 - LENGTH);
            let error = output
                .iter()
                .zip(Demodulator::DELAY..)
                .map(|(hz, n)| (hz - frequency(offset, &MPX, n)).abs());
            let error = error.fold(0.0, f64::max);
            // 75 000 Hz is 100 % modulation.
            assert!(error < 2.0, "{error} Hz");
        }
    }

    #[test]
    fn a_clean_carrier_has_no_error() {
        let mut output = Vec::new();
        Demodulator::new(RATE).process(&station(1000.0, &[], 10_000), &mut output);
        for hz in output {
            assert!((hz - 1000.0).abs() < 1e-3, "{hz}");
        }
    }

    #[test]
    fn a_missing_signal_gives_finite_values() {
        let mut output = Vec::new();
        Demodulator::new(RATE).process(&[[0; 2]; 1000], &mut output);
        assert!(output.iter().all(|&hz| hz == 0.0));
    }

    #[test]
    fn block_sizes_and_instructions_do_not_change_a_bit() {
        let samples = station(300.0, &MPX, 10_000);
        let mut expected = Vec::new();
        Demodulator::new(RATE).process(&samples, &mut expected);
        for instructions in Instructions::available() {
            for size in [1, 2, 127, 128, 129, 1024, 1025, 10_000] {
                let mut demodulator = Demodulator::new(RATE);
                demodulator.instructions = instructions;
                let mut output = Vec::new();
                for block in samples.chunks(size) {
                    demodulator.process(block, &mut output);
                }
                assert!(output == expected, "{instructions:?}, {size} samples");
                assert_eq!(
                    demodulator.next_output(),
                    Demodulator::DELAY + output.len() as u64
                );
            }
        }
    }

    #[test]
    fn continues_with_the_correct_numbers_after_a_gap() {
        let samples = station(300.0, &MPX, 5000);
        let mut all = Vec::new();
        Demodulator::new(RATE).process(&samples, &mut all);
        let mut demodulator = Demodulator::new(RATE);
        demodulator.process(&samples[..777], &mut Vec::new());
        demodulator.restart(2000);
        let first = demodulator.next_output();
        let mut output = Vec::new();
        demodulator.process(&samples[2000..], &mut output);
        assert!(output == all[(first - Demodulator::DELAY) as usize..]);
    }
}
