// SPDX-License-Identifier: AGPL-3.0-only

//! The blocks and the groups of RDS, from the bits: standard IEC 62106-1.
//!
//! A group has four blocks. A block has 16 bits of data and a checkword of 10
//! bits. The encoder adds a different offset to the checkword of each block. Thus
//! the checkword finds errors, and it also shows the position in the group.

use std::collections::VecDeque;

/// The generator x^10 + x^8 + x^7 + x^5 + x^4 + x^3 + 1.
const GENERATOR: u32 = 0x5B9;
/// The bits of a block.
const BLOCK: u32 = 26;
const MASK: u32 = (1 << BLOCK) - 1;

/// The offsets of the blocks 1 to 4. Block 3 has a different offset in a group of
/// version B.
const OFFSETS: [u32; 4] = [0x0FC, 0x198, 0x168, 0x1B4];
const OFFSET_3_B: u32 = 0x350;

/// The start needs this number of correct blocks in the last [`SEARCH`] ones. Noise
/// gives this by accident one time in many hours.
const START: usize = 3;
const SEARCH: u32 = 5;

/// The receiver loses the position if only [`LOST_CORRECT`] of the last [`LOST`]
/// blocks are correct.
const LOST: usize = 50;
const LOST_CORRECT: usize = 1;

/// The number of blocks for the error rate: 10 s.
const RATE: usize = 457;

/// One block of a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// The checkword agrees with the data.
    Correct(u16),
    /// One symbol was wrong, and the receiver corrected it.
    Corrected(u16),
    /// The data is not known.
    Wrong,
}

impl Block {
    /// The data, if it is known.
    #[must_use]
    pub fn data(self) -> Option<u16> {
        match self {
            Self::Correct(data) | Self::Corrected(data) => Some(data),
            Self::Wrong => None,
        }
    }
}

/// The four blocks of a group.
pub type Group = [Block; 4];

/// The number of blocks since the start or the last reset. The receiver counts only
/// while it knows the position of the blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// All the blocks.
    pub blocks: u64,
    /// The blocks with an error, before the correction.
    pub errors: u64,
    /// The blocks that the receiver corrected. They are also in `errors`.
    pub corrected: u64,
    /// How frequently the receiver lost the position of the blocks.
    pub losses: u64,
}

/// Finds the blocks in the bits. Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Synchronizer {
    /// If the groups have the type C. Their block 2 does not show the version.
    type_c: bool,
    /// The last bits. The newest one is bit 0.
    bits: u32,
    /// The symbols with a low level. The newest one is bit 0.
    weak: u32,
    /// The number of bits since the start.
    count: u64,
    /// The correct blocks of the search: the last bit, and that bit number in the
    /// group where it starts.
    found: VecDeque<(u64, u64)>,
    /// The place of the group that the receiver uses: the bit number of its start,
    /// divided by 104.
    place: Option<u64>,
    group: Group,
    /// If each of the last blocks was correct.
    last: VecDeque<bool>,
    counts: Counts,
}

impl Synchronizer {
    /// Starts without a known position.
    #[must_use]
    pub fn new() -> Self {
        Self {
            type_c: false,
            bits: 0,
            weak: 0,
            count: 0,
            found: VecDeque::with_capacity(START + 1),
            place: None,
            group: [Block::Wrong; 4],
            last: VecDeque::with_capacity(RATE + 1),
            counts: Counts::default(),
        }
    }

    /// For the upper streams of RDS2. They have groups of the type C, where the
    /// block 2 contains only data. The block 3 can have each of its two offsets.
    /// For this reason, the receiver does not correct the block 3.
    pub(crate) fn type_c() -> Self {
        Self {
            type_c: true,
            ..Self::new()
        }
    }

    /// Discards the position, but not the counts. Call this after a gap.
    pub fn restart(&mut self) {
        *self = Self {
            type_c: self.type_c,
            counts: self.counts,
            ..Self::new()
        };
    }

    /// Starts the counts again.
    pub fn reset(&mut self) {
        self.counts = Counts::default();
    }

    /// If the receiver knows the position of the blocks.
    #[must_use]
    pub fn is_synchronized(&self) -> bool {
        self.place.is_some()
    }

