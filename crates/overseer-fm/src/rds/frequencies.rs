// SPDX-License-Identifier: AGPL-3.0-only

//! The lists of alternative frequencies: standard IEC 62106-2, 7.5.

use std::collections::BTreeMap;

const FILLER: u16 = 205;
/// This code and the codes after it give the number of frequencies.
const COUNT: u16 = 224;
const LARGEST_COUNT: u16 = COUNT + 25;
/// The next code is for the LF or MF range.
const LF_MF: u16 = 250;

/// The frequency of a transmitter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Frequency {
    /// An FM frequency in units of 100 kHz: 1045 is 104.5 MHz.
    Fm(u16),
    /// The code of an LF or MF frequency. Refer to [`khz`](Self::khz).
    LfMf(u8),
}

impl Frequency {
    /// An FM frequency from its code with 9 bits. The codes from 256 are for the
    /// frequencies below 88.1 MHz.
    #[must_use]
    pub fn fm(code: u16) -> Option<Self> {
        match code {
            1..=204 => Some(Self::Fm(875 + code)),
            257..=496 => Some(Self::Fm(640 + code - 256)),
            _ => None,
        }
    }

    /// The frequency in kHz. The LF and MF codes are different in the ITU region 2
    /// (the Americas). The result is `None` for a code that is not assigned.
    #[must_use]
    pub fn khz(self, region_2: bool) -> Option<u32> {
        match self {
            Self::Fm(frequency) => Some(100 * u32::from(frequency)),
            Self::LfMf(code @ 16..=133) if region_2 => Some(530 + 10 * (u32::from(code) - 16)),
            Self::LfMf(code @ 1..=15) if !region_2 => Some(144 + 9 * u32::from(code)),
            Self::LfMf(code @ 16..=135) if !region_2 => Some(531 + 9 * (u32::from(code) - 16)),
            Self::LfMf(_) => None,
        }
    }
}

/// One frequency of a list of method B.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alternative {
    /// The frequency.
    pub frequency: Frequency,
    /// If it is `true`, this transmitter can have a different regional programme.
    pub is_regional: bool,
}

/// The alternative frequencies that a station sends.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alternatives {
    /// The list of method A. It is empty if the station tells that it has no
    /// alternative frequency.
    pub list: Option<Vec<Frequency>>,
    /// The lists of method B, for each transmitter of the network.
    pub transmitters: BTreeMap<Frequency, Vec<Alternative>>,
}

/// Collects the pairs of codes.
#[derive(Clone, Debug, Default)]
pub struct Collector {
    /// The number of frequencies in the list, or 0 before its start.
    count: usize,
    first: u16,
    pairs: Vec<[u16; 2]>,
}

impl Collector {
    /// Discards a list that is not complete. Call this if a pair is missing.
    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// Adds a pair, and changes `result` after the last pair of a list.
    pub fn add(&mut self, [a, b]: [u16; 2], result: &mut Alternatives) {
        if a == COUNT {
            self.count = 0;
            *result = Alternatives {
                list: Some(Vec::new()),
                ..Alternatives::default()
            };
            return;
        }
        if (COUNT..=LARGEST_COUNT).contains(&a) {
            self.count = usize::from(a - COUNT);
            self.first = b;
            self.pairs.clear();
        } else if self.count == 0 {
            return;
        } else {
            self.pairs.push([a, b]);
        }
        let in_pairs = self.pairs.iter().map(|&[a, b]| match (a, b) {
            (LF_MF, _) | (_, FILLER) | (FILLER, _) => 1,
            _ => 2,
        });
        let count = 1 + in_pairs.sum::<usize>();
        if count < self.count {
            return;
        }
        if count == self.count {
            self.finish(result);
        }
        self.count = 0;
    }

