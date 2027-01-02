// SPDX-License-Identifier: AGPL-3.0-only

//! The gates and the loudness range.
//!
//! The integrated loudness obeys Recommendation ITU-R BS.1770-6, Annex 1. The
//! loudness range obeys EBU Tech 3342, version 4.

use crate::decibels;
use crate::last::Last;

/// The values of the first gate, in LUFS.
const ABSOLUTE_GATE: f64 = -70.0;
/// The largest loudness that has its own class, in LUFS.
const LARGEST: f64 = 30.0;
/// The number of classes for 1 LU.
const CLASSES: f64 = 100.0;

/// The loudness of a weighted power.
pub fn lufs(power: f64) -> f64 {
    -0.691 + decibels(power)
}

/// The power of all the blocks above the first gate, in classes of 0.01 LU.
///
/// The memory does not increase with the duration. Each class contains the exact
/// sum of its powers. Thus the gates have an error only for the blocks that are
/// less than 0.01 LU from the relative gate.
#[derive(Clone, Debug)]
pub struct Blocks {
    classes: Vec<Class>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Class {
    power: f64,
    count: u64,
}

impl Class {
    fn with(self, other: &Self) -> Self {
        Self {
            power: self.power + other.power,
            count: self.count + other.count,
        }
    }

    fn mean(self) -> f64 {
        self.power / self.count as f64
    }
}

impl Blocks {
    pub fn new() -> Self {
        let classes = ((LARGEST - ABSOLUTE_GATE) * CLASSES) as usize;
        Self {
            classes: vec![Class::default(); classes],
        }
    }

    /// Adds the power of one block.
    pub fn add(&mut self, power: f64) {
        let loudness = lufs(power);
        if loudness > ABSOLUTE_GATE {
            let index = ((loudness - ABSOLUTE_GATE) * CLASSES) as usize;
            let last = self.classes.len() - 1;
            let class = &mut self.classes[index.min(last)];
            *class = class.with(&Class { power, count: 1 });
        }
    }

    /// The classes above the relative gate. `gate_db` is the distance of the
    /// gate from the loudness of all the blocks.
    fn gated(&self, gate_db: f64) -> impl Iterator<Item = &Class> + Clone {
        let all = self.classes.iter().fold(Class::default(), Class::with);
        let gate = all.mean() * 10_f64.powf(gate_db / 10.0);
        self.classes
            .iter()
            .filter(move |class| class.count > 0 && class.mean() > gate)
    }

    /// The integrated loudness in LUFS.
    pub fn integrated(&self) -> Option<f64> {
        let sum = self.gated(-10.0).fold(Class::default(), Class::with);
        (sum.count > 0).then(|| lufs(sum.mean()))
    }

    /// The loudness range in LU.
    pub fn range(&self) -> Option<f64> {
        let classes = self.gated(-20.0);
        let count: u64 = classes.clone().map(|class| class.count).sum();
        let percentile = |part: f64| {
            let position = (count.checked_sub(1)? as f64 * part).round() as u64;
            let mut before = 0;
            classes.clone().find_map(|class| {
                before += class.count;
                (before > position).then(|| lufs(class.mean()))
            })
        };
        Some(percentile(0.95)? - percentile(0.10)?)
    }
}

/// The loudness of the last 10 s (LUFS-L), with the two gates of the integrated
/// loudness.
#[derive(Clone, Debug)]
pub struct LongTerm {
    /// The weighted powers of the last parts of 50 ms.
    parts: Last<f64>,
    /// True if the next part completes a distance of 100 ms.
    is_second: bool,
    /// The weighted powers of 400 ms.
    powers: Last<f64>,
}

impl LongTerm {
    /// The parts in 400 ms.
    const PARTS: usize = 8;
    /// The blocks of 400 ms, with a distance of 100 ms, that are fully in 10 s.
    const POWERS: usize = 97;

    pub fn new() -> Self {
        Self {
            parts: Last::new(Self::PARTS),
            is_second: false,
            powers: Last::new(Self::POWERS),
        }
    }

    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// Adds the weighted power of the next 50 ms. The result is the power of
    /// 400 ms if this part completes such a block.
    pub fn add(&mut self, power: f64) -> Option<f64> {
        self.parts.push(power);
        let is_complete = self.is_second && self.parts.is_full();
        self.is_second = !self.is_second;
        is_complete.then(|| {
            let power = self.parts.oldest().sum::<f64>() / Self::PARTS as f64;
            self.powers.push(power);
            power
        })
    }

