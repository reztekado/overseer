// SPDX-License-Identifier: AGPL-3.0-only

//! Compares the measurements with the limits.
//!
//! [`itu`] and [`anatel`] contain the limits for FM stations. Each function
//! needs an [`Interval`], because a result without an uncertainty is not
//! sufficient: near a limit, the answer is [`Verdict::NotSure`].

pub mod anatel;
pub mod itu;

use std::iter::Sum;

/// The result of a comparison with a limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// All the possible values are in the limit.
    Inside,
    /// The measurement cannot give an answer.
    NotSure,
    /// All the possible values are out of the limit.
    Outside,
}

/// The range that contains the real value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    lowest: f64,
    highest: f64,
}

impl Interval {
    /// For a value that is not available or not reliable. Its verdict is always
    /// [`Verdict::NotSure`].
    pub const UNKNOWN: Self = Self {
        lowest: f64::NEG_INFINITY,
        highest: f64::INFINITY,
    };

    /// A measured value. The real value is not more than `uncertainty` from it.
    /// If one of the two is not a number, the result is [`UNKNOWN`](Self::UNKNOWN).
    #[must_use]
    pub fn new(value: f64, uncertainty: f64) -> Self {
        if value.is_nan() || uncertainty.is_nan() {
            return Self::UNKNOWN;
        }
        Self {
            lowest: value - uncertainty.abs(),
            highest: value + uncertainty.abs(),
        }
    }

    /// A value that is between two other values. If one of the two is not a number,
    /// the result is [`UNKNOWN`](Self::UNKNOWN).
    #[must_use]
    pub fn range(a: f64, b: f64) -> Self {
        if a.is_nan() || b.is_nan() {
            return Self::UNKNOWN;
        }
        Self {
            lowest: a.min(b),
            highest: a.max(b),
        }
    }

    /// The same range without an upper end, if the measurement does not include all
    /// the parts of a sum.
    #[must_use]
    pub fn or_more(self) -> Self {
        Self {
            highest: f64::INFINITY,
            ..self
        }
    }

    /// A peak deviation in Hz, with the accuracy that Recommendation ITU-R
    /// SM.1268-5, Table 3 asks for: 2 kHz up to 80 kHz, and 5 % above. This is
    /// only correct if the reception agrees with § 2 of its Annex 2.
    #[must_use]
    pub fn deviation(hz: f64) -> Self {
        Self::new(hz, if hz <= 80e3 { 2e3 } else { 0.05 * hz })
    }

    /// An MPX power in dBr, with the accuracy of Table 4 of the same
    /// recommendation: 0.2 dB from -2 to +2 dBr, and 0.4 dB for other values.
    #[must_use]
    pub fn mpx_power(dbr: f64) -> Self {
        Self::new(dbr, if dbr.abs() <= 2.0 { 0.2 } else { 0.4 })
    }

    /// Compares with a maximum. If it is not known which of two limits applies,
    /// give the two: the values between them are not sure.
    fn at_most(self, strict: f64, loose: f64) -> Verdict {
        if self.highest <= strict {
            Verdict::Inside
        } else if self.lowest > loose {
            Verdict::Outside
        } else {
            Verdict::NotSure
        }
    }

    /// Compares with a minimum and a maximum.
    fn between(self, minimum: f64, maximum: f64) -> Verdict {
        if self.lowest >= minimum && self.highest <= maximum {
            Verdict::Inside
        } else if self.highest < minimum || self.lowest > maximum {
            Verdict::Outside
        } else {
            Verdict::NotSure
        }
    }

    /// The distance from zero.
    fn absolute(self) -> Self {
        Self {
            lowest: self.lowest.max(-self.highest).max(0.0),
            highest: self.highest.max(-self.lowest),
        }
    }
}

impl Sum for Interval {
    /// The sum of the values. All of them can have their largest error at the same
    /// time.
    fn sum<I: Iterator<Item = Self>>(intervals: I) -> Self {
        intervals.fold(Self::new(0.0, 0.0), |sum, x| Self {
            lowest: sum.lowest + x.lowest,
            highest: sum.highest + x.highest,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Interval, Verdict::*};

    #[test]
    fn a_sum_has_all_the_errors() {
        let sum: Interval = [Interval::new(4.0, 1.0), Interval::range(5.0, 3.0)]
            .into_iter()
            .sum();
        assert_eq!(sum, Interval::range(6.0, 10.0));
        assert_eq!(sum.at_most(10.0, 10.0), Inside);
        assert_eq!(sum.or_more().at_most(10.0, 10.0), NotSure);
        assert_eq!(sum.or_more().at_most(5.0, 5.0), Outside);
        let none: Interval = std::iter::empty().sum();
        assert_eq!(none, Interval::new(0.0, 0.0));
        assert_eq!(Interval::range(f64::NAN, 1.0), Interval::UNKNOWN);
    }

    #[test]
    fn a_value_near_a_maximum_is_not_sure() {
        for (value, expected) in [
            (8.0, Inside),
            (9.0, Inside),
            (9.1, NotSure),
            (10.0, NotSure),
            (21.0, NotSure),
            (21.1, Outside),
        ] {
            let verdict = Interval::new(value, 1.0).at_most(10.0, 20.0);
            assert_eq!(verdict, expected, "{value}");
        }
    }

    #[test]
    fn a_range_has_two_sides() {
        for (value, expected) in [
            (6.9, Outside),
            (7.0, NotSure),
            (8.9, NotSure),
            (9.0, Inside),
            (11.0, Inside),
            (11.1, NotSure),
            (13.1, Outside),
        ] {
            let verdict = Interval::new(value, 1.0).between(8.0, 12.0);
            assert_eq!(verdict, expected, "{value}");
        }
    }

    #[test]
    fn the_sign_of_an_error_has_no_effect() {
        for (value, expected) in [(0.0, Inside), (9.5, NotSure), (12.0, Outside)] {
            for value in [value, -value] {
                let verdict = Interval::new(value, 1.0).absolute().at_most(10.0, 10.0);
                assert_eq!(verdict, expected, "{value}");
            }
        }
    }

    #[test]
    fn an_unknown_value_is_never_sure() {
        for interval in [
            Interval::UNKNOWN,
            Interval::new(f64::NAN, 1.0),
            Interval::new(1.0, f64::NAN),
            Interval::new(1.0, f64::INFINITY),
        ] {
            assert_eq!(interval.at_most(1.0, 1.0), NotSure);
            assert_eq!(interval.between(-1.0, 1.0), NotSure);
            assert_eq!(interval.absolute().at_most(1.0, 1.0), NotSure);
        }
    }
}