    /// The numbers of blocks.
    #[must_use]
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// The part of the blocks with an error in the last 10 s, from 0 to 1, before
    /// the correction. It is `None` without a known position, and in the first
    /// second.
    #[must_use]
    pub fn error_rate(&self) -> Option<f64> {
        (self.is_synchronized() && self.last.len() >= LOST).then(|| {
            let errors = self.last.iter().filter(|&&correct| !correct).count();
            errors as f64 / self.last.len() as f64
        })
    }

    /// Adds a bit. A bit is the difference between two symbols. `weak` tells if the
    /// newer one of the two has a low level, so that its sign is not sure.
    ///
    /// The result is a group, if this is its last bit.
    pub fn add(&mut self, bit: bool, weak: bool) -> Option<Group> {
        self.bits = self.bits << 1 | u32::from(bit);
        self.weak = self.weak << 1 | u32::from(weak);
        self.count += 1;
        self.search();
        let place = self.place?;
        // The number of bits in the group.
        let length = (self.count + 104 - place - 1) % 104 + 1;
        if !length.is_multiple_of(u64::from(BLOCK)) {
            return None;
        }
        let number = (length / u64::from(BLOCK) - 1) as usize;
        let block = self.block(number);
        self.group[number] = block;
        self.count_block(block);
        (number == 3).then(|| std::mem::replace(&mut self.group, [Block::Wrong; 4]))
    }

    /// Examines if the last 26 bits are a correct block, and if its position agrees
    /// with the blocks before it.
    fn search(&mut self) {
        if self.count < u64::from(BLOCK) {
            return;
        }
        let rest = remainder(self.bits & MASK);
        let number = match OFFSETS.iter().position(|&offset| offset == rest) {
            Some(number) => number,
            None if rest == OFFSET_3_B => 2,
            None => return,
        };
        let bits = u64::from(BLOCK) * (number as u64 + 1);
        let place = (self.count + 104 - bits % 104) % 104;
        let oldest = self.count.saturating_sub(u64::from(BLOCK * (SEARCH - 1)));
        self.found.retain(|&(count, _)| count >= oldest);
        self.found.push_back((self.count, place));
        if self.place == Some(place) {
            return;
        }
        let same = self.found.iter().filter(|(_, other)| *other == place);
        // A different position is only possible if the present one gives nothing.
        let free = self
            .last
            .iter()
            .rev()
            .take(SEARCH as usize)
            .all(|correct| !correct);
        if same.count() >= START && (self.place.is_none() || free) {
            if self.place.is_some() {
                self.counts.losses += 1;
            }
            self.place = Some(place);
            self.group = [Block::Wrong; 4];
            self.last.clear();
        }
    }

    /// The last 26 bits as the block with this number in the group.
    fn block(&self, number: usize) -> Block {
        let word = self.bits & MASK;
        let data = (word >> 10) as u16;
        let rest = remainder(word);
        let second = self.group[1].data().filter(|_| !self.type_c);
        let offset = match (number, second) {
            (2, Some(second)) if second & 0x0800 != 0 => OFFSET_3_B,
            // The version is not known, so only a correct block is possible.
            (2, None) => {
                return if rest == OFFSETS[2] || rest == OFFSET_3_B {
                    Block::Correct(data)
                } else {
                    Block::Wrong
                };
            }
            _ => OFFSETS[number],
        };
        if rest == offset {
            return Block::Correct(data);
        }
        // A wrong symbol changes the bit before it and the bit after it. At the two
        // ends of the block, only one of them is in the block.
        for symbol in 0..=BLOCK {
            let change = (3 << symbol >> 1) & MASK;
            if self.weak >> symbol & 1 == 1 && remainder(word ^ change) == offset {
                return Block::Corrected(((word ^ change) >> 10) as u16);
            }
        }
        Block::Wrong
    }

    fn count_block(&mut self, block: Block) {
        let correct = matches!(block, Block::Correct(_));
        self.counts.blocks += 1;
        self.counts.errors += u64::from(!correct);
        self.counts.corrected += u64::from(matches!(block, Block::Corrected(_)));
        if self.last.len() == RATE {
            self.last.pop_front();
        }
        self.last.push_back(correct);
        if self.last.len() >= LOST {
            let correct = self.last.iter().rev().take(LOST).filter(|&&x| x).count();
            if correct <= LOST_CORRECT {
                self.counts.losses += 1;
                self.place = None;
                self.last.clear();
                self.group = [Block::Wrong; 4];
            }
        }
    }
}

