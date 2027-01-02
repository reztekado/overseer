// SPDX-License-Identifier: AGPL-3.0-only

//! The limits of Anatel, the Brazilian agency, for FM stations on air.
//!
//! The source is [Ato nº 8104 of 10 June 2022][ato], Anexo I, with the changes of
//! Ato nº 17277 of 13 December 2023. It applies to FM, community radio and the
//! other services with FM. Ato nº 6554 of 2020 is for the certification of
//! transmitters, and not for stations.
//!
//! Anatel has no limit for the MPX power.
//!
//! [ato]: https://informacoes.anatel.gov.br/legislacao/atos-de-requisitos-tecnicos-de-gestao-do-espectro/2022/1687-ato-8104

use crate::{Interval, Verdict};

/// The modulation of 100 % in Hz.
const FULL_HZ: f64 = 75e3;
/// 110 %, for stereo with a secondary channel, for example RDS.
const FULL_WITH_SECONDARY_HZ: f64 = 82.5e3;

/// The difference between the carrier and its nominal frequency, in Hz. Item
/// 1.1.2: not more than 2000 Hz.
#[must_use]
pub fn carrier(error_hz: Interval) -> Verdict {
    error_hz.absolute().at_most(2000.0, 2000.0)
}

/// The deviation that more than 15 peaks reach in one minute, in Hz. Item 2.2:
/// the frequent peaks are not more than 100 %. Item 1.1.8 e): in stereo with a
/// secondary channel from 53 to 99 kHz, the peaks can reach 110 %.
///
/// `secondary` tells if the station has stereo and such a channel. If it is
/// `None`, a value between the two limits is not sure.
#[must_use]
pub fn deviation(frequent_peak_hz: Interval, secondary: Option<bool>) -> Verdict {
    let (strict, loose) = match secondary {
        Some(false) => (FULL_HZ, FULL_HZ),
        Some(true) => (FULL_WITH_SECONDARY_HZ, FULL_WITH_SECONDARY_HZ),
        None => (FULL_HZ, FULL_WITH_SECONDARY_HZ),
    };
    frequent_peak_hz.at_most(strict, loose)
}

/// The sum of the deviations of all the secondary channels, in Hz. Item 1.1.8 c):
/// not more than 20 % in stereo, and 30 % in mono.
#[must_use]
pub fn secondary_channels(sum_hz: Interval, stereo: bool) -> Verdict {
    let limit = if stereo { 0.2 } else { 0.3 } * FULL_HZ;
    sum_hz.at_most(limit, limit)
}

/// The sum of the deviations of the secondary channels above 75 kHz, in Hz. Item
/// 1.1.8 d): not more than 10 %.
#[must_use]
pub fn secondary_channels_above_75_khz(sum_hz: Interval) -> Verdict {
    sum_hz.at_most(0.1 * FULL_HZ, 0.1 * FULL_HZ)
}

/// The deviation that the pilot of a stereo station causes, in Hz. Item 1.1.7
/// b): from 8 % to 10 %.
#[must_use]
pub fn pilot_deviation(hz: Interval) -> Verdict {
    hz.between(0.08 * FULL_HZ, 0.1 * FULL_HZ)
}

/// The frequency of the pilot in Hz. Item 1.1.7 b): 19 000 Hz ± 2 Hz.
#[must_use]
pub fn pilot_frequency(hz: Interval) -> Verdict {
    hz.between(18_998.0, 19_002.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;

    #[test]
    fn the_deviation_limit_depends_on_the_secondary_channel() {
        for (khz, without, unknown, with) in [
            (73.0, Inside, Inside, Inside),
            (74.0, NotSure, NotSure, Inside),
            (78.0, Outside, NotSure, Inside),
            (82.0, Outside, NotSure, NotSure),
            (86.0, Outside, NotSure, NotSure),
            (87.0, Outside, Outside, Outside),
        ] {
            let result = |secondary| deviation(Interval::deviation(khz * 1e3), secondary);
            assert_eq!(result(Some(false)), without, "{khz}");
            assert_eq!(result(None), unknown, "{khz}");
            assert_eq!(result(Some(true)), with, "{khz}");
        }
    }

    #[test]
    fn the_sum_of_the_secondary_channels_has_two_limits() {
        for (hz, stereo, mono, above) in [
            (7400.0, Inside, Inside, Inside),
            (7600.0, Inside, Inside, Outside),
            (14_990.0, Inside, Inside, Outside),
            (15_005.0, NotSure, Inside, Outside),
            (15_100.0, Outside, Inside, Outside),
            (22_600.0, Outside, Outside, Outside),
        ] {
            let sum = Interval::new(hz, 10.0);
            assert_eq!(secondary_channels(sum, true), stereo, "{hz}");
            assert_eq!(secondary_channels(sum, false), mono, "{hz}");
            assert_eq!(secondary_channels_above_75_khz(sum), above, "{hz}");
        }
    }

    #[test]
    fn the_limits_are_those_of_the_act() {
        for (hz, expected) in [(-1999.0, Inside), (2000.0, NotSure), (-2002.0, Outside)] {
            assert_eq!(carrier(Interval::new(hz, 1.0)), expected, "{hz}");
        }
        for (hz, expected) in [(5990.0, Outside), (6750.0, Inside), (7510.0, Outside)] {
            assert_eq!(pilot_deviation(Interval::new(hz, 1.0)), expected, "{hz}");
        }
        for (hz, expected) in [(18_997.9, Outside), (19_001.9, Inside), (19_002.1, Outside)] {
            assert_eq!(pilot_frequency(Interval::new(hz, 0.01)), expected, "{hz}");
        }
    }
}
