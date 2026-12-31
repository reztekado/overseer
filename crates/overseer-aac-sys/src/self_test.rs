// SPDX-License-Identifier: AGPL-3.0-only

//! The test signal for a new AAC library.

use std::f64::consts::TAU;

use crate::{Format, Library, Output};

/// AAC-LC with ADTS headers, 48 kHz: 997 Hz with a peak of 0.1 on the left
/// channel and 0.05 on the right channel. We calculated this signal ourselves.
const SIGNAL: &[u8] = include_bytes!("test-signal.aac");
const FREQUENCY: f64 = 997.0;
const SAMPLE_RATE: u32 = 48_000;
const PEAKS: [f64; 2] = [0.1, 0.05];
/// The first frames contain the start of the signal.
const IGNORED_FRAMES: usize = 4;
/// The largest permitted level error, in dB.
const LEVEL_ERROR: f64 = 0.1;
/// The largest permitted part that is not the 997 Hz tone, in dB.
const RESIDUE: f64 = -40.0;

pub(crate) fn run(library: &Library) -> Result<(), String> {
    let samples = decode(library)?;
    for (channel, peak) in PEAKS.into_iter().enumerate() {
        let signal = samples.iter().map(|pair| f64::from(pair[channel]));
        let (level, residue) = measure(signal);
        let error = 20.0 * (level / peak).log10();
        // A comparison that is false for NaN.
        if !(error.abs() <= LEVEL_ERROR && residue <= RESIDUE) {
            return Err(format!(
                "channel {}: level error {error:.2} dB, noise {residue:.1} dB",
                channel + 1
            ));
        }
    }
    Ok(())
}

fn decode(library: &Library) -> Result<Vec<[f32; 2]>, String> {
    let mut decoder = library
        .decoder(Format::Adts)
        .map_err(|error| error.to_string())?;
    let mut samples = Vec::new();
    let mut frames = 0;
    let mut position = 0;
    // One more step than the bytes: a correct library stops much earlier.
    for _ in 0..=SIGNAL.len() {
        let (output, used) = decoder
            .decode(&SIGNAL[position..])
            .map_err(|error| error.to_string())?;
        position += used;
        match output {
            Output::Frame(frame) => {
                if frame.replaced || frame.channels() != 2 || frame.sample_rate() != SAMPLE_RATE {
                    return Err(format!("incorrect frame {}", frames + 1));
                }
                if frames >= IGNORED_FRAMES {
                    samples.extend(frame.samples.as_chunks().0);
                }
                frames += 1;
            }
            Output::NoSync => return Err("a frame is missing".to_owned()),
            Output::NeedData if samples.is_empty() => return Err("no audio".to_owned()),
            Output::NeedData => return Ok(samples),
        }
    }
    Err("the library does not stop".to_owned())
}

/// Finds the tone with the method of least squares. Gives its peak, and the
/// level of all the other parts in relation to the tone, in dB.
fn measure(signal: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let wave = |index: usize| (TAU * FREQUENCY * index as f64 / f64::from(SAMPLE_RATE)).sin_cos();
    let (mut ss, mut sc, mut cc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (index, x) in signal.clone().enumerate() {
        let (s, c) = wave(index);
        ss += s * s;
        sc += s * c;
        cc += c * c;
        xs += x * s;
        xc += x * c;
    }
    let determinant = ss * cc - sc * sc;
    let a = (xs * cc - xc * sc) / determinant;
    let b = (xc * ss - xs * sc) / determinant;
    let (mut tone, mut other) = (0.0, 0.0);
    for (index, x) in signal.enumerate() {
        let (s, c) = wave(index);
        let y = a * s + b * c;
        tone += y * y;
        other += (x - y) * (x - y);
    }
    (a.hypot(b), 10.0 * (other / tone).log10())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_tone_and_the_noise() {
        let signal = (0..10_000).map(|index| {
            let time = f64::from(index) / f64::from(SAMPLE_RATE);
            0.1 * (TAU * FREQUENCY * time + 0.7).sin() + 0.001 * (TAU * 5000.0 * time).sin()
        });
        let (peak, residue) = measure(signal);
        assert!((peak - 0.1).abs() < 1e-5, "{peak}");
        assert!((residue + 40.0).abs() < 0.05, "{residue}");
    }
}
