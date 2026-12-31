// SPDX-License-Identifier: AGPL-3.0-only

//! The first stage of the FM receiver: it selects one station, moves it to the
//! frequency zero, and divides the sample rate by 5.
//!
//! The station must be at one quarter of the sample rate from the centre of the
//! received range, for example at 600 kHz for 2.4 MS/s. Then the move needs only
//! the factors 1, j, -1 and -j, and it has no rounding error.
//!
//! The calculation uses whole numbers. The filter values are rounded one time,
//! at the start, but the sums are exact. Thus the result is the same on each
//! processor and with each block size.

use std::f64::consts::{PI, TAU};

use overseer_cpu::{Instructions, Kernel};

/// The sample rate after this stage is the original rate divided by this number.
pub const DIVISOR: usize = 5;

/// The number of samples that make one output sample.
pub const LENGTH: usize = 160;

/// The part of the original sample rate, on each side of the station, that the
/// filter keeps. It is 200 kHz for 2.4 MS/s.
pub const PASS: f64 = 1.0 / 12.0;

/// From here, the filter removes the signals. It is 280 kHz for 2.4 MS/s, where
/// the division of the rate first moves a signal into the part that it keeps.
pub const STOP: f64 = 1.0 / DIVISOR as f64 - PASS;

/// The shape of the Kaiser window. It gives approximately 84 dB for this length
/// and these limits.
const KAISER: f64 = 8.3;

/// The largest filter value. It must have 16 bits with a sign.
const LARGEST: f64 = 32_767.0;

/// The number of samples that one step converts. The converted samples stay in
/// the fast memory of the processor.
const STEP: usize = 4096;

/// I and Q in turn, for one of the parts of the output.
type Row = [i16; 2 * LENGTH];

/// The position of the station in the received range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    /// The station is below the centre of the received range.
    Below,
    /// The station is above the centre of the received range.
    Above,
}

/// The first stage. Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Decimator {
    /// The filter for each of the four rotations: first the values for I, then
    /// the values for Q.
    filter: Box<[[Row; 2]; 4]>,
    scale: f64,
    instructions: Instructions,
    /// The samples that the next output needs, as `2 x - 255`.
    samples: Vec<i16>,
    /// The number of the first sample in `samples`.
    first: u64,
    /// The input samples that are not necessary, because the next output starts
    /// after them.
    skip: usize,
}

impl Decimator {
    /// Makes the filter.
    ///
    /// `response` is the amplitude of the filter in the receiver, for a distance
    /// from the centre of the received range. The distance is a part of the
    /// sample rate, from -0.5 to 0.5. This stage corrects its slope, but it does
    /// not change the level at the station. Use `|_| 1.0` for no correction.
    #[must_use]
    pub fn new(position: Position, response: impl Fn(f64) -> f64) -> Self {
        let station = match position {
            Position::Below => -0.25,
            Position::Above => 0.25,
        };
        let filter = design(|f| response(station) / response(station + f));
        let largest = filter
            .iter()
            .flatten()
            .fold(0.0, |a: f64, x| a.max(x.abs()));
        let factor = LARGEST / largest;
        let filter = filter.map(|value| value.map(|x| (x * factor).round() as i32));
        let sign = match position {
            Position::Below => 1,
            Position::Above => -1,
        };
        let mut rows = Box::new([[[0; 2 * LENGTH]; 2]; 4]);
        for (rotation, [i_row, q_row]) in rows.iter_mut().enumerate() {
            for (n, &[re, im]) in filter.iter().enumerate() {
                // Multiplies by j^(rotation + n), or by its opposite.
                let (re, im) = match (sign * (rotation + n) as i32).rem_euclid(4) {
                    0 => (re, im),
                    1 => (-im, re),
                    2 => (-re, -im),
                    _ => (im, -re),
                };
                // LARGEST is the limit, so 16 bits are sufficient.
                let (re, im) = (re as i16, im as i16);
                i_row[2 * n..][..2].copy_from_slice(&[re, -im]);
                q_row[2 * n..][..2].copy_from_slice(&[im, re]);
            }
        }
        Self {
            filter: rows,
            // A sample is `2 x - 255`, so the largest value is 255.
            scale: 1.0 / (factor * 255.0),
            instructions: Instructions::best(),
            samples: Vec::with_capacity(2 * (LENGTH + STEP)),
            first: 0,
            skip: 0,
        }
    }

