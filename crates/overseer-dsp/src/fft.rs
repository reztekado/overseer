// SPDX-License-Identifier: AGPL-3.0-only

//! The fast Fourier transform, with 64-bit floating-point numbers.

use std::f64::consts::TAU;

use overseer_cpu::{Instructions, Kernel};

/// The transform for one length.
#[derive(Clone, Debug)]
pub struct Fft {
    length: usize,
    /// The factors of all the stages after the first two: 4 values for the
    /// third stage, then 8, and so on.
    cos: Vec<f64>,
    sin: Vec<f64>,
    instructions: Instructions,
}

impl Fft {
    /// Prepares the transform.
    ///
    /// # Panics
    ///
    /// If `length` is not a power of two, or if it is less than 8.
    #[must_use]
    pub fn new(length: usize) -> Self {
        assert!(
            length.is_power_of_two() && length >= 8,
            "the length is not possible"
        );
        let (mut cos, mut sin) = (Vec::new(), Vec::new());
        let mut half = 4;
        while half < length {
            for n in 0..half {
                // Each factor comes directly from its angle, so the errors do
                // not add up.
                let (s, c) = (-TAU * n as f64 / (2 * half) as f64).sin_cos();
                cos.push(c);
                sin.push(s);
            }
            half *= 2;
        }
        Self {
            length,
            cos,
            sin,
            instructions: Instructions::best(),
        }
    }

    /// Calculates `X[k] = sum of x[n] * exp(-2 pi j k n / length)` and puts the
    /// result in the same place. `re` and `im` are the real and the imaginary
    /// parts.
    ///
    /// # Panics
    ///
    /// If `re` or `im` does not have the correct length.
    pub fn transform(&self, re: &mut [f64], im: &mut [f64]) {
        assert!(re.len() == self.length && im.len() == self.length);
        let shift = usize::BITS - self.length.ilog2();
        for n in 0..self.length {
            let other = n.reverse_bits() >> shift;
            if n < other {
                re.swap(n, other);
                im.swap(n, other);
            }
        }
        self.instructions.run(Stages {
            cos: &self.cos,
            sin: &self.sin,
            re,
            im,
        });
    }
}

struct Stages<'a> {
    cos: &'a [f64],
    sin: &'a [f64],
    re: &'a mut [f64],
    im: &'a mut [f64],
}

impl Kernel for Stages<'_> {
    type Output = ();

    #[inline(always)]
    fn run(self) {
        let (re, _) = self.re.as_chunks_mut::<4>();
        let (im, _) = self.im.as_chunks_mut::<4>();
        for (re, im) in re.iter_mut().zip(im) {
            first_stages(re, im);
        }
        let (mut cos, mut sin) = (self.cos, self.sin);
        let mut half = 4;
        while half < self.re.len() {
            let (stage_cos, stage_sin);
            (stage_cos, cos) = cos.split_at(half);
            (stage_sin, sin) = sin.split_at(half);
            let blocks = self.re.chunks_exact_mut(2 * half);
            for (re, im) in blocks.zip(self.im.chunks_exact_mut(2 * half)) {
                let (re_a, re_b) = re.split_at_mut(half);
                let (im_a, im_b) = im.split_at_mut(half);
                stage(stage_cos, stage_sin, re_a, im_a, re_b, im_b);
            }
            half *= 2;
        }
    }
}

/// The stages 1 and 2, which need no multiplication.
#[inline(always)]
fn first_stages(re: &mut [f64; 4], im: &mut [f64; 4]) {
    let [a, b, c, d] = *re;
    let [e, f, g, h] = *im;
    let (sum_re, difference_re) = (a + b, a - b);
    let (sum_im, difference_im) = (e + f, e - f);
    let (other_sum_re, other_difference_re) = (c + d, c - d);
    let (other_sum_im, other_difference_im) = (g + h, g - h);
    *re = [
        sum_re + other_sum_re,
        difference_re + other_difference_im,
        sum_re - other_sum_re,
        difference_re - other_difference_im,
    ];
    *im = [
        sum_im + other_sum_im,
        difference_im - other_difference_re,
        sum_im - other_sum_im,
        difference_im + other_difference_re,
    ];
}

#[inline(always)]
fn stage(
    cos: &[f64],
    sin: &[f64],
    re_a: &mut [f64],
    im_a: &mut [f64],
    re_b: &mut [f64],
    im_b: &mut [f64],
) {
    // The same length for all, so that the compiler can remove the checks.
    let length = cos.len();
    let (sin, re_a, im_a) = (&sin[..length], &mut re_a[..length], &mut im_a[..length]);
    let (re_b, im_b) = (&mut re_b[..length], &mut im_b[..length]);
    for n in 0..length {
        let re = re_b[n] * cos[n] - im_b[n] * sin[n];
        let im = re_b[n] * sin[n] + im_b[n] * cos[n];
        re_b[n] = re_a[n] - re;
        im_b[n] = im_a[n] - im;
        re_a[n] += re;
        im_a[n] += im;
    }
}

#[cfg(test)]
mod tests {
    use super::Fft;
    use overseer_cpu::Instructions;
    use std::f64::consts::TAU;

    fn signal(length: usize) -> (Vec<f64>, Vec<f64>) {
        (0..length as u64)
            .map(|n| {
                let value = |x: u64| ((n * n + x) * 7919 % 2003) as f64 / 1001.0 - 1.0;
                (value(1), value(20))
            })
            .unzip()
    }

    #[test]
    fn agrees_with_the_equation() {
        for length in [8, 16, 64, 1024] {
            let (x_re, x_im) = signal(length);
            let (mut re, mut im) = (x_re.clone(), x_im.clone());
            Fft::new(length).transform(&mut re, &mut im);
            for k in 0..length {
                let (mut sum_re, mut sum_im) = (0.0, 0.0);
                for n in 0..length {
                    let angle = -TAU * (k * n % length) as f64 / length as f64;
                    let (sin, cos) = angle.sin_cos();
                    sum_re += x_re[n] * cos - x_im[n] * sin;
                    sum_im += x_re[n] * sin + x_im[n] * cos;
                }
                let error = (re[k] - sum_re).hypot(im[k] - sum_im);
                assert!(error < 1e-12 * length as f64, "{length} {k} {error}");
            }
        }
    }

    #[test]
    fn instructions_do_not_change_a_bit() {
        let mut fft = Fft::new(4096);
        let mut results = Vec::new();
        for instructions in Instructions::available() {
            fft.instructions = instructions;
            let (mut re, mut im) = signal(4096);
            fft.transform(&mut re, &mut im);
            results.push((re, im));
        }
        assert!(results.iter().all(|result| *result == results[0]));
    }
}