impl Default for Synchronizer {
    fn default() -> Self {
        Self::new()
    }
}

/// The remainder of the division of 26 bits by the generator. For a correct block,
/// it is the offset.
fn remainder(mut word: u32) -> u32 {
    for n in (10..BLOCK).rev() {
        if word >> n & 1 == 1 {
            word ^= GENERATOR << (n - 10);
        }
    }
    word
}

#[cfg(test)]
mod tests {
    use super::{Block, Group, Synchronizer};
    use overseer_sim::rds::bits;

    /// Groups of the two versions, with different data.
    fn message(groups: u16) -> Vec<[u16; 4]> {
        (0..groups)
            .map(|n| {
                let version = if n % 3 == 0 { 0x0800 } else { 0 };
                let data = n.wrapping_mul(40_503);
                [0xC123, 0x2400 | version | (n % 16), data, !data]
            })
            .collect()
    }

    fn receive(synchronizer: &mut Synchronizer, bits: &[bool]) -> Vec<Group> {
        bits.iter()
            .filter_map(|&bit| synchronizer.add(bit, false))
            .collect()
    }

    #[test]
    fn finds_the_groups_from_each_start() {
        let message = message(20);
        let bits = bits(&message);
        for start in [0, 1, 25, 26, 77, 103] {
            let mut synchronizer = Synchronizer::new();
            let groups = receive(&mut synchronizer, &bits[start..]);
            // The start needs three blocks.
            assert!(groups.len() >= 18, "{start}: {}", groups.len());
            let last = &message[message.len() - groups.len()..];
            for (group, sent) in groups.iter().zip(last).skip(1) {
                assert_eq!(*group, sent.map(Block::Correct));
            }
            assert_eq!(synchronizer.counts().errors, 0);
        }
    }

    #[test]
    fn corrects_one_wrong_symbol_only_if_it_is_weak() {
        let message = message(6);
        let sent = bits(&message);
        // Each symbol of the second block in the last group.
        for symbol in 0..=26 {
            for weak in [false, true] {
                let mut synchronizer = Synchronizer::new();
                let start = 5 * 104 + 26;
                let mut last = None;
                for (n, &bit) in sent.iter().enumerate() {
                    // The symbol `n` is between the bits `n` and `n + 1`.
                    let wrong = n + 1 == start + symbol || n == start + symbol;
                    let is_weak = weak && n + 1 == start + symbol;
                    last = synchronizer.add(bit ^ wrong, is_weak).or(last);
                }
                let group = last.unwrap();
                let expected = message[5][1];
                let counts = synchronizer.counts();
                if weak {
                    assert_eq!(group[1], Block::Corrected(expected), "{symbol}");
                    // At the two ends, the error is also in a different block.
                    let blocks = if symbol % 26 == 0 { 2 } else { 1 };
                    assert_eq!((counts.errors, counts.corrected), (blocks, blocks));
                } else {
                    assert_eq!(group[1], Block::Wrong, "{symbol}");
                    assert_eq!(counts.corrected, 0);
                }
            }
        }
    }

    #[test]
    fn finds_the_new_position_after_a_missing_bit() {
        let mut bits = bits(&message(40));
        bits.remove(1000);
        let mut synchronizer = Synchronizer::new();
        receive(&mut synchronizer, &bits);
        let counts = synchronizer.counts();
        assert_eq!(counts.losses, 1);
        assert!((4..10).contains(&counts.errors), "{counts:?}");
        assert!(synchronizer.is_synchronized());
    }

    #[test]
    fn noise_has_no_position() {
        let mut state = 1_u64;
        let mut synchronizer = Synchronizer::new();
        let (bits, mut synchronized) = (10_000_000, 0);
        for _ in 0..bits {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            synchronizer.add(state >> 40 & 1 == 1, state >> 50 & 7 == 0);
            synchronized += u32::from(synchronizer.is_synchronized());
        }
        // 2.3 hours. After an accident, it loses the position in 1.1 s.
        println!("{:?}", synchronizer.counts());
        assert!(f64::from(synchronized) / f64::from(bits) < 1e-3);
    }
}
