// SPDX-License-Identifier: AGPL-3.0-only

//! The relation between the left and the right channel.

use overseer_cpu::Instructions;
use overseer_dsp::sums::dot;

use crate::decibels;

/// The powers of a stereo signal, and the relation between its channels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stereo {
    /// The mean of the squares of the left channel.
    pub left: f64,
    /// The mean of the squares of the right channel.
    pub right: f64,
    /// The mean of the products of the left and the right channel.
    pub cross: f64,
}

impl Stereo {
    /// The correlation between the channels. It is 1 for the same signal, 0 for
    /// signals without a relation, and -1 for the same signal with the opposite
    /// polarity. There is no result if one of the channels is silent.
    #[must_use]
    pub fn correlation(&self) -> Option<f64> {
        let power = self.left.sqrt() * self.right.sqrt();
        // A rounding error can give a number that is a little more than 1.
        (power > 0.0).then(|| (self.cross / power).clamp(-1.0, 1.0))
    }

    /// The level of the left channel minus the level of the right channel, in
    /// dB. It is infinite if only one channel is silent.
    #[must_use]
    pub fn balance_db(&self) -> Option<f64> {
        (self.left + self.right > 0.0).then(|| decibels(self.left / self.right))
    }

    /// The power of the mid signal, which is (left + right) / 2.
    #[must_use]
    pub fn mid(&self) -> f64 {
        ((self.left + self.right + 2.0 * self.cross) / 4.0).max(0.0)
    }

    /// The power of the side signal, which is (left - right) / 2.
    #[must_use]
    pub fn side(&self) -> f64 {
        ((self.left + self.right - 2.0 * self.cross) / 4.0).max(0.0)
    }

    /// The level of the side signal minus the level of the mid signal, in dB.
    /// It is minus infinity for the same signal on the two channels.
    #[must_use]
    pub fn side_to_mid_db(&self) -> Option<f64> {
        (self.left + self.right > 0.0).then(|| decibels(self.side() / self.mid()))
    }
}

/// The sums for some samples. Add the sums of more samples to get the result
/// for a longer time.
#[derive(Clone, Copy, Debug, Default)]
pub struct StereoSums {
    left: f64,
    right: f64,
    cross: f64,
    count: u64,
}

impl StereoSums {
    pub fn of(instructions: Instructions, left: &[f64], right: &[f64]) -> Self {
        Self {
            left: dot(instructions, left, left),
            right: dot(instructions, right, right),
            cross: dot(instructions, left, right),
            count: left.len() as u64,
        }
    }

    pub fn add(&mut self, other: &Self) {
        self.left += other.left;
        self.right += other.right;
        self.cross += other.cross;
        self.count += other.count;
    }

    pub fn mean(&self) -> Option<Stereo> {
        let count = self.count as f64;
        (self.count > 0).then_some(Stereo {
            left: self.left / count,
            right: self.right / count,
            cross: self.cross / count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Stereo, StereoSums};
    use overseer_cpu::Instructions;
    use overseer_sim::audio::noise;

    fn measure(left: &[f64], right: &[f64]) -> Stereo {
        StereoSums::of(Instructions::best(), left, right)
            .mean()
            .unwrap()
    }

    #[test]
    fn shows_the_relation_of_known_signals() {
        let a = noise(0.5, 100_000, 1);
        let b = noise(0.5, 100_000, 2);
        let scaled = |factor: f64| a.iter().map(|x| x * factor).collect::<Vec<_>>();

        let same = measure(&a, &a);
        assert!((same.correlation().unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(same.balance_db(), Some(0.0));
        assert_eq!(same.side_to_mid_db(), Some(f64::NEG_INFINITY));

        let opposite = measure(&a, &scaled(-0.5));
        assert!((opposite.correlation().unwrap() + 1.0).abs() < 1e-12);
        assert!((opposite.balance_db().unwrap() - 6.0206).abs() < 1e-4);
        // The side is 0.75 and the mid is 0.25.
        assert!((opposite.side_to_mid_db().unwrap() - 9.5424).abs() < 1e-4);

        let different = measure(&a, &b);
        assert!(different.correlation().unwrap().abs() < 0.01);
        assert!(different.side_to_mid_db().unwrap().abs() < 0.1);
    }

    #[test]
    fn a_silent_channel_has_no_correlation() {
        let a = noise(0.5, 1000, 1);
        let silence = [0.0; 1000];
        let one = measure(&a, &silence);
        assert_eq!(one.correlation(), None);
        assert_eq!(one.balance_db(), Some(f64::INFINITY));
        let none = measure(&silence, &silence);
        assert_eq!(none.balance_db(), None);
        assert_eq!(none.side_to_mid_db(), None);
    }
}
