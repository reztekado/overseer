// SPDX-License-Identifier: AGPL-3.0-only

//! Separates the quick changes of an audio signal from its constant tones.
//!
//! The method is that of J. P. Bello, C. Duxbury, M. Davies and M. Sandler, "On
//! the use of phase and energy for musical onset detection in the complex
//! domain" (IEEE Signal Processing Letters, 2004). A constant tone keeps its
//! magnitude and the speed of its phase. The distance from this prediction
//! shows a change.

use std::f64::consts::{PI, TAU};

use crate::fft::Fft;

/// The length of a frame in samples.
const LENGTH: usize = 1024;
/// The distance between two frames.
const HOP: usize = LENGTH / 2;
/// The lines of the spectrum of a real signal, from 0 Hz to the highest
/// frequency.
const LINES: usize = LENGTH / 2 + 1;
/// The frames for the mean distance.
const HISTORY: usize = 10;

/// Keeps only the lines of the spectrum that change quickly.
///
/// The results do not change with the size of the blocks.
#[derive(Clone, Debug)]
pub struct TransientFilter {
    fft: Fft,
    /// The window for the output, with the scale of the inverse transform. The
    /// input has no window.
    window: Vec<f64>,
    /// A line passes if its distance is more than this number of times the mean
    /// of the frames before.
    threshold: f64,
    input: Vec<f64>,
    /// The second half of the last output frame.
    overlap: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    lines: Vec<Line>,
    /// The position of the oldest distance in each line.
    oldest: usize,
}

/// The stored values of one line.
#[derive(Clone, Copy, Debug, Default)]
struct Line {
    magnitude: f64,
    /// The phases of the last frame and of the frame before it.
    phases: [f64; 2],
    distances: [f64; HISTORY],
}

impl TransientFilter {
    /// Prepares the filter with a threshold for the changes.
    #[must_use]
    pub fn new(threshold: f64) -> Self {
        // The sum of two Hann windows with a distance of one half is 1.
        let window = |n: usize| {
            let angle = TAU * n as f64 / LENGTH as f64;
            (0.5 - 0.5 * angle.cos()) / LENGTH as f64
        };
        Self {
            fft: Fft::new(LENGTH),
            window: (0..LENGTH).map(window).collect(),
            threshold,
            input: vec![0.0; HOP],
            overlap: vec![0.0; HOP],
            re: vec![0.0; LENGTH],
            im: vec![0.0; LENGTH],
            lines: vec![Line::default(); LINES],
            oldest: 0,
        }
    }

    /// Removes the stored samples. The next samples start after silence.
    pub fn restart(&mut self) {
        self.input.clear();
        self.input.resize(HOP, 0.0);
        self.overlap.fill(0.0);
        self.lines.fill(Line::default());
        self.oldest = 0;
    }

    /// Adds samples, and writes the results at the end of `output`. They have a
    /// delay of 512 samples.
    pub fn process(&mut self, input: &[f64], output: &mut Vec<f64>) {
        self.input.extend_from_slice(input);
        let mut start = 0;
        while let Some(samples) = self.input.get(start..start + LENGTH) {
            self.re.copy_from_slice(samples);
            self.im.fill(0.0);
            self.fft.transform(&mut self.re, &mut self.im);
            self.select_lines();
            // With the two parts exchanged, this is the inverse transform.
            self.fft.transform(&mut self.im, &mut self.re);
            for (x, weight) in self.re.iter_mut().zip(&self.window) {
                *x *= weight;
            }
            let (first, second) = self.re.split_at(HOP);
            output.extend(first.iter().zip(&self.overlap).map(|(x, old)| x + old));
            self.overlap.copy_from_slice(second);
            start += HOP;
        }
        self.input.drain(..start);
    }

    /// Removes the lines without a quick change.
    fn select_lines(&mut self) {
        for (n, line) in self.lines.iter_mut().enumerate() {
            let (re, im) = (self.re[n], self.im[n]);
            let (magnitude, phase) = (re.hypot(im), im.atan2(re));
            let error = phase - (2.0 * line.phases[0] - line.phases[1]);
            let error = error - TAU * ((error + PI) / TAU).floor();
            // This form has no large rounding error for a constant tone.
            let turn = 2.0 * (magnitude * line.magnitude).sqrt() * (error / 2.0).sin();
            let distance = (magnitude - line.magnitude).hypot(turn);
            let mean = line.distances.iter().sum::<f64>() / HISTORY as f64;
            if distance <= self.threshold * mean {
                // The spectrum of a real signal has each line two times.
                for n in [n, (LENGTH - n) % LENGTH] {
                    (self.re[n], self.im[n]) = (0.0, 0.0);
                }
            }
            line.distances[self.oldest] = distance;
            line.phases = [phase, line.phases[0]];
            line.magnitude = magnitude;
        }
        self.oldest = (self.oldest + 1) % HISTORY;
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;
    use std::ops::Range;

    use super::{HOP, TransientFilter};

    fn filter(threshold: f64, input: &[f64], size: usize) -> Vec<f64> {
        let mut output = Vec::new();
        let mut filter = TransientFilter::new(threshold);
        for block in input.chunks(size) {
            filter.process(block, &mut output);
        }
        output
    }

    /// A click in a constant tone.
    fn click() -> Vec<f64> {
        let tone = |n: usize| 0.03 * (TAU * 0.01 * n as f64).sin();
        let click = |n: usize| if n == 60 * HOP { 0.8 } else { 0.0 };
        (0..80 * HOP).map(|n| tone(n) + click(n)).collect()
    }

    #[test]
    fn only_changes_pass() {
        let output = filter(6.75, &click(), 777);
        let energy = |range: Range<usize>| -> f64 { output[range].iter().map(|x| x * x).sum() };
        assert!(energy(20 * HOP..55 * HOP) < 1e-6);
        // The click has an energy of 0.64. It also disturbs the tone, which then
        // passes for a short time.
        assert!(energy(59 * HOP..63 * HOP) > 0.5);
        assert!(energy(64 * HOP..79 * HOP) < 1e-6);
    }

    #[test]
    fn without_a_threshold_the_signal_does_not_change() {
        let input = click();
        let output = filter(f64::NEG_INFINITY, &input, 777);
        for (n, x) in output[HOP..].iter().enumerate() {
            assert!((x - input[n]).abs() < 1e-12, "{n}");
        }
    }

    #[test]
    fn block_sizes_and_a_restart_do_not_change_a_bit() {
        let input = click();
        let expected = filter(6.75, &input, input.len());
        assert_eq!(filter(6.75, &input, 7), expected);
        let mut filter = TransientFilter::new(6.75);
        filter.process(&input[..12_345], &mut Vec::new());
        filter.restart();
        let mut output = Vec::new();
        filter.process(&input, &mut output);
        assert_eq!(output, expected);
    }
}
