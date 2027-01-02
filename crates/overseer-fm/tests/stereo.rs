// SPDX-License-Identifier: AGPL-3.0-only

//! The full path of a calculated stereo station: 8-bit samples to the audio.

use std::f64::consts::TAU;
use std::io::Read;

use overseer_fm::stereo::{DIVISOR, Decoder, Deemphasis, FIRST, FULL_SCALE_HZ};
use overseer_fm::tuner::Tuner;
use overseer_sim::radio::{Radio, Station, Tone};

const CARRIER: f64 = 104.5e6;
const CENTRE: f64 = 105.1e6;
const RATE: f64 = 2.4e6;
/// The tone in the sum signal M: frequency and deviation in Hz.
const MAIN: (f64, f64) = (400.0, 30e3);
/// The tone in the difference signal S.
const DIFFERENCE: (f64, f64) = (1000.0, 20e3);

/// The audio of 3 s, and the number of the MPX sample for the first output.
fn receive(level_db: f64) -> (usize, [Vec<f64>; 2]) {
    let (f, deviation) = DIFFERENCE;
    // The calculated pilot is a cosine, so the subcarrier is the negative sine.
    // Its product with a sine is the difference of two cosines.
    let tones = [
        MAIN,
        (19e3, 6750.0),
        (38e3 + f, deviation / 2.0),
        (38e3 - f, -deviation / 2.0),
        (57e3, 2000.0),
    ];
    let tone = |(frequency_hz, deviation_hz)| Tone {
        frequency_hz,
        deviation_hz,
    };
    let radio = Radio {
        centre_hz: CENTRE,
        sample_rate: RATE,
        crystal_ppm: 0.0,
        noise_steps: 0.5,
        dc_steps: [0.1, -0.1],
        stations: vec![Station {
            carrier_hz: CARRIER + 250.0,
            level_db,
            tones: tones.map(tone).to_vec(),
            rds: vec![],
            echoes: vec![],
        }],
        seed: 3,
    };
    let mut bytes = Vec::new();
    radio.samples(7_200_000).read_to_end(&mut bytes).unwrap();
    let mut tuner = Tuner::new(CARRIER, CENTRE, RATE, |_| 1.0).unwrap();
    let mut decoder = Decoder::new(tuner.sample_rate(), Deemphasis::None);
    assert!((decoder.sample_rate() - 48e3).abs() < 1e-9);
    let first = tuner.next_output() as usize + FIRST;
    let (mut mpx, [mut left, mut right]) = (Vec::new(), [Vec::new(), Vec::new()]);
    for block in bytes.chunks(131_072) {
        mpx.clear();
        tuner.process(block, &mut mpx);
        decoder.process(&mpx, &mut left, &mut right);
    }
    assert!(decoder.is_stereo());
    (first, [left, right])
}

/// The noise of the receiver in one channel, as an rms value in Hz, after an ideal
/// demodulator and an ideal decoder. Its density increases with the frequency, so
/// most of it comes from the signal around 38 kHz.
fn noise(level_db: f64) -> f64 {
    const AUDIO: f64 = 15.85e3;
    // The noise of the test receiver, and the steps of the 8-bit converter
    let noise = 0.25 + 1.0 / 12.0;
    let power = 127.5_f64.powi(2) * 10_f64.powf(level_db / 10.0);
    let band = |from: f64, to: f64| 2.0 / 3.0 * (to.powi(3) - from.powi(3)) * noise / power / RATE;
    (band(0.0, AUDIO) + band(38e3 - AUDIO, 38e3 + AUDIO)).sqrt()
}

#[test]
fn gives_the_left_and_the_right_channel_of_a_station() {
    // Strong, and the smallest level for good measurements
    for level_db in [-3.0, -15.0] {
        let (first, audio) = receive(level_db);
        for (channel, sign) in audio.iter().zip([1.0, -1.0]) {
            let samples = &channel[72_000..120_000];
            let (mut tones, mut rest) = ([0.0; 2], 0.0);
            for (n, x) in samples.iter().enumerate() {
                let time = (5.0 * (first + DIVISOR * (72_000 + n)) as f64 + 79.5) / RATE;
                let (main, difference) = (TAU * MAIN.0 * time, TAU * DIFFERENCE.0 * time);
                let waves = [main.cos(), sign * difference.sin()];
                for (sum, wave) in tones.iter_mut().zip(waves) {
                    *sum += 2.0 * x * wave / samples.len() as f64;
                }
                // The filter for the constant value turns the phase by 1 / frequency.
                let hz = MAIN.1 * (waves[0] - main.sin() / MAIN.0)
                    + DIFFERENCE.1 * (waves[1] + sign * difference.cos() / DIFFERENCE.0);
                rest += (x * FULL_SCALE_HZ - hz).powi(2) / samples.len() as f64;
            }
            for (result, (_, deviation)) in tones.into_iter().zip([MAIN, DIFFERENCE]) {
                let error = result * FULL_SCALE_HZ - deviation;
                println!("{level_db} dB: error {error:.2} Hz");
                assert!(error.abs() < 10.0, "{result}");
            }
            // All that is not in the calculated audio
            let (rest, noise) = (rest.sqrt(), noise(level_db));
            println!("{level_db} dB: rest {rest:.1} Hz, ideal {noise:.1} Hz");
            assert!((rest / noise - 1.0).abs() < 0.05, "{rest} {noise}");
        }
    }
}
