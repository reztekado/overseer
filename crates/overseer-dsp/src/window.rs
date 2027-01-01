// SPDX-License-Identifier: AGPL-3.0-only

//! Window functions. Each window is symmetrical around the position 0. It
//! starts at the position -1 and stops at the position 1.

use std::f64::consts::PI;

/// The Kaiser window. A larger `shape` gives lower side lobes and a wider main
/// lobe.
#[must_use]
pub fn kaiser(shape: f64, position: f64) -> f64 {
    bessel(shape * (1.0 - position * position).max(0.0).sqrt()) / bessel(shape)
}

/// The Blackman-Harris window with 4 terms. Its side lobes are at -92 dB.
#[must_use]
pub fn blackman_harris(position: f64) -> f64 {
    cosines(&[0.358_75, 0.488_29, 0.141_28, 0.011_68], position)
}

/// The Hann window.
#[must_use]
pub fn hann(position: f64) -> f64 {
    cosines(&[0.5, 0.5], position)
}

/// A window with a flat top. The spectrum of a sine tone then has the correct
/// level, also if its frequency is between two lines. The error is not more
/// than 0.01 dB.
#[must_use]
pub fn flat_top(position: f64) -> f64 {
    let terms = [
        0.215_578_95,
        0.416_631_58,
        0.277_263_158,
        0.083_578_947,
        0.006_947_368,
    ];
    cosines(&terms, position)
}

fn cosines(terms: &[f64], position: f64) -> f64 {
    terms
        .iter()
        .enumerate()
        .map(|(n, term)| term * (PI * n as f64 * position).cos())
        .sum()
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
    use super::{blackman_harris, flat_top, hann, kaiser};

    #[test]
    fn has_the_correct_values_at_the_centre_and_at_the_ends() {
        check(hann, 0.0);
        check(blackman_harris, 6e-5);
        check(flat_top, -0.000_421);
        // 1 / I0(5), from a table of the Bessel function.
        check(|x| kaiser(5.0, x), 1.0 / 27.239_871_823_604_44);
    }

    fn check(window: impl Fn(f64) -> f64, end: f64) {
        assert!((window(0.0) - 1.0).abs() < 1e-8);
        assert!((window(1.0) - end).abs() < 1e-7, "{}", window(1.0));
        assert_eq!(window(0.3), window(-0.3));
    }
}
