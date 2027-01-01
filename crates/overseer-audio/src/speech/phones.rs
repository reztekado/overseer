// SPDX-License-Identifier: AGPL-3.0-only

//! Probabilities of the speech sounds (phones), from the network of a small Vosk model.
//!
//! The network has a "factorized time delay" structure: each block adds the data of some frames
//! before and after its frame.

use std::array;
use std::collections::VecDeque;
use std::f64::consts::TAU;
use std::sync::Arc;

use super::RATE;
use super::network::{Layer, Matrix, Tensors};

/// Samples between two input frames, which are 10 ms.
const HOP: usize = 160;
/// Samples of one input frame.
const WINDOW: usize = 400;
const FFT_LEN: usize = 512;
const BINS: usize = FFT_LEN / 2;
const MELS: usize = 40;
/// Input frames between two outputs.
const DECIMATION: usize = 3;
/// Input frames that the network sees at the same time.
const INPUT_FRAMES: usize = 5;
/// Part of its input that each block adds to its output.
const BYPASS: f32 = 0.75;
pub const PHONES: usize = 40;
/// Samples between two outputs, which are 30 ms.
pub const STEP: usize = HOP * DECIMATION;

/// A layer with the normalization of its output.
#[derive(Debug)]
struct Unit {
    layer: Layer,
    mean: Vec<f32>,
    factor: Vec<f32>,
}

impl Unit {
    /// `layer` and `normalization` are the names of the tensors.
    fn read(tensors: &Tensors, layer: &str, normalization: &str, inputs: usize) -> Option<Self> {
        let layer = tensors.layer(layer, inputs)?;
        let vector = |name| tensors.vector(&format!("{normalization}.{name}"), layer.outputs());
        let (mean, factor) = (vector("mean")?, vector("factor")?);
        Some(Self {
            layer,
            mean,
            factor,
        })
    }

    fn apply(&self, input: &[&[f32]]) -> Vec<f32> {
        let mut output = self.layer.activate(input);
        for ((x, mean), factor) in output.iter_mut().zip(&self.mean).zip(&self.factor) {
            *x = (*x - mean) * factor;
        }
        output
    }
}

#[derive(Debug)]
struct Block {
    first: Matrix,
    second: Unit,
    /// True if the block uses the frame before, and the frame after.
    looks_back: bool,
    looks_ahead: bool,
    /// Distance of these frames in input frames.
    distance: usize,
}

/// The trained values.
#[derive(Debug)]
pub struct PhoneNetwork {
    /// Real and imaginary parts of the spectrum.
    fourier: Matrix,
    mels: Matrix,
    input: Unit,
    blocks: Vec<Block>,
    last: Unit,
    reduce: Matrix,
    output: Layer,
    groups: Matrix,
}

impl PhoneNetwork {
    pub fn read(tensors: &Tensors) -> Option<Self> {
        let input = Unit::read(tensors, "phones.input", "phones.input", 3 * MELS)?;
        let len = input.layer.outputs();
        let mut blocks = Vec::new();
        while let Some(distance) = tensors.detail(&format!("phones.{}", blocks.len())) {
            let name = format!("phones.{}", blocks.len());
            let first = |inputs| tensors.matrix(&format!("{name}.first.weight"), inputs);
            let narrow = first(len);
            let looks_back = narrow.is_none();
            let first = narrow.or_else(|| first(2 * len))?;
            let second = |inputs| Unit::read(tensors, &format!("{name}.second"), &name, inputs);
            let narrow = second(first.rows());
            let looks_ahead = narrow.is_none();
            let second = narrow.or_else(|| second(2 * first.rows()))?;
            blocks.push(Block {
                first,
                second,
                looks_back,
                looks_ahead,
                distance: distance.parse().ok()?,
            });
        }
        // The blocks with a distance of 1 come first. After them, only each third frame is necessary.
        let is_correct = blocks.iter().all(|block| {
            block.second.layer.outputs() == len && [0, 1, DECIMATION].contains(&block.distance)
        }) && blocks.is_sorted_by_key(|block| block.distance.max(1) != 1);
        let last = Unit::read(tensors, "phones.last", "phones.last", len)?;
        let reduce = tensors.matrix("phones.reduce.weight", last.layer.outputs())?;
        let output = tensors.layer("phones.output", reduce.rows())?;
        let groups = tensors.matrix("phones.groups.weight", output.outputs())?;
        (is_correct && groups.rows() == PHONES).then_some(Self {
            fourier: fourier(),
            mels: mels(),
            input,
            blocks,
            last,
            reduce,
            output,
            groups,
        })
    }
}

/// Spectrum of one frame. It includes the window, the removal of the mean value and the increase of
/// the high frequencies.
fn fourier() -> Matrix {
    /// The networks use samples with 16 bits.
    const SCALE: f64 = 32_768.0;
    const EMPHASIS: f64 = 0.97;
    let window = |n: usize| {
        let hann = 0.5 - 0.5 * (TAU * n as f64 / (WINDOW - 1) as f64).cos();
        SCALE * hann.powf(0.85)
    };
    let rows = [0.0, 0.25].into_iter().flat_map(move |turn| {
        (0..BINS).flat_map(move |bin| {
            let wave = |n: usize| {
                window(n) * (TAU * ((bin * n % FFT_LEN) as f64 / FFT_LEN as f64 + turn)).cos()
            };
            let mut row: Vec<f64> = (0..WINDOW)
                .map(|n| {
                    let next = if n + 1 < WINDOW { wave(n + 1) } else { 0.0 };
                    let own = if n == 0 {
                        wave(0) * (1.0 - EMPHASIS)
                    } else {
                        wave(n)
                    };
                    own - EMPHASIS * next
                })
                .collect();
            let mean = row.iter().sum::<f64>() / WINDOW as f64;
            row.iter_mut().for_each(|x| *x -= mean);
            row
        })
    });
    Matrix::from_rows(WINDOW, rows)
}

