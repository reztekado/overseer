// SPDX-License-Identifier: AGPL-3.0-only

//! The limits of the ITU for FM stations.

use crate::{Interval, Verdict};

/// The samples can be above this deviation in kHz only for a very short time:
/// 75 kHz and the uncertainty of 2 kHz.
pub const DEVIATION_KHZ: usize = 77;

/// The largest part of the samples above [`DEVIATION_KHZ`].
const LARGEST_PART: f64 = 1e-6;

/// The shortest time for a measurement in seconds: Recommendation ITU-R
/// SM.1268-5, Annex 2, § 1.4.
const SHORTEST_TIME: f64 = 15.0 * 60.0;

/// The difference between the carrier and its nominal frequency, in Hz.
///
/// Recommendation ITU-R SM.1045-1, Table 1: 2 kHz, or 3 kHz for a power of 50 W
/// or less. The power is not known here, so a value between the two limits is
/// not sure.
#[must_use]
pub fn carrier(error_hz: Interval) -> Verdict {
    error_hz.absolute().at_most(2000.0, 3000.0)
}

/// The maximum deviation of 75 kHz, with the method of Recommendation ITU-R
/// SM.1268-5, Annex 2, § 4.
///
/// `part` is the part of the samples above [`DEVIATION_KHZ`], from 0 to 1.
/// `seconds` is the length of the measurement. A time of less than 15 minutes
/// can only show that the station is out of the limit: the part is too large
/// even if the remaining time has no such samples.
///
/// The result is only correct if the reception agrees with § 2 of Annex 2. If
/// you do not know this, the verdict is [`Verdict::NotSure`].
#[must_use]
pub fn deviation(part: f64, seconds: f64) -> Verdict {
    if part * (seconds / SHORTEST_TIME).min(1.0) > LARGEST_PART {
        Verdict::Outside
    } else if seconds >= SHORTEST_TIME && part <= LARGEST_PART {
        Verdict::Inside
    } else {
        Verdict::NotSure
    }
}

/// The largest MPX power of 60 s, in dBr. Recommendation ITU-R BS.412-9,
/// § 2.5.1: not more than 0 dBr in each interval of 60 s.
///
/// `seconds` is the length of the measurement. In less than 15 minutes, it can
/// only show that the station is out of the limit.
#[must_use]
pub fn mpx_power(dbr: Interval, seconds: f64) -> Verdict {
    match dbr.at_most(0.0, 0.0) {
        Verdict::Inside if seconds < SHORTEST_TIME => Verdict::NotSure,
        verdict => verdict,
    }
}

/// The deviation that the pilot of a stereo station causes, in Hz.
/// Recommendation ITU-R BS.450-4, § 2.2.2.4: from 8 % to 10 % of 75 kHz.
#[must_use]
pub fn pilot_deviation(hz: Interval) -> Verdict {
    hz.between(6000.0, 7500.0)
}

/// The frequency of the pilot in Hz. Recommendation ITU-R BS.450-4, § 2.2.2:
/// exactly one half of the subcarrier of 38 kHz ± 4 Hz.
#[must_use]
pub fn pilot_frequency(hz: Interval) -> Verdict {
    hz.between(18_998.0, 19_002.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;

    #[test]
    fn the_deviation_needs_15_minutes() {
        for (part, seconds, expected) in [
            (0.0, 899.0, NotSure),
            (0.0, 900.0, Inside),
            (1e-6, 900.0, Inside),
            (1.1e-6, 900.0, Outside),
            (1.1e-6, 3600.0, Outside),
            // 90 s are one tenth of the time.
            (9e-6, 90.0, NotSure),
            (1.1e-5, 90.0, Outside),
            (f64::NAN, 900.0, NotSure),
        ] {
            assert_eq!(deviation(part, seconds), expected, "{part} {seconds}");
        }
    }

    #[test]
    fn the_limits_are_those_of_the_recommendations() {
        for (hz, expected) in [(-1900.0, Inside), (2500.0, NotSure), (-3100.0, Outside)] {
            assert_eq!(carrier(Interval::new(hz, 10.0)), expected, "{hz}");
        }
        for (dbr, seconds, expected) in [
            (-0.3, 900.0, Inside),
            (-0.3, 899.0, NotSure),
            (0.1, 900.0, NotSure),
            (0.3, 60.0, Outside),
        ] {
            let result = mpx_power(Interval::mpx_power(dbr), seconds);
            assert_eq!(result, expected, "{dbr} {seconds}");
        }
        for (hz, expected) in [(5990.0, Outside), (6750.0, Inside), (7510.0, Outside)] {
            assert_eq!(pilot_deviation(Interval::new(hz, 1.0)), expected, "{hz}");
        }
        for (hz, expected) in [(18_997.9, Outside), (19_001.9, Inside), (19_002.1, Outside)] {
            assert_eq!(pilot_frequency(Interval::new(hz, 0.01)), expected, "{hz}");
        }
    }
}
