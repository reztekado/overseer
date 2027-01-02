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

/// The values that show if the reception has strong reflections. All of them are
/// mean values of 10 s or more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reflections {
    /// The AM depth in percent.
    pub am_depth: Interval,
    /// The channel response in percent.
    pub response: Interval,
    /// The reflection gradient in percent for each kHz.
    pub gradient: Interval,
    /// The width in Hz of the frequencies that the modulation reached. Use 0 if it
    /// is not known.
    pub width_hz: f64,
    /// The length of the measurement.
    pub seconds: f64,
}

/// Recommendation ITU-R SM.1268-5, Annex 2, § 2.2, Figure 6: the reflections must be
/// weak, or the measurements of the deviation are not correct.
///
/// This is a condition for the place of the measurement, and not a limit for the
/// station. Noise and other stations can also cause the result
/// [`Verdict::Outside`].
///
/// The result is [`Verdict::NotSure`] if the measurement is too short. Without
/// sufficient modulation, it cannot be [`Verdict::Inside`], because the reflections
/// are not fully visible.
#[must_use]
pub fn reflections(values: &Reflections) -> Verdict {
    /// The recommendation asks for the mean of this time in seconds.
    const SHORTEST_TIME: f64 = 10.0;
    /// Below approximately this width, Figure 7 has a stricter limit for the
    /// gradient. The value comes from the curve in the figure.
    const SMALLEST_WIDTH_HZ: f64 = 115e3;

    if values.seconds.is_nan() || values.seconds < SHORTEST_TIME {
        return Verdict::NotSure;
    }
    let (am_depth, response) = (values.am_depth, values.response);
    // The gradient is only for short delays. The channel response is then more than
    // one half of the AM depth, so this difference is more than zero.
    let difference = Interval {
        lowest: response.lowest - 0.5 * am_depth.highest,
        highest: response.highest - 0.5 * am_depth.lowest,
    };
    let is_long = difference.at_most(0.0, 0.0);
    let gradient = values.gradient.at_most(0.4, 0.4);
    let verdict = match (am_depth.at_most(5.0, 5.0), is_long, gradient) {
        (Verdict::Inside, _, _) | (_, Verdict::Outside, Verdict::Inside) => Verdict::Inside,
        (Verdict::Outside, Verdict::Inside, _) | (Verdict::Outside, _, Verdict::Outside) => {
            Verdict::Outside
        }
        _ => Verdict::NotSure,
    };
    if verdict == Verdict::Inside && values.width_hz < SMALLEST_WIDTH_HZ {
        return Verdict::NotSure;
    }
    verdict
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

    #[test]
    fn the_reflections_follow_the_decision_chart() {
        let verdict = |am_depth, response: f64, gradient: f64| {
            let values = Reflections {
                am_depth,
                response: Interval::new(response, 0.1),
                gradient: Interval::new(gradient, 0.01),
                width_hz: 130e3,
                seconds: 10.0,
            };
            for (change, seconds, width_hz) in [("time", 9.0, 130e3), ("width", 10.0, 100e3)] {
                let result = reflections(&Reflections {
                    seconds,
                    width_hz,
                    ..values
                });
                assert_ne!(result, Inside, "{change}");
                assert!(change == "width" || result == NotSure);
            }
            reflections(&values)
        };
        let depth = Interval::range;
        for (am_depth, response, gradient, expected) in [
            // A small AM depth is sufficient.
            (depth(3.0, 4.9), 1.0, 9.0, Inside),
            // Short delays: the gradient decides.
            (depth(9.0, 10.0), 8.0, 0.38, Inside),
            (depth(9.0, 10.0), 8.0, 0.395, NotSure),
            (depth(9.0, 10.0), 8.0, 0.42, Outside),
            // Long delays: the gradient has no effect.
            (depth(9.0, 10.0), 2.0, 0.1, Outside),
            (depth(9.0, 10.0), 4.8, 0.1, NotSure),
            (depth(9.0, 10.0), 4.8, 0.42, Outside),
            // Noise can be the cause of the AM depth.
            (depth(2.0, 9.0), 1.5, 0.1, NotSure),
            (depth(2.0, 9.0), 1.5, 0.5, NotSure),
            (depth(2.0, 9.0), 5.0, 0.1, Inside),
            (Interval::UNKNOWN, 8.0, 0.1, NotSure),
        ] {
            let result = verdict(am_depth, response, gradient);
            assert_eq!(result, expected, "{am_depth:?} {response} {gradient}");
        }
        let unknown = Reflections {
            am_depth: depth(9.0, 10.0),
            response: Interval::UNKNOWN,
            gradient: Interval::UNKNOWN,
            width_hz: 0.0,
            seconds: 10.0,
        };
        assert_eq!(reflections(&unknown), NotSure);
    }
}