/// Triangular filters with the frequency scale of the ear.
fn mels() -> Matrix {
    const RANGE: [f64; 2] = [20.0, 7600.0];
    let mel = |frequency: f64| 1127.0 * (1.0 + frequency / 700.0).ln();
    let [low, high] = RANGE.map(mel);
    let width = (high - low) / (MELS + 1) as f64;
    let rows = (0..MELS).flat_map(move |band| {
        let center = low + (band + 1) as f64 * width;
        (0..BINS).map(move |bin| {
            let position = mel((bin * RATE as usize) as f64 / FFT_LEN as f64);
            (1.0 - (position - center).abs() / width).max(0.0)
        })
    });
    Matrix::from_rows(BINS, rows)
}

/// Data of the frame before, for each block.
#[derive(Clone, Debug)]
struct Memory {
    input: Vec<f32>,
    middle: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct PhoneMeter {
    network: Arc<PhoneNetwork>,
    samples: Vec<f32>,
    /// Logarithms of the energies in the last frames.
    frames: VecDeque<Vec<f32>>,
    memories: Vec<Memory>,
    count: usize,
}

impl PhoneMeter {
    pub fn new(network: Arc<PhoneNetwork>) -> Self {
        let len = network.input.layer.outputs();
        let memory = |block: &Block| Memory {
            input: vec![0.0; len],
            middle: vec![0.0; block.first.rows()],
        };
        Self {
            samples: Vec::new(),
            frames: VecDeque::from(vec![vec![0.0; MELS]; INPUT_FRAMES]),
            memories: network.blocks.iter().map(memory).collect(),
            count: 0,
            network,
        }
    }

    /// Removes the memory. The next samples start after silence.
    pub fn restart(&mut self) {
        *self = Self::new(Arc::clone(&self.network));
    }

    /// Time in samples from the middle of an output to the newest sample that it needs.
    pub fn delay(&self) -> usize {
        let blocks = self.network.blocks.iter().filter(|block| block.looks_ahead);
        let frames: usize = blocks.map(|block| block.distance).sum();
        (frames + INPUT_FRAMES / 2) * HOP + WINDOW / 2
    }

    /// Calls `output` with the probabilities each 30 ms, and with the number of new samples after
    /// the last one that they use.
    pub fn process(&mut self, samples: &[f32], mut output: impl FnMut([f32; PHONES], usize)) {
        self.samples.extend_from_slice(samples);
        let mut start = 0;
        while self.samples.len() >= start + WINDOW {
            let frame = self.energies(start);
            start += HOP;
            if let Some(phones) = self.add(frame) {
                output(phones, self.samples.len() - (start - HOP + WINDOW));
            }
        }
        self.samples.drain(..start);
    }

    /// Logarithms of the energies in the bands.
    fn energies(&self, start: usize) -> Vec<f32> {
        let samples = &self.samples[start..start + WINDOW];
        let parts = self.network.fourier.apply(&[samples]);
        let (real, imaginary) = parts.split_at(BINS);
        let power = real.iter().zip(imaginary).map(|(a, b)| a * a + b * b);
        let power: Vec<f32> = power.collect();
        let mut energies = self.network.mels.apply(&[&power]);
        energies
            .iter_mut()
            .for_each(|x| *x = x.max(f32::EPSILON).ln());
        energies
    }

    fn add(&mut self, frame: Vec<f32>) -> Option<[f32; PHONES]> {
        self.frames.pop_front();
        self.frames.push_back(frame);
        let frame = |n: usize| self.frames[n].iter();
        let slope: Vec<f32> = frame(3).zip(frame(1)).map(|(a, b)| a - b).collect();
        let outer = frame(4).zip(frame(0)).map(|(a, b)| a + b);
        let curve: Vec<f32> = outer.zip(frame(2)).map(|(a, b)| a - 2.0 * b).collect();
        let network = Arc::clone(&self.network);
        let mut data = network.input.apply(&[&self.frames[2], &slope, &curve]);
        self.count += 1;
        for (block, memory) in network.blocks.iter().zip(&mut self.memories) {
            if block.distance != 1 && !self.count.is_multiple_of(DECIMATION) {
                return None;
            }
            data = memory.apply(block, data);
        }
        let data = network.reduce.apply(&[&network.last.apply(&[&data])]);
        let mut outputs = network.output.apply(&[&data]);
        let highest = outputs.iter().copied().fold(f32::MIN, f32::max);
        outputs.iter_mut().for_each(|x| *x = (*x - highest).exp());
        let sum: f32 = outputs.iter().sum();
        let phones = network.groups.apply(&[&outputs]);
        Some(array::from_fn(|n| phones[n] / sum))
    }
}

impl Memory {
    /// If the block needs the frame after, the output belongs to the frame before.
    fn apply(&mut self, block: &Block, input: Vec<f32>) -> Vec<f32> {
        let middle = if block.looks_back {
            block.first.apply(&[&self.input, &input])
        } else {
            block.first.apply(&[&input])
        };
        let before = std::mem::replace(&mut self.input, input);
        let (mut output, bypass) = if block.looks_ahead {
            (block.second.apply(&[&self.middle, &middle]), &before)
        } else {
            (block.second.apply(&[&middle]), &self.input)
        };
        self.middle = middle;
        for (x, bypass) in output.iter_mut().zip(bypass) {
            *x += BYPASS * bypass;
        }
        output
    }
}