    /// Multiply the output by this number. A carrier that just reaches the
    /// limits of the converter then has the amplitude 1.
    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scale
    }

    /// Discards the stored samples. Call this before the first block after a
    /// gap, with the number of the first sample in the block.
    pub fn restart(&mut self, first_sample: u64) {
        self.samples.clear();
        self.first = first_sample.next_multiple_of(DIVISOR as u64);
        self.skip = (self.first - first_sample) as usize;
    }

    /// The number of the next output sample.
    ///
    /// Output sample `n` contains the input samples from `5 n` to `5 n + 159`.
    /// Thus its time is that of the input position `5 n + 79.5`.
    #[must_use]
    pub fn next_output(&self) -> u64 {
        self.first / DIVISOR as u64
    }

    /// Adds samples with 8 bits, I and Q in turn, and writes the results at the
    /// end of `output`. The results can contain samples of earlier blocks.
    ///
    /// The function reserves no memory if `output` has sufficient space: one
    /// result for five samples, and one more.
    ///
    /// # Panics
    ///
    /// If `bytes` contains only a part of a sample.
    pub fn process(&mut self, bytes: &[u8], output: &mut Vec<[i32; 2]>) {
        let (samples, rest) = bytes.as_chunks::<2>();
        assert!(rest.is_empty(), "a part of a sample is missing");
        let skip = self.skip.min(samples.len());
        self.skip -= skip;
        for part in samples[skip..].chunks(STEP) {
            self.instructions.run(Convert {
                input: part.as_flattened(),
                output: &mut self.samples,
            });
            let count = (self.samples.len() / 2 + DIVISOR).saturating_sub(LENGTH) / DIVISOR;
            let start = output.len();
            output.resize(start + count, [0; 2]);
            self.instructions.run(Filter {
                filter: &self.filter,
                samples: &self.samples,
                rotation: (self.first % 4) as usize,
                output: &mut output[start..],
            });
            let used = count * DIVISOR;
            self.first += used as u64;
            self.samples.copy_within(2 * used.., 0);
            self.samples.truncate(self.samples.len() - 2 * used);
        }
    }
}

struct Convert<'a> {
    input: &'a [u8],
    output: &'a mut Vec<i16>,
}

impl Kernel for Convert<'_> {
    type Output = ();

    #[inline(always)]
    fn run(self) {
        // The value of zero is 127.5, so this has no rounding error.
        self.output
            .extend(self.input.iter().map(|&x| 2 * i16::from(x) - 255));
    }
}

struct Filter<'a> {
    filter: &'a [[Row; 2]; 4],
    samples: &'a [i16],
    rotation: usize,
    output: &'a mut [[i32; 2]],
}

impl Kernel for Filter<'_> {
    type Output = ();

    #[inline(always)]
    fn run(self) {
        for (n, output) in self.output.iter_mut().enumerate() {
            let samples: &Row = self.samples[2 * n * DIVISOR..][..2 * LENGTH]
                .try_into()
                .expect("the length is constant");
            let [i, q] = &self.filter[(self.rotation + n * DIVISOR) % 4];
            *output = [sum(samples, i), sum(samples, q)];
        }
    }
}

/// The sum of the products. It is always less than 2^31: the sum of the filter
/// values is less than 2^20 (see the test), and a sample is less than 2^8.
#[inline(always)]
fn sum(samples: &Row, filter: &Row) -> i32 {
    samples
        .iter()
        .zip(filter)
        .map(|(&x, &h)| i32::from(x) * i32::from(h))
        .sum()
}

