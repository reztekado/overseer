// SPDX-License-Identifier: AGPL-3.0-only

//! The test signals of EBU Tech 3341 and EBU Tech 3342, version 4.
//!
//! The tests calculate the signals. The cases 7 and 8 of Tech 3341, and 5 and 6
//! of Tech 3342, are recordings of programmes, which are not in the repository.

use std::f64::consts::{PI, TAU};

use overseer_audio::{Channel, Meter, Step, Summary};
use overseer_sim::audio::tones;

/// The sample rates for the loudness cases. The standard has only 48 kHz.
const RATES: [u32; 4] = [32_000, 44_100, 48_000, 96_000];
const SILENCE: f64 = f64::NEG_INFINITY;

fn measure(rate: u32, channels: &[(Channel, &[f64])]) -> (Vec<Step>, Summary) {
    let positions: Vec<Channel> = channels.iter().map(|x| x.0).collect();
    let samples: Vec<&[f64]> = channels.iter().map(|x| x.1).collect();
    let mut meter = Meter::new(rate, &positions).unwrap();
    let mut steps = Vec::new();
    meter.process(&samples, |step| steps.push(step.clone()));
    meter.restart();
    (steps, meter.summary())
}

/// The same tones with 1 kHz on the left and the right channel.
fn stereo(rate: u32, levels: &[(f64, f64)]) -> (Vec<Step>, Summary) {
    let signal = tones(rate, 1000.0, levels);
    measure(
        rate,
        &[(Channel::Front, &signal), (Channel::Front, &signal)],
    )
}

#[track_caller]
fn near(value: Option<f64>, expected: f64) {
    let value = value.expect("there is no result");
    assert!((value - expected).abs() <= 0.1, "{value}, not {expected}");
}

#[test]
fn cases_1_to_5_integrated_loudness() {
    for rate in RATES {
        for level in [-23.0, -33.0] {
            let (steps, summary) = stereo(rate, &[(level, 20.0)]);
            let last = steps.last().unwrap();
            near(last.momentary, level);
            near(last.short_term, level);
            near(summary.integrated, level);
        }
        let (low, middle, high) = ((-72.0, 10.0), (-36.0, 10.0), (-23.0, 60.0));
        near(stereo(rate, &[middle, high, middle]).1.integrated, -23.0);
        let case_4 = [low, middle, high, middle, low];
        near(stereo(rate, &case_4).1.integrated, -23.0);
        let case_5 = [(-26.0, 20.0), (-20.0, 20.1), (-26.0, 20.0)];
        near(stereo(rate, &case_5).1.integrated, -23.0);
    }
}

#[test]
fn case_6_five_channels() {
    let signal = |level| tones(48_000, 1000.0, &[(level, 20.0)]);
    let (front, centre, surround, effects) =
        (signal(-28.0), signal(-24.0), signal(-30.0), signal(0.0));
    let (_, summary) = measure(
        48_000,
        &[
            (Channel::Front, &front),
            (Channel::Front, &front),
            (Channel::Front, &centre),
            // Not in the case. It must have no effect on the loudness.
            (Channel::LowFrequency, &effects),
            (Channel::Surround, &surround),
            (Channel::Surround, &surround),
        ],
    );
    near(summary.integrated, -23.0);
}

#[test]
fn case_9_and_12_constant_short_term_and_momentary_loudness() {
    for rate in RATES {
        let (steps, _) = stereo(rate, &[(-20.0, 1.34), (-30.0, 1.66)].repeat(5));
        for step in &steps[299..] {
            near(step.short_term, -23.0);
        }
        let (steps, _) = stereo(rate, &[(-20.0, 0.18), (-30.0, 0.22)].repeat(25));
        for step in &steps[99..] {
            near(step.momentary, -23.0);
        }
    }
}

#[test]
fn cases_10_and_13_largest_value_of_a_file() {
    for rate in RATES {
        for i in 0..20 {
            let i = f64::from(i);
            let (_, summary) = stereo(rate, &[(SILENCE, i * 0.15), (-23.0, 3.0), (SILENCE, 1.0)]);
            near(summary.largest_short_term, -23.0);
            let (_, summary) = stereo(rate, &[(SILENCE, i * 0.02), (-23.0, 0.4), (SILENCE, 1.0)]);
            near(summary.largest_momentary, -23.0);
        }
    }
}

