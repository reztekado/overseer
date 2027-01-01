// SPDX-License-Identifier: AGPL-3.0-only

//! Audio signals for tests.

use std::f64::consts::TAU;

/// Sine tones with the same frequency, one after the other. The phase
/// continues from one tone to the next.
///
/// `tones` contains the level and the duration of each tone. The level is the
/// peak in dBFS, and the duration is in seconds.
#[must_use]
pub fn tones(sample_rate: u32, frequency_hz: f64, tones: &[(f64, f64)]) -> Vec<f64> {
    let rate = f64::from(sample_rate);
    let mut samples = Vec::new();
    for &(level_db, seconds) in tones {
        let amplitude = 10_f64.powf(level_db / 20.0);
        let count = (seconds * rate).round() as usize;
        let start = samples.len();
        samples.extend((start..start + count).map(|n| {
            // Only the part of the turn, so that the error does not become
            // larger with the time.
            let turn = (n as f64 * frequency_hz / rate).fract();
            amplitude * (TAU * turn).sin()
        }));
    }
    samples
}

/// White noise with a uniform distribution between `-amplitude` and
/// `amplitude`. The same `seed` gives the same noise.
#[must_use]
pub fn noise(amplitude: f64, samples: usize, seed: u64) -> Vec<f64> {
    let mut state = seed;
    (0..samples)
        .map(|_| {
            // The generator SplitMix64, which is in the public domain.
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut x = state;
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            x ^= x >> 31;
            // 53 bits, which is the precision of the result.
            amplitude * ((x >> 11) as f64 / (1_u64 << 52) as f64 - 1.0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{noise, tones};

    #[test]
    fn tones_have_the_correct_level_and_duration() {
        let samples = tones(48_000, 1000.0, &[(-20.0, 0.5), (0.0, 0.25)]);
        assert_eq!(samples.len(), 36_000);
        let peak = |part: &[f64]| part.iter().fold(0.0_f64, |a, x| a.max(x.abs()));
        assert!((peak(&samples[..24_000]) - 0.1).abs() < 1e-12);
        assert!((peak(&samples[24_000..]) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn noise_has_the_correct_power() {
        let samples = noise(0.5, 1_000_000, 1);
        let power = samples.iter().map(|x| x * x).sum::<f64>() / 1e6;
        assert!((power / (0.25 / 3.0) - 1.0).abs() < 0.005, "{power}");
        assert!(samples.iter().all(|x| x.abs() <= 0.5));
    }
}