/// Calculates the filter with the window method, for a station at the frequency
/// zero. `wanted` is the amplitude for each frequency, as a part of the sample
/// rate. The filter is complex if this is not the same on the two sides.
fn design(wanted: impl Fn(f64) -> f64) -> [[f64; 2]; LENGTH] {
    /// The number of steps of the integral.
    const STEPS: usize = 2000;
    let edge = (PASS + STOP) / 2.0;
    let centre = (LENGTH - 1) as f64 / 2.0;
    let wanted: Vec<(f64, f64)> = (0..STEPS)
        .map(|n| ((n as f64 + 0.5) / STEPS as f64 * 2.0 - 1.0) * edge)
        .map(|f| (f, wanted(f)))
        .collect();
    std::array::from_fn(|n| {
        let time = n as f64 - centre;
        let window =
            bessel(KAISER * (1.0 - (time / (centre + 0.5)).powi(2)).sqrt()) / bessel(KAISER);
        let step = 2.0 * edge / STEPS as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (f, amplitude) in &wanted {
            let (sin, cos) = (TAU * f * time).sin_cos();
            re += amplitude * cos;
            // The first filter value multiplies the oldest sample, so the sign
            // is the opposite of the usual equation.
            im -= amplitude * sin;
        }
        // The middle of each step is exact for a line, and this factor makes it
        // exact also for the rotation in the step.
        let x = PI * step * time;
        let factor = window * step * x.sin() / x;
        [re * factor, im * factor]
    })
}

