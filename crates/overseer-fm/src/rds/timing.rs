// SPDX-License-Identifier: AGPL-3.0-only

//! The second stage of the RDS receiver: the filter for the symbols, and the
//! correct time of each symbol.
//!
//! The power of the filtered signal has its maximum at the middle of each
//! symbol. Thus it contains a wave with the bit rate, and the phase of this wave
//! gives the time. This needs no carrier and no loop: each value comes from the
//! signal before and after it, and a constant error of the bit rate has no effect.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use overseer_cpu::Instructions;
use overseer_dsp::sums::dot;

/// The bit rate has exactly this number of periods in [`PERIOD`] samples of
/// 12 kS/s.
const TURNS: usize = 19;
const PERIOD: usize = 192;
/// The samples of one bit: 10.1.
const BIT: f64 = PERIOD as f64 / TURNS as f64;

/// The length of a block in samples: 0.11 s, or 133 bits.
const BLOCK: usize = 7 * PERIOD;
/// The time comes from a block and this number of blocks before and after it.
const AROUND: usize = 3;

/// The samples of the filter before and after its middle: 4 bits.
const REACH: usize = 41;
const LENGTH: usize = 2 * REACH + 1;
/// The filters for the positions between two samples. The largest error of the
/// position is 1/1300 bit.
const STEPS: usize = 64;

/// One symbol after the filter.
#[derive(Clone, Copy, Debug)]
pub struct Symbol {
    /// The time in samples of this stage.
    pub time: f64,
    /// The complex amplitude in Hz. Its sign contains the data.
    pub value: [f64; 2],
}

/// Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Timing {
    filters: Vec<[f64; LENGTH]>,
    /// The wave with the bit rate.
    wave: Vec<[f64; 2]>,
    instructions: Instructions,
    /// The stored signal, with the number of its first sample.
    signal: [Vec<f64>; 2],
    first: usize,
    /// The number of blocks that `vectors` got.
    blocks: usize,
    /// The vectors of the bit rate in the last blocks.
    vectors: VecDeque<[f64; 2]>,
    /// The number of blocks with a calculated position.
    positions: usize,
    /// The position of the symbols in the last block, in bits.
    position: f64,
    /// The number of the next symbol.
    next: f64,
}

impl Timing {
    pub fn new() -> Self {
        let angle = |n: usize| TAU * (n * TURNS % PERIOD) as f64 / PERIOD as f64;
        Self {
            filters: (0..=STEPS).map(design).collect(),
            wave: (0..PERIOD)
                .map(|n| [angle(n).cos(), -angle(n).sin()])
                .collect(),
            instructions: Instructions::best(),
            signal: [Vec::new(), Vec::new()],
            first: 0,
            blocks: 0,
            vectors: VecDeque::new(),
            positions: 0,
            position: 0.0,
            next: 0.0,
        }
    }

    pub fn restart(&mut self) {
        self.signal.iter_mut().for_each(Vec::clear);
        self.vectors.clear();
        self.first = 0;
        self.blocks = 0;
        self.positions = 0;
        self.position = 0.0;
        self.next = 0.0;
    }

    /// Adds a sample. The function writes the symbols of a full block at the end
    /// of `output`.
    pub fn add(&mut self, [re, im]: [f64; 2], output: &mut Vec<Symbol>) {
        self.signal[0].push(re);
        self.signal[1].push(im);
        if self.first + self.signal[0].len() < (self.blocks + 1) * BLOCK + LENGTH {
            return;
        }
        self.add_vector();
        if self.blocks <= AROUND {
            return;
        }
        let (re, im) = self
            .vectors
            .iter()
            .fold((0.0, 0.0), |(a, b), [c, d]| (a + c, b + d));
        // The position is a part of a bit. Take the value that is the nearest to
        // the last one.
        let position = -im.atan2(re) / TAU;
        let last = self.position;
        self.position = position + (last - position).round();
        self.positions += 1;
        if self.positions > 1 {
            self.write_symbols(last, output);
        }
    }

    /// Calculates the vector of the bit rate in the next block.
    fn add_vector(&mut self) {
        let start = self.blocks * BLOCK;
        let (mut re, mut im) = (0.0, 0.0);
        for (n, [cos, sin]) in self.wave.iter().cycle().take(BLOCK).enumerate() {
            let [a, b] = self.filter(start + n, 0);
            let power = a * a + b * b;
            re += power * cos;
            im += power * sin;
        }
        if self.vectors.len() > 2 * AROUND {
            self.vectors.pop_front();
        }
        self.vectors.push_back([re, im]);
        self.blocks += 1;
    }

    /// The filter starts at this sample. Thus its middle is at `start + REACH`,
    /// and `step` moves the middle to the next sample.
    fn filter(&self, start: usize, step: usize) -> [f64; 2] {
        let start = start - self.first;
        [0, 1].map(|n| {
            dot(
                self.instructions,
                &self.signal[n][start..][..LENGTH],
                &self.filters[step],
            )
        })
    }

    /// Writes the symbols from the middle of the block before to the middle of
    /// the last block with a position. Between them, the position is a line.
    fn write_symbols(&mut self, last: f64, output: &mut Vec<Symbol>) {
        let middle = |block: usize| (block * BLOCK) as f64 + (BLOCK - 1) as f64 / 2.0;
        let (start, end) = (middle(self.positions - 2), middle(self.positions - 1));
        let slope = (self.position - last) / BLOCK as f64;
        loop {
            // The equation is time / BIT = next + last + slope * (time - start).
            let time = (self.next + last - slope * start) / (1.0 / BIT - slope);
            if time >= end {
                break;
            }
            self.next += 1.0;
            if time < 0.0 {
                continue;
            }
            let step = (time.fract() * STEPS as f64).round() as usize;
            output.push(Symbol {
                time: time + REACH as f64,
                value: self.filter(time as usize, step),
            });
        }
        // The next block can start a little before this time.
        let keep = (end - 2.0 * BIT) as usize;
        let count = keep.saturating_sub(self.first);
        for part in &mut self.signal {
            part.drain(..count);
        }
        self.first += count;
    }
}

/// The filter with the shape of a transmitted symbol: cos(pi f / 4) up to 2, for
/// two opposite impulses at a distance of 1/2. The frequencies are parts of the bit
/// rate. A signal with the nominal shape and the level 1 then gives symbols of 1
/// and -1.
fn design(step: usize) -> [f64; LENGTH] {
    let part = |x: f64| {
        if x.abs() < 1e-9 {
            2.0
        } else {
            (2.0 * x).sin() / x
        }
    };
    let impulse = |t: f64| part(PI / 4.0 - TAU * t) + part(PI / 4.0 + TAU * t);
    let shape = |t: f64| impulse(t + 0.25) - impulse(t - 0.25);
    std::array::from_fn(|n| {
        let time = (n as f64 - REACH as f64 - step as f64 / STEPS as f64) / BIT;
        // A transmitted symbol with the level 1 is this shape, divided by
        // 4 cos(pi/4). The sum of its squares is 4 for each bit.
        shape(time) * (PI / 4.0).cos() / BIT
    })
}
