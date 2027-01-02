// SPDX-License-Identifier: AGPL-3.0-only

//! Secondary channels from 60 to 99 kHz: the three upper subcarriers of RDS2, and
//! all the other signals at these frequencies.
//!
//! There are two separate questions:
//!
//! 1. Is a signal there? The spectrum of the last two seconds shows a signal if it
//!    is clearly above the noise. The noise comes from the same spectrum, because
//!    each receiver and each station has a different one.
//! 2. Is it RDS2? A receiver for the symbols examines each subcarrier with a
//!    signal. The answer is only "yes" if the signal has the blocks of the standard
//!    IEC 62106, with their checkwords.
//!
//! Reflections and distortion can also cause signals here. For example, a part of
//! RDS can move from 57 to 76 kHz, by the frequency of the pilot. This copy has
//! correct blocks, but it contains the data of the 57 kHz subcarrier.

use std::collections::VecDeque;

use overseer_dsp::fft::Fft;
use overseer_dsp::window::hann;

use crate::rds;
use crate::rds::stream::{LENGTH, SECTION, SUBCARRIERS_HZ, Stream};

/// The transform has a line each 117.1875 Hz.
const LINES: usize = 4096;
const LINE_HZ: f64 = 480e3 / LINES as f64;
/// A cell has four lines, or 469 Hz. The first line is that of 60 kHz, and the
/// last cell stops at 98.9 kHz.
const CELL: usize = 4;
const FIRST: usize = 512;
const CELLS: usize = 83;
const _: () = assert!(SECTION >= LINES);

/// One transform calculates two sections. The spectrum is the mean of this number
/// of transforms: 2 s.
const MEAN: usize = 100;
/// The streams start and stop after this number of transforms: 0.5 s.
const CHECK: usize = 25;

/// A signal has cells with this number of times the power of the noise. The errors
/// of a cell are approximately 4 %, and the largest value for the noise of a real
/// station was 1.4.
const FOUND: f64 = 3.0;
/// The cells next to them are also a part of the signal above this value.
const EDGE: f64 = 1.5;
/// A signal can have gaps of less than this number of cells. For example, the lines
/// of an FM signal have the distance of the audio frequency.
const GAP: usize = 4;
/// Smaller signals are not important: 0.2 % of 75 kHz, as the peak deviation of a
/// signal with a constant amplitude.
const SMALLEST_HZ: f64 = 150.0;
/// The error of the calculated noise power.
const NOISE_ERROR: f64 = 0.15;
/// The error of the amplitude.
const LEVEL_ERROR: f64 = 0.02;

/// The ratio of the peak to the rms value cannot be less than this.
const SMALLEST_RATIO: f64 = std::f64::consts::SQRT_2;
/// This is sufficient for the usual types of modulation: 1.4 for FM, 2.1 for RDS,
/// and 2.3 for AM with a modulation of 100 %.
const LARGEST_RATIO: f64 = 3.0;

/// The rms value of an RDS signal with random data, for a level of 1.
const RDS_RMS: f64 = 0.5;

/// A stream of RDS2 has its power in this distance from its subcarrier, in Hz.
const HALF_BAND_HZ: f64 = 2375.0;

/// The type of a [`Signal`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The data stream 1, 2 or 3 of RDS2.
    Rds2(u8),
    /// It contains the data of the 57 kHz subcarrier. This is distortion or a
    /// reflection, and not RDS2.
    RdsCopy,
    /// A different signal, or RDS2 in the first seconds, or RDS2 that is too weak.
    Unknown,
}

/// A signal at the frequencies above RDS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Signal {
    /// The type.
    pub kind: Kind,
    /// The start and the end in Hz. They are not exact.
    pub from_hz: f64,
    /// Refer to `from_hz`.
    pub to_hz: f64,
    /// The rms deviation that the signal causes, in Hz, without the noise.
    pub rms_hz: f64,
    /// The peak deviation of the signal is between these two values, in Hz. For
    /// RDS2, they are near each other. For other signals, the program knows only
    /// the rms value, and thus the distance is large.
    pub deviation_hz: [f64; 2],
}

/// Finds the secondary channels. The sample rate must be approximately 480 kS/s.
#[derive(Clone, Debug)]
pub struct Receiver {
    sample_rate: f64,
    /// The MPX signal. It starts at the next section.
    samples: Vec<f64>,
    fft: Fft,
    window: Vec<f64>,
    /// The factor from the sum of the two squares to the power.
    scale: f64,
    /// The section that waits for the second one.
    first: Option<Vec<f64>>,
    im: Vec<f64>,
    /// The powers of the cells in the last transforms.
    powers: VecDeque<[f64; CELLS]>,
    /// The number of transforms since the start.
    count: usize,
    streams: [Stream; 3],
    active: [bool; 3],
}