/// The modified Bessel function of the first kind and order 0.
fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    let mut n = 1.0;
    while term > sum * 1e-17 {
        term *= (x / (2.0 * n)).powi(2);
        sum += term;
        n += 1.0;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::{DIVISOR, Decimator, LENGTH, PASS, Position, STOP, design};
    use overseer_cpu::Instructions;
    use std::f64::consts::TAU;

    /// A slope of approximately 0.6 dB between the two sides of the station.
    fn slope(f: f64) -> f64 {
        1.0 + 0.4 * (0.5 - f.abs())
    }

    /// Noise that uses all the values of the converter.
    fn noise(samples: usize) -> Vec<u8> {
        let mut state = 1_u32;
        (0..2 * samples)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect()
    }

    /// The reference: the same filter with 64-bit floating-point numbers and
    /// without rounded filter values, directly from the equations.
    fn reference(position: Position, bytes: &[u8]) -> Vec<[f64; 2]> {
        let station = if position == Position::Below {
            -0.25
        } else {
            0.25
        };
        let filter = design(|f| slope(station) / slope(station + f));
        let count = (bytes.len() / 2 - LENGTH) / DIVISOR + 1;
        (0..count)
            .map(|k| {
                let (mut re, mut im) = (0.0, 0.0);
                for (n, [a, b]) in filter.iter().enumerate() {
                    let sample = k * DIVISOR + n;
                    let i = (f64::from(bytes[2 * sample]) - 127.5) / 127.5;
                    let q = (f64::from(bytes[2 * sample + 1]) - 127.5) / 127.5;
                    let (sin, cos) = (-TAU * station * (sample % 4) as f64).sin_cos();
                    let (i, q) = (i * cos - q * sin, i * sin + q * cos);
                    re += i * a - q * b;
                    im += i * b + q * a;
                }
                [re, im]
            })
            .collect()
    }

    #[test]
    fn agrees_with_the_floating_point_reference() {
        let bytes = noise(20_000);
        for position in [Position::Below, Position::Above] {
            let mut decimator = Decimator::new(position, slope);
            let mut output = Vec::new();
            decimator.process(&bytes, &mut output);
            let expected = reference(position, &bytes);
            assert_eq!(output.len(), expected.len());
            let mut largest = 0.0_f64;
            for (a, b) in output.iter().zip(&expected) {
                for part in 0..2 {
                    let error = f64::from(a[part]) * decimator.scale() - b[part];
                    largest = largest.max(error.abs());
                }
            }
            // Only the rounded filter values cause this error (-80 dB).
            assert!(largest < 1e-4, "{largest}");
        }
    }

    #[test]
    fn block_sizes_and_instructions_do_not_change_a_bit() {
        let bytes = noise(30_000);
        let mut expected = Vec::new();
        Decimator::new(Position::Below, slope).process(&bytes, &mut expected);
        for instructions in Instructions::available() {
            for size in [1, 2, 3, 159, 160, 161, 4096, 4097, 30_000] {
                let mut decimator = Decimator::new(Position::Below, slope);
                decimator.instructions = instructions;
                let mut output = Vec::new();
                for block in bytes.chunks(2 * size) {
                    decimator.process(block, &mut output);
                    assert_eq!(decimator.next_output(), output.len() as u64);
                }
                assert!(output == expected, "{instructions:?}, {size} samples");
            }
        }
    }

    #[test]
    fn continues_with_the_correct_numbers_after_a_gap() {
        let bytes = noise(5000);
        let mut all = Vec::new();
        Decimator::new(Position::Below, slope).process(&bytes, &mut all);
        for start in [1001_usize, 1002, 1003, 1004, 1005] {
            let mut decimator = Decimator::new(Position::Below, slope);
            decimator.process(&bytes[..700], &mut Vec::new());
            decimator.restart(start as u64);
            let first = decimator.next_output();
            assert_eq!(first, start.div_ceil(5) as u64);
            let mut output = Vec::new();
            // The first block is shorter than the part that is not necessary.
            decimator.process(&bytes[2 * start..][..2], &mut output);
            decimator.process(&bytes[2 * start + 2..], &mut output);
            assert_eq!(output, all[first as usize..]);
        }
    }

    /// The amplitude of the rounded filter for a distance from the station.
    fn amplitude(decimator: &Decimator, f: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        // Row 0 contains the filter together with the rotation of the station.
        let [i_row, q_row] = &decimator.filter[0];
        for n in 0..LENGTH {
            let (a, b) = (f64::from(i_row[2 * n]), f64::from(q_row[2 * n]));
            let (sin, cos) = (TAU * (f - 0.25) * n as f64).sin_cos();
            re += a * cos - b * sin;
            im += a * sin + b * cos;
        }
        // A sample with the amplitude 127.5 has the value 255.
        re.hypot(im) * decimator.scale() * 255.0
    }

    #[test]
    fn keeps_the_channel_and_removes_the_other_signals() {
        let db = |x: f64| 20.0 * x.log10();
        let decimator = Decimator::new(Position::Below, slope);
        let (mut error, mut leak) = (0.0_f64, -200.0_f64);
        for step in -5000..=5000 {
            let f = f64::from(step) / 10_000.0;
            let result = db(amplitude(&decimator, f));
            if f.abs() <= PASS {
                // The slope of the receiver must not be visible.
                let wanted = db(slope(-0.25) / slope(-0.25 + f));
                error = error.max((result - wanted).abs());
            } else if f.abs() >= STOP {
                leak = leak.max(result);
            }
        }
        assert!(error < 0.002, "{error} dB");
        assert!(leak < -80.0, "{leak} dB");
    }

    #[test]
    fn the_sums_are_not_too_large() {
        for position in [Position::Below, Position::Above] {
            let decimator = Decimator::new(position, slope);
            for row in decimator.filter.iter().flatten() {
                let sum: i64 = row.iter().map(|&x| i64::from(x).abs()).sum();
                assert!(sum * 255 < i64::from(i32::MAX), "{sum}");
                assert!(sum < 1 << 20, "{sum}");
            }
        }
    }
}
