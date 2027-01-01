// SPDX-License-Identifier: AGPL-3.0-only

//! Finds speech with the network Silero VAD.

use std::f64::consts::TAU;
use std::sync::Arc;

use super::network::{Layer, Matrix, Tensors, sigmoid};

/// New samples for each decision, which are 32 ms.
pub const STEP: usize = 512;
/// Samples from the time before that the network also sees.
const CONTEXT: usize = 64;
const WINDOW: usize = 256;
const HOP: usize = 128;
const BINS: usize = WINDOW / 2 + 1;
/// Spectra in one decision.
const FRAMES: usize = 4;
/// Distance between the frames that each layer uses.
const STRIDES: [usize; 4] = [1, 2, 2, 1];

/// The trained values.
#[derive(Debug)]
pub struct DetectorNetwork {
    /// Real and imaginary parts of the spectrum.
    fourier: Matrix,
    layers: Vec<Layer>,
    memory: Layer,
    output: Layer,
}

impl DetectorNetwork {
    pub fn read(tensors: &Tensors) -> Option<Self> {
        let part = |bin: usize, turn: f64| {
            (0..WINDOW).map(move |n| {
                let position = n as f64 / WINDOW as f64;
                (0.5 - 0.5 * (TAU * position).cos()) * (TAU * (bin as f64 * position + turn)).cos()
            })
        };
        let values = [0.0, 0.25].into_iter();
        let values = values.flat_map(|turn| (0..BINS).flat_map(move |bin| part(bin, turn)));
        let mut inputs = BINS;
        let mut layers = Vec::new();
        for n in 0..STRIDES.len() {
            let layer = tensors.layer(&format!("detector.{n}"), 3 * inputs)?;
            inputs = layer.outputs();
            layers.push(layer);
        }
        let memory = tensors.layer("detector.memory", 2 * inputs)?;
        let output = tensors.layer("detector.output", inputs)?;
        (memory.outputs() == 4 * inputs && output.outputs() == 1).then_some(Self {
            fourier: Matrix::from_rows(WINDOW, values),
            layers,
            memory,
            output,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Detector {
    network: Arc<DetectorNetwork>,
    context: [f32; CONTEXT],
    /// Output and state of the layer with a memory.
    memory: [Vec<f32>; 2],
}

impl Detector {
    pub fn new(network: Arc<DetectorNetwork>) -> Self {
        let zeros = vec![0.0; network.memory.outputs() / 4];
        Self {
            network,
            context: [0.0; CONTEXT],
            memory: [zeros.clone(), zeros],
        }
    }

    /// Removes the memory. The next samples start after silence.
    pub fn restart(&mut self) {
        *self = Self::new(Arc::clone(&self.network));
    }

    /// Gives the probability of speech from 0 to 1.
    pub fn next(&mut self, samples: &[f32; STEP]) -> f32 {
        let network = &self.network;
        let mut signal = [&self.context[..], samples].concat();
        self.context.copy_from_slice(&samples[STEP - CONTEXT..]);
        // The end has a mirror of the last samples.
        signal.extend_from_within(CONTEXT + STEP - 1 - CONTEXT..CONTEXT + STEP - 1);
        signal[CONTEXT + STEP..].reverse();

        let spectrum = |n: usize| -> Vec<f32> {
            let parts = network.fourier.apply(&[&signal[n * HOP..][..WINDOW]]);
            let (real, imaginary) = parts.split_at(BINS);
            real.iter()
                .zip(imaginary)
                .map(|(a, b)| a.hypot(*b))
                .collect()
        };
        let mut frames: Vec<Vec<f32>> = (0..FRAMES).map(spectrum).collect();
        for (layer, stride) in network.layers.iter().zip(STRIDES) {
            let zeros = vec![0.0; frames[0].len()];
            let get = |n: Option<usize>| n.and_then(|n| frames.get(n)).unwrap_or(&zeros);
            let output =
                |n: usize| layer.activate(&[get(n.checked_sub(1)), get(Some(n)), get(Some(n + 1))]);
            frames = (0..frames.len()).step_by(stride).map(output).collect();
        }

        let gates = network.memory.apply(&[&frames[0], &self.memory[0]]);
        let len = gates.len() / 4;
        let [output, state] = &mut self.memory;
        for n in 0..len {
            let gate = |part: usize| gates[part * len + n];
            state[n] = sigmoid(gate(1)) * state[n] + sigmoid(gate(0)) * gate(2).tanh();
            output[n] = sigmoid(gate(3)) * state[n].tanh();
        }
        let positive: Vec<f32> = output.iter().map(|x| x.max(0.0)).collect();
        sigmoid(network.output.apply(&[&positive])[0])
    }
}
