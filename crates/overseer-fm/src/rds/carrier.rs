// SPDX-License-Identifier: AGPL-3.0-only

//! The third stage of the RDS receiver: the frequency and the phase of the
//! suppressed subcarrier.
//!
//! The square of a symbol does not contain its sign, and it has two times the
//! angle of the subcarrier. This stage finds the wave that agrees best with the
//! squares. It does not use the pilot, because a mono station has none, and not all
//! stereo stations connect the two signals.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use super::timing::Symbol;

/// The bit rate in Hz.
const BIT_RATE: f64 = 1187.5;
/// The symbols of a block: 0.11 s.
const BLOCK: usize = 128;
/// The phase comes from a block and this number of blocks before and after it.
const AROUND: usize = 2;
/// The squares of this number of symbols make one sum.
const SUM: usize = 8;
const SUMS: usize = BLOCK / SUM;

/// The largest frequency error that this stage finds, in Hz. The standard permits
/// 6 Hz at 57 kHz, which is 8 Hz at 76 kHz. A crystal error of 100 ppm adds 7.6 Hz.
const LARGEST_HZ: f64 = 16.0;
/// The steps of the frequency in Hz. The time of 0.54 s has a resolution of 1 Hz.
const STEP_HZ: f64 = 0.25;
const STEPS: usize = (LARGEST_HZ / STEP_HZ) as usize;

/// A symbol with a known carrier.
#[derive(Clone, Copy, Debug)]
pub struct Aligned {
    /// The time in samples of the stage before.
    pub time: f64,
    /// The level of the symbol in Hz. The sign contains the data.
    pub level: f64,
    /// The part at a right angle to the carrier, in Hz. It contains only noise.
    pub noise: f64,
    /// The phase of the carrier in radians, compared with the nominal one. It can be wrong
    /// by half a turn, but it does not jump.
    pub phase: f64,
}

/// Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Carrier {
    /// The symbols without a phase.
    symbols: VecDeque<Symbol>,
    /// The number of symbols in the block that is not full.
    count: usize,
    sum: [f64; 2],
    /// The sums of the squares in the last blocks.
    sums: VecDeque<[f64; 2]>,
    /// The number of full blocks.
    blocks: usize,
    /// The phase and the frequency at the middle of the last block. The frequency
    /// is in radians for each symbol.
    last: Option<(f64, f64)>,
}

impl Carrier {
    pub fn new() -> Self {
        Self {
            symbols: VecDeque::new(),
            count: 0,
            sum: [0.0; 2],
            sums: VecDeque::new(),
            blocks: 0,
            last: None,
        }
    }

    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// Adds a symbol, and writes the symbols with a known phase at the end of
    /// `output`.
    pub fn add(&mut self, symbol: Symbol, output: &mut Vec<Aligned>) {
        self.symbols.push_back(symbol);
        let [re, im] = symbol.value;
        // The division keeps a short strong noise small.
        let length = re.hypot(im).max(f64::MIN_POSITIVE);
        self.sum[0] += (re * re - im * im) / length;
        self.sum[1] += 2.0 * re * im / length;
        self.count += 1;
        if self.count.is_multiple_of(SUM) {
            if self.sums.len() == (2 * AROUND + 1) * SUMS {
                self.sums.pop_front();
            }
            self.sums.push_back(self.sum);
            self.sum = [0.0; 2];
        }
        if self.count < BLOCK {
            return;
        }
        self.count = 0;
        self.blocks += 1;
        if self.blocks <= AROUND {
            return;
        }
        // The middle of the block for the phase, as a position in `sums`.
        let middle = self.sums.len() - AROUND * SUMS - SUMS / 2;
        let (phase, frequency) = self.find(middle as f64 - 0.5);
        let Some((last, last_frequency)) = self.last else {
            self.last = Some((phase, frequency));
            return;
        };
        // The phase is known except for half turns. Take the value that agrees
        // best with the frequency.
        let length = BLOCK as f64;
        let expected = last + (last_frequency + frequency) / 2.0 * length;
        let phase = phase + PI * ((expected - phase) / PI).round();
        let first = self.blocks == AROUND + 2;
        self.last = Some((phase, frequency));
        // From the middle of a block to the middle of the next one, the phase is a
        // line. The first line also applies to the symbols before it.
        let count = if first { BLOCK + BLOCK / 2 } else { BLOCK };
        let slope = (phase - last) / length;
        for (n, symbol) in self.symbols.drain(..count).enumerate() {
            let position = n as f64 + 0.5 - (count - BLOCK) as f64;
            let phase = last + slope * position;
            let (sin, cos) = phase.sin_cos();
            let [re, im] = symbol.value;
            output.push(Aligned {
                time: symbol.time,
                level: re * cos + im * sin,
                noise: im * cos - re * sin,
                phase,
            });
        }
    }

    /// The phase of the carrier at a position in `sums`, and its frequency in
    /// radians for each symbol.
    fn find(&self, middle: f64) -> (f64, f64) {
        // The squares have two times the frequency.
        let step = 2.0 * TAU * STEP_HZ / BIT_RATE * SUM as f64;
        let vector = |turn: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (n, [a, b]) in self.sums.iter().enumerate() {
                let (sin, cos) = (turn * (n as f64 - middle)).sin_cos();
                re += a * cos + b * sin;
                im += b * cos - a * sin;
            }
            [re, im]
        };
        let powers: [f64; 2 * STEPS + 1] = std::array::from_fn(|n| {
            let [re, im] = vector(step * (n as f64 - STEPS as f64));
            re * re + im * im
        });
        let best = (0..powers.len())
            .max_by(|&a, &b| powers[a].total_cmp(&powers[b]))
            .expect("there are powers");
        // The parabola through three points gives the exact maximum.
        let part = if best == 0 || best == powers.len() - 1 {
            0.0
        } else {
            let (a, b, c) = (powers[best - 1], powers[best], powers[best + 1]);
            let curve = a - 2.0 * b + c;
            if curve < 0.0 {
                (a - c) / (2.0 * curve)
            } else {
                0.0
            }
        };
        let turn = step * (best as f64 - STEPS as f64 + part);
        let [re, im] = vector(turn);
        (im.atan2(re) / 2.0, turn / 2.0 / SUM as f64)
    }
}