#[test]
fn cases_11_and_14_largest_value_of_a_live_signal() {
    for rate in RATES {
        for (length, shift) in [(3.0, 0.15), (0.4, 0.02)] {
            let mut levels = Vec::new();
            for i in 0..20 {
                let i = f64::from(i);
                levels.push((SILENCE, i * shift));
                levels.push((-38.0 + i, length));
                levels.push((SILENCE, length - i * shift));
            }
            let (steps, _) = stereo(rate, &levels);
            // Each tone is louder than all the earlier tones. Its largest value
            // occurs when it stops.
            let mut largest = SILENCE;
            for (n, step) in steps.iter().enumerate() {
                let value = if length == 3.0 {
                    step.short_term
                } else {
                    step.momentary
                };
                largest = largest.max(value.unwrap_or(SILENCE));
                let period = (200.0 * length) as usize;
                if n % period == period - 1 {
                    near(Some(largest), -38.0 + (n / period) as f64);
                }
            }
        }
    }
}

fn check_true_peak(signal: &[f64], expected: f64) {
    let (_, summary) = measure(48_000, &[(Channel::Front, signal)]);
    let error = summary.channels[0].true_peak_db - expected;
    // The standard permits -0.4 dB to +0.2 dB.
    assert!(error.abs() < 0.05, "{error} dB");
}

/// Makes the first and the last 10 ms softer.
fn fade(signal: &mut [f64], length: usize) {
    for n in 0..length {
        let factor = n as f64 / length as f64;
        signal[n] *= factor;
        let last = signal.len() - 1 - n;
        signal[last] *= factor;
    }
}

#[test]
fn cases_15_to_19_true_peak_of_a_tone() {
    for (divisor, amplitude, degrees, expected) in [
        (4.0, 0.5, 0.0, -6.0),
        (4.0, 0.5, 45.0, -6.0),
        (6.0, 0.5, 60.0, -6.0),
        (8.0, 0.5, 67.5, -6.0),
        (4.0, 1.41, 45.0, 3.0),
    ] {
        let mut signal: Vec<f64> = (0..48_000)
            .map(|n| amplitude * (TAU * f64::from(n) / divisor + degrees * PI / 180.0).sin())
            .collect();
        fade(&mut signal, 480);
        check_true_peak(&signal, expected);
    }
}

#[test]
fn cases_20_to_23_true_peak_between_the_samples() {
    // The signal is a tone of 8 kHz, with one period of 12 kHz that has two
    // times the amplitude. The standard calculates it at 192 kHz. This test uses
    // 32 times 48 kHz, to know the correct peak more accurately.
    const FACTOR: usize = 32;
    let mut signal = Vec::new();
    for (amplitude, period, count) in [
        (0.5, 6 * FACTOR, 200),
        (1.0, 4 * FACTOR, 1),
        (0.5, 6 * FACTOR, 200),
    ] {
        let turn = TAU / period as f64;
        signal.extend((0..period * count).map(|n| amplitude * (turn * n as f64).sin()));
    }
    fade(&mut signal, 480 * FACTOR);
    // The low-pass filter before the change to 48 kHz.
    let half = 50 * FACTOR as i32;
    let filter: Vec<f64> = (-half..=half)
        .map(|n| {
            let x = f64::from(n) / FACTOR as f64;
            let sinc = if n == 0 {
                1.0
            } else {
                (PI * x).sin() / (PI * x)
            };
            let window = 0.5 + 0.5 * (PI * f64::from(n) / f64::from(half)).cos();
            sinc * window / FACTOR as f64
        })
        .collect();
    let filtered: Vec<f64> = signal
        .windows(filter.len())
        .map(|part| part.iter().zip(&filter).map(|(a, b)| a * b).sum())
        .collect();
    let peak = filtered.iter().fold(0.0_f64, |peak, x| peak.max(x.abs()));
    let expected = 20.0 * peak.log10();
    // The result of the standard, with its tolerance.
    assert!((-0.4..=0.2).contains(&expected), "{expected}");
    for offset in 0..4 {
        let start = offset * FACTOR / 4;
        let samples: Vec<f64> = filtered[start..].iter().copied().step_by(FACTOR).collect();
        check_true_peak(&samples, expected);
    }
}

#[test]
fn tech_3342_loudness_range() {
    for rate in RATES {
        for (levels, expected) in [
            (vec![-20.0, -30.0], 10.0),
            (vec![-20.0, -15.0], 5.0),
            (vec![-40.0, -20.0], 20.0),
            (vec![-50.0, -35.0, -20.0, -35.0, -50.0], 15.0),
        ] {
            let levels: Vec<_> = levels.into_iter().map(|level| (level, 20.0)).collect();
            let range = stereo(rate, &levels).1.loudness_range.unwrap();
            // The standard permits 1 LU.
            assert!((range - expected).abs() < 0.1, "{range}, not {expected}");
        }
    }
}