impl Receiver {
    /// Makes the receiver. `sample_rate` is that of the tuner, in Hz.
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let half = LINES as f64 / 2.0;
        let window: Vec<f64> = (0..LINES)
            .map(|n| hann((n as f64 + 0.5 - half) / half))
            .collect();
        let energy: f64 = window.iter().map(|x| x * x).sum();
        Self {
            sample_rate,
            samples: Vec::with_capacity(SECTION + LENGTH),
            fft: Fft::new(LINES),
            window,
            // One side of the spectrum has half of the power. The sum has the power
            // of two sections two times.
            scale: 2.0 / 4.0 / (LINES as f64 * energy),
            first: None,
            im: vec![0.0; LINES],
            powers: VecDeque::with_capacity(MEAN),
            count: 0,
            streams: [1, 2, 3].map(Stream::new),
            active: [false; 3],
        }
    }

    /// Discards the stored signal. Call this before the first block after a gap.
    pub fn restart(&mut self) {
        self.samples.clear();
        self.first = None;
        self.powers.clear();
        self.count = 0;
        self.active = [false; 3];
    }

    /// Adds the output of the tuner, in Hz.
    pub fn process(&mut self, mut mpx: &[f64]) {
        const FULL: usize = SECTION + LENGTH;
        while !mpx.is_empty() {
            let count = (FULL - self.samples.len()).min(mpx.len());
            self.samples.extend_from_slice(&mpx[..count]);
            mpx = &mpx[count..];
            if self.samples.len() == FULL {
                self.section();
                self.samples.copy_within(SECTION.., 0);
                self.samples.truncate(LENGTH);
            }
        }
    }

    fn section(&mut self) {
        for (stream, _) in self.streams.iter_mut().zip(self.active).filter(|x| x.1) {
            stream.section(&self.samples, |_| {});
        }
        let values = self.samples.iter().zip(&self.window).map(|(x, w)| x * w);
        let Some(mut re) = self.first.take() else {
            self.first = Some(values.collect());
            return;
        };
        for (place, value) in self.im.iter_mut().zip(values) {
            *place = value;
        }
        self.fft.transform(&mut re, &mut self.im);
        let power = |line: usize| re[line] * re[line] + self.im[line] * self.im[line];
        let cells = std::array::from_fn(|cell| {
            let start = FIRST + cell * CELL;
            let sum: f64 = (start..start + CELL)
                .map(|line| power(line) + power(LINES - line))
                .sum();
            sum * self.scale
        });
        if self.powers.len() == MEAN {
            self.powers.pop_front();
        }
        self.powers.push_back(cells);
        self.count += 1;
        if self.count.is_multiple_of(CHECK)
            && let Some(spectrum) = self.spectrum()
        {
            for (n, stream) in self.streams.iter_mut().enumerate() {
                let found = (0..CELLS)
                    .filter(|&cell| distance(cell, n + 1) < HALF_BAND_HZ)
                    .any(|cell| spectrum.ratio(cell) > FOUND);
                if found && !self.active[n] {
                    stream.restart();
                }
                self.active[n] = found;
            }
        }
    }

    fn spectrum(&self) -> Option<Spectrum> {
        (self.powers.len() == MEAN).then(|| {
            let mean = |cell: usize| self.powers.iter().map(|x| x[cell]).sum::<f64>();
            let power: [f64; CELLS] =
                std::array::from_fn(|n| (mean(n) / MEAN as f64).max(f64::MIN_POSITIVE));
            Spectrum {
                power,
                noise: noise(&power),
            }
        })
    }

    /// The signals in the last two seconds, or `None` if the time is not
    /// sufficient. An empty list tells that there is no signal above the noise with
    /// a peak deviation of 150 Hz or more. `rds` is the receiver for 57 kHz with the
    /// same signal.
    ///
    /// The receiver needs approximately 3 s more to find that a signal is RDS2.
    #[must_use]
    pub fn signals(&self, rds: &rds::Receiver) -> Option<Vec<Signal>> {
        let spectrum = self.spectrum()?;
        let mut free = [true; CELLS];
        let mut signals = Vec::new();
        for (n, stream) in self.streams.iter().enumerate() {
            if !self.active[n] || !stream.is_rds() {
                continue;
            }
            let Some(values) = stream.values(self.sample_rate) else {
                continue;
            };
            for (cell, free) in free.iter_mut().enumerate() {
                *free &= distance(cell, n + 1) > HALF_BAND_HZ + CELL as f64 * LINE_HZ;
            }
            let level = values.deviation_hz;
            let uncertainty = values.deviation_uncertainty_hz;
            signals.push(Signal {
                kind: if stream.has_the_data_of(rds.stream()) {
                    Kind::RdsCopy
                } else {
                    Kind::Rds2(n as u8 + 1)
                },
                from_hz: values.frequency_hz - HALF_BAND_HZ,
                to_hz: values.frequency_hz + HALF_BAND_HZ,
                rms_hz: level * RDS_RMS,
                deviation_hz: [(level - uncertainty).max(0.0), level + uncertainty],
            });
        }
        let factor = self.sample_rate / 480e3;
        signals.extend(spectrum.signals(&free, factor));
        signals.sort_by(|a, b| a.from_hz.total_cmp(&b.from_hz));
        Some(signals)
    }
}

/// The distance between the middle of a cell and the subcarrier of a stream, in Hz.
fn distance(cell: usize, stream: usize) -> f64 {
    let middle = (FIRST + cell * CELL) as f64 + (CELL - 1) as f64 / 2.0;
    (middle * LINE_HZ - SUBCARRIERS_HZ[stream]).abs()
}

