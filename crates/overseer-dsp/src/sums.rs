// SPDX-License-Identifier: AGPL-3.0-only

//! Sums of many samples.
//!
//! Each sum has eight parts, which the processor calculates at the same time.
//! The sequence of the operations is always the same, so each processor gives
//! the same result.

use overseer_cpu::{Instructions, Kernel};

const LANES: usize = 8;

/// The sum of the products of two signals with the same length.
///
/// # Panics
///
/// If the lengths are different.
#[must_use]
pub fn dot(instructions: Instructions, a: &[f64], b: &[f64]) -> f64 {
    assert_eq!(a.len(), b.len(), "the two signals have different lengths");
    instructions.run(Dot { a, b })
}

struct Dot<'a> {
    a: &'a [f64],
    b: &'a [f64],
}

impl Kernel for Dot<'_> {
    type Output = f64;
    const AVX512: bool = true;

    #[inline(always)]
    fn run(self) -> f64 {
        dot_inline(self.a, self.b)
    }
}

/// The same as [`dot`], for use in a loop of a different [`Kernel`].
#[inline(always)]
pub(crate) fn dot_inline(a: &[f64], b: &[f64]) -> f64 {
    let (a, a_rest) = a.as_chunks::<LANES>();
    let (b, b_rest) = b.as_chunks::<LANES>();
    let mut sums = [0.0; LANES];
    for (a, b) in a.iter().zip(b) {
        for lane in 0..LANES {
            sums[lane] += a[lane] * b[lane];
        }
    }
    let rest: f64 = a_rest.iter().zip(b_rest).map(|(a, b)| a * b).sum();
    add(sums) + rest
}

/// The sum and the largest magnitude of the samples.
#[must_use]
pub fn sum_and_peak(instructions: Instructions, samples: &[f64]) -> (f64, f64) {
    instructions.run(SumAndPeak(samples))
}

struct SumAndPeak<'a>(&'a [f64]);

impl Kernel for SumAndPeak<'_> {
    type Output = (f64, f64);
    const AVX512: bool = true;

    #[inline(always)]
    fn run(self) -> (f64, f64) {
        let (chunks, rest) = self.0.as_chunks::<LANES>();
        let (mut sums, mut peaks) = ([0.0; LANES], [0.0; LANES]);
        for chunk in chunks {
            for lane in 0..LANES {
                sums[lane] += chunk[lane];
                peaks[lane] = larger(peaks[lane], chunk[lane].abs());
            }
        }
        let peak = peaks.into_iter().fold(0.0, larger);
        (
            add(sums) + rest.iter().sum::<f64>(),
            rest.iter().fold(peak, |peak, x| larger(peak, x.abs())),
        )
    }
}

/// One instruction on the processor. `f64::max` needs more, because it has a
/// rule for values that are not numbers.
#[inline(always)]
fn larger(a: f64, b: f64) -> f64 {
    if a > b { a } else { b }
}

#[inline(always)]
fn add(sums: [f64; LANES]) -> f64 {
    let [a, b, c, d, e, f, g, h] = sums;
    ((a + b) + (c + d)) + ((e + f) + (g + h))
}

#[cfg(test)]
mod tests {
    use super::{dot, sum_and_peak};
    use overseer_cpu::Instructions;

    #[test]
    fn agrees_with_the_simple_sums_for_each_length() {
        // Whole numbers, so that no sum has a rounding error.
        let a: Vec<f64> = (0..50).map(|n| f64::from(n * 37 % 101 - 50)).collect();
        let b: Vec<f64> = (0..50).map(|n| f64::from(n * 53 % 97 - 48)).collect();
        for instructions in Instructions::available() {
            for length in 0..=50 {
                let (a, b) = (&a[..length], &b[..length]);
                let product: f64 = a.iter().zip(b).map(|(a, b)| a * b).sum();
                assert_eq!(dot(instructions, a, b), product);
                let peak = a.iter().fold(0.0, |peak: f64, x| peak.max(x.abs()));
                let sum: f64 = a.iter().sum();
                assert_eq!(sum_and_peak(instructions, a), (sum, peak));
            }
        }
    }
}