    fn finish(&self, result: &mut Alternatives) {
        let first = self.first;
        // In method B, each pair contains the frequency of the transmitter.
        let is_method_b = !self.pairs.is_empty()
            && self
                .pairs
                .iter()
                .all(|pair| pair[0] != LF_MF && pair.contains(&first));
        if let (true, Some(tuned)) = (is_method_b, Frequency::fm(first)) {
            let list = result.transmitters.entry(tuned).or_default();
            for &[a, b] in &self.pairs {
                let (Some(a), Some(b)) = (Frequency::fm(a), Frequency::fm(b)) else {
                    continue;
                };
                let alternative = Alternative {
                    frequency: if a == tuned { b } else { a },
                    is_regional: a > b,
                };
                // A station can divide a long list, so the parts come together here.
                if !list.contains(&alternative) {
                    list.push(alternative);
                }
            }
            result.list = None;
            return;
        }
        let pairs = self.pairs.iter().flat_map(|&[a, b]| match a {
            LF_MF => [u8::try_from(b).ok().map(Frequency::LfMf), None],
            _ => [Frequency::fm(a), Frequency::fm(b)],
        });
        let first = [Frequency::fm(first)].into_iter();
        *result = Alternatives {
            list: Some(first.chain(pairs).flatten().collect()),
            ..Alternatives::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::{Alternatives, Collector, Frequency};

    /// The code of an FM frequency in units of 100 kHz.
    fn code(frequency: u16) -> u16 {
        frequency - 875
    }

    fn collect(pairs: &[[u16; 2]]) -> Alternatives {
        let (mut collector, mut result) = (Collector::default(), Alternatives::default());
        for &pair in pairs {
            collector.add(pair, &mut result);
        }
        result
    }

    #[test]
    fn the_codes_are_correct() {
        for (code, expected) in [
            (0, None),
            (1, Some(876)),
            (204, Some(1079)),
            (205, None),
            (256, None),
            (257, Some(641)),
            (376, Some(760)),
            (496, Some(880)),
            (497, None),
        ] {
            assert_eq!(Frequency::fm(code), expected.map(Frequency::Fm), "{code}");
        }
        for (code, region_2, expected) in [
            (1, false, Some(153)),
            (15, false, Some(279)),
            (16, false, Some(531)),
            (135, false, Some(1602)),
            (1, true, None),
            (16, true, Some(530)),
            (133, true, Some(1700)),
            (134, true, None),
        ] {
            assert_eq!(Frequency::LfMf(code).khz(region_2), expected, "{code}");
        }
    }

    #[test]
    fn method_a_has_one_list() {
        use Frequency::{Fm, LfMf};
        let [a, b, c, d, e] = [893, 995, 1017, 888, 1026].map(code);
        for (pairs, expected) in [
            (
                vec![[229, a], [b, c], [d, e]],
                vec![Fm(893), Fm(995), Fm(1017), Fm(888), Fm(1026)],
            ),
            (
                vec![[228, a], [b, c], [d, 205]],
                vec![Fm(893), Fm(995), Fm(1017), Fm(888)],
            ),
            (
                vec![[228, a], [b, c], [250, 20]],
                vec![Fm(893), Fm(995), Fm(1017), LfMf(20)],
            ),
            (vec![[225, a]], vec![Fm(893)]),
            (vec![[224, 205]], vec![]),
        ] {
            let result = collect(&pairs);
            assert_eq!(result.list, Some(expected));
            assert!(result.transmitters.is_empty());
        }
        // The start is missing, or the list is not complete.
        assert_eq!(collect(&[[b, c], [d, e]]), Alternatives::default());
        assert_eq!(collect(&[[229, a], [b, c]]), Alternatives::default());
    }

    #[test]
    fn method_b_has_a_list_for_each_transmitter() {
        let [a, b, c, d] = [995, 893, 1009, 1048].map(code);
        let result = collect(&[[231, a], [b, a], [a, c], [d, a], [227, b], [b, a]]);
        assert_eq!(result.list, None);
        let list = |frequency| -> Vec<_> {
            let list = &result.transmitters[&Frequency::Fm(frequency)];
            list.iter().map(|x| (x.frequency, x.is_regional)).collect()
        };
        assert_eq!(
            list(995),
            [
                (Frequency::Fm(893), false),
                (Frequency::Fm(1009), false),
                (Frequency::Fm(1048), true)
            ]
        );
        assert_eq!(list(893), [(Frequency::Fm(995), false)]);
    }
}