    /// True after the first 10 s.
    pub fn is_full(&self) -> bool {
        self.powers.is_full()
    }

    /// The loudness in LUFS. Before [`is_full`](Self::is_full), it is for the
    /// time from the start. `None` without a block above -70 LUFS.
    pub fn loudness(&self) -> Option<f64> {
        const RELATIVE_GATE: f64 = -10.0;
        let loudness_above = |gate: f64| {
            let powers = self.powers.oldest().filter(|&power| lufs(power) > gate);
            let (count, sum) = powers.fold((0, 0.0), |(count, sum), x| (count + 1, sum + x));
            (count > 0).then(|| lufs(sum / f64::from(count)))
        };
        let first = loudness_above(ABSOLUTE_GATE)?;
        loudness_above(ABSOLUTE_GATE.max(first + RELATIVE_GATE))
    }
}

#[cfg(test)]
mod tests {
    use super::{ABSOLUTE_GATE, Blocks, LongTerm, lufs};
    use overseer_sim::audio::noise;

    fn mean(powers: &[f64]) -> f64 {
        powers.iter().sum::<f64>() / powers.len() as f64
    }

    /// The reference: the equations of the standards, with a list of all the
    /// blocks.
    fn gated(powers: &[f64], gate_db: f64) -> Vec<f64> {
        let mut powers = powers.to_vec();
        powers.retain(|&power| lufs(power) > ABSOLUTE_GATE);
        let gate = lufs(mean(&powers)) + gate_db;
        powers.retain(|&power| lufs(power) > gate);
        powers
    }

    #[test]
    fn agrees_with_a_list_of_all_the_blocks() {
        // Each signal changes its loudness slowly in a different range.
        for (seed, range) in [(1, 3.0), (2, 12.0), (3, 30.0), (4, 60.0)] {
            let mut level = -30.0;
            let powers: Vec<f64> = noise(1.0, 20_000, seed)
                .iter()
                .map(|x| {
                    level += x * range / 20.0 - (level + 30.0) * 0.002;
                    10_f64.powf(level / 10.0)
                })
                .collect();
            let mut blocks = Blocks::new();
            powers.iter().for_each(|&power| blocks.add(power));

            let expected = lufs(mean(&gated(&powers, -10.0)));
            let error = blocks.integrated().unwrap() - expected;
            assert!(error.abs() < 0.005, "{range}: {error}");

            let mut sorted = gated(&powers, -20.0);
            sorted.sort_by(f64::total_cmp);
            let percentile =
                |part: f64| lufs(sorted[((sorted.len() - 1) as f64 * part).round() as usize]);
            let expected = percentile(0.95) - percentile(0.10);
            let error = blocks.range().unwrap() - expected;
            assert!(error.abs() < 0.02, "{range}: {error}");
        }
    }

    #[test]
    fn has_no_result_without_a_block_above_the_gate() {
        let mut blocks = Blocks::new();
        blocks.add(0.0);
        blocks.add(1e-8);
        assert_eq!(blocks.integrated(), None);
        assert_eq!(blocks.range(), None);
    }

    #[test]
    fn long_term_loudness_uses_the_last_10_s_and_the_gates() {
        let mut long_term = LongTerm::new();
        let mut add = |loudness: f64, seconds: usize| {
            let power = 10_f64.powf((loudness + 0.691) / 10.0);
            for _ in 0..20 * seconds {
                long_term.add(power);
            }
            (long_term.loudness(), long_term.is_full())
        };
        assert_eq!(add(-80.0, 1), (None, false));
        let (start, is_full) = add(-20.0, 5);
        assert!((start.unwrap() + 20.0).abs() < 0.2 && !is_full);
        // The relative gate removes the quiet part.
        let (gated, is_full) = add(-40.0, 5);
        assert!((gated.unwrap() + 20.0).abs() < 0.2 && is_full);
        let (end, _) = add(-40.0, 5);
        assert!((end.unwrap() + 40.0).abs() < 1e-9);
    }

    #[test]
    fn a_very_loud_block_is_also_correct() {
        let mut blocks = Blocks::new();
        blocks.add(1e6);
        assert!((blocks.integrated().unwrap() - lufs(1e6)).abs() < 1e-9);
    }
}