/// The power in each cell, in Hz².
struct Spectrum {
    power: [f64; CELLS],
    noise: [f64; CELLS],
}

impl Spectrum {
    fn ratio(&self, cell: usize) -> f64 {
        self.power[cell] / self.noise[cell]
    }

    /// The signals in the cells that are `free`.
    fn signals(&self, free: &[bool; CELLS], factor: f64) -> Vec<Signal> {
        let mut signals = Vec::new();
        let is_signal = |cell: &usize| free[*cell] && self.ratio(*cell) > EDGE;
        let mut next = 0;
        while let Some(start) = (next..CELLS).find(is_signal) {
            let mut end = start + 1;
            while let Some(last) = (end..CELLS.min(end + GAP)).rfind(is_signal) {
                end = last + 1;
            }
            next = end;
            if !(start..end).any(|cell| self.ratio(cell) > FOUND) {
                continue;
            }
            let noise: f64 = self.noise[start..end].iter().sum();
            let power = self.power[start..end].iter().sum::<f64>() - noise;
            if SMALLEST_RATIO * power.sqrt() < SMALLEST_HZ {
                continue;
            }
            let peak = |ratio: f64, noise_error: f64, error: f64| {
                ratio * (power + noise_error * noise).max(0.0).sqrt() * (1.0 + error)
            };
            let edge = |cell: usize| ((FIRST + cell * CELL) as f64 - 0.5) * LINE_HZ * factor;
            signals.push(Signal {
                kind: Kind::Unknown,
                from_hz: edge(start),
                to_hz: edge(end),
                rms_hz: power.sqrt(),
                deviation_hz: [
                    peak(SMALLEST_RATIO, -NOISE_ERROR, -LEVEL_ERROR),
                    peak(LARGEST_RATIO, NOISE_ERROR, LEVEL_ERROR),
                ],
            });
        }
        signals
    }
}

/// The noise in each cell. It is a smooth curve: a parabola for the logarithm of
/// the power. The cells with a signal are far above the curve, and the calculation
/// does not use them.
fn noise(power: &[f64; CELLS]) -> [f64; CELLS] {
    let logs = power.map(f64::ln);
    // At the start, a cell above the curve has only a small weight. Thus the curve
    // goes to the lower side of all the cells.
    let mut curve = [f64::INFINITY; CELLS];
    for _ in 0..20 {
        curve = parabola(&logs, |n| if logs[n] > curve[n] { 1e-3 } else { 1.0 });
    }
    // The lower side is a little below the mean of the noise.
    for _ in 0..10 {
        let limit = EDGE.ln();
        curve = parabola(&logs, |n| {
            if logs[n] > curve[n] + limit {
                1e-6
            } else {
                1.0
            }
        });
    }
    curve.map(f64::exp)
}

/// The parabola with the smallest sum of the squares of the distances.
fn parabola(values: &[f64; CELLS], weight: impl Fn(usize) -> f64) -> [f64; CELLS] {
    let x = |n: usize| 2.0 * n as f64 / (CELLS - 1) as f64 - 1.0;
    // Three equations with three unknown values.
    let mut rows = [[0.0; 4]; 3];
    for (n, value) in values.iter().enumerate() {
        let terms = [1.0, x(n), x(n) * x(n), *value];
        for (row, a) in rows.iter_mut().zip(terms) {
            for (sum, b) in row.iter_mut().zip(terms) {
                *sum += weight(n) * a * b;
            }
        }
    }
    for n in 0..3 {
        let pivot = rows[n];
        for (_, row) in rows.iter_mut().enumerate().filter(|(m, _)| *m != n) {
            let factor = row[n] / pivot[n];
            for (value, other) in row.iter_mut().zip(pivot) {
                *value -= factor * other;
            }
        }
    }
    let [a, b, c] = [0, 1, 2].map(|n| rows[n][3] / rows[n][n]);
    std::array::from_fn(|n| a + x(n) * (b + x(n) * c))
}

#[cfg(test)]
mod tests {
    use super::{CELLS, noise};

    #[test]
    fn the_noise_curve_ignores_the_signals() {
        // Noise that increases by 20 dB, with small errors of a few percent.
        let smooth: [f64; CELLS] = std::array::from_fn(|n| {
            let x = n as f64 / CELLS as f64;
            (4.6 * (0.7 * x + 0.3 * x * x) + 0.04 * (n as f64 * 2.4).sin()).exp()
        });
        for (signals, factor) in [
            (vec![], 1.0),
            (vec![10..30, 30..41], 300.0),
            (vec![5..25, 60..81], 1000.0),
            (vec![10..41, 55..75], 3.0),
        ] {
            let mut power = smooth;
            for cell in signals.iter().cloned().flatten() {
                power[cell] *= factor;
            }
            for (n, (curve, value)) in noise(&power).iter().zip(smooth).enumerate() {
                let error = curve / value - 1.0;
                assert!(error.abs() < 0.15, "{signals:?}, {n}: {error}");
            }
        }
    }
}
