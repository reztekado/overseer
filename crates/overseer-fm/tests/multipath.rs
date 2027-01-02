// SPDX-License-Identifier: AGPL-3.0-only

//! The multipath measurement with calculated stations and reflections: 8-bit
//! samples to the results.

use std::f64::consts::TAU;
use std::io::Read;

use overseer_fm::multipath::{Curve, Meter, Multipath};
use overseer_fm::tuner::Tuner;
use overseer_rules::{Interval, Verdict, itu, itu::Reflections};
use overseer_sim::radio::{Echo, Radio, Station, Tone};

const CARRIER: f64 = 104.5e6;
const CENTRE: f64 = 105.1e6;
const RATE: f64 = 2.4e6;
/// The length of one sample of the receiver in microseconds.
const SAMPLE_US: f64 = 1e6 / RATE;

fn measure(tones: &[(f64, f64)], echoes: &[Echo], level_db: f64, noise_steps: f64) -> Multipath {
    let radio = Radio {
        centre_hz: CENTRE,
        sample_rate: RATE,
        crystal_ppm: 0.0,
        noise_steps,
        dc_steps: [0.1, -0.1],
        stations: vec![Station {
            carrier_hz: CARRIER + 700.0,
            level_db,
            tones: tones
                .iter()
                .map(|&(frequency_hz, deviation_hz)| Tone {
                    frequency_hz,
                    deviation_hz,
                })
                .collect(),
            rds: vec![],
            echoes: echoes.to_vec(),
        }],
        seed: 5,
    };
    let mut bytes = Vec::new();
    radio.samples(2_640_000).read_to_end(&mut bytes).unwrap();
    let mut tuner = Tuner::new(CARRIER, CENTRE, RATE, |_| 1.0).unwrap();
    let mut meter = Meter::new(tuner.sample_rate());
    let mut mpx = Vec::new();
    // The first block has no echo at its start, so its samples are not used.
    for (n, block) in bytes.chunks(131_072).enumerate() {
        mpx.clear();
        tuner.process(block, &mut mpx);
        if n > 0 {
            meter.process(tuner.station());
        }
    }
    meter.result().unwrap()
}

/// The exact values of a slow modulation with a peak deviation of 75 kHz: AM
/// depth, channel response and gradient.
fn theory(echo: &Echo) -> [f64; 3] {
    let level = |khz: f64| {
        let delay_ms = echo.delay as f64 * SAMPLE_US / 1e3;
        let angle = TAU * (echo.turns - khz * delay_ms);
        (1.0 + echo.amplitude * angle.cos()).hypot(echo.amplitude * angle.sin())
    };
    let levels: Vec<f64> = (-7500..=7500)
        .map(|n| level(f64::from(n) / 100.0))
        .collect();
    let highest = levels.iter().copied().fold(0.0, f64::max);
    let lowest = levels.iter().copied().fold(9.0, f64::min);
    let slope = levels.windows(2).map(|x| (x[1] - x[0]).abs() / 0.01);
    let in_time = (0..1000).map(|n| level(75.0 * (TAU * f64::from(n) / 1000.0).sin()));
    let mean = in_time.sum::<f64>() / 1000.0;
    [
        50.0 * (highest - lowest) / mean,
        50.0 * (highest - lowest) / level(0.0),
        100.0 * slope.fold(0.0, f64::max) / (levels.iter().sum::<f64>() / levels.len() as f64),
    ]
}

#[test]
fn a_short_echo_agrees_with_the_theory() {
    // The delays are 1.25 µs, 5 µs and 10 µs.
    for (delay, amplitude) in [(3, 0.1), (12, 0.05), (12, 0.2), (24, 0.1)] {
        for turns in [0.0, 0.25, 0.6] {
            let echo = Echo {
                delay,
                amplitude,
                turns,
            };
            let result = measure(&[(400.0, 75e3)], &[echo], -3.0, 0.5);
            let curve = result.curve.unwrap();
            let [am_depth, response, gradient] = theory(&echo);
            println!(
                "{echo:?}: AM depth {:.2} {am_depth:.2} (noise {:.2}), response {:.2} {response:.2}, gradient {:.3} {gradient:.3}",
                result.am_depth, result.noise, curve.response, curve.gradient
            );
            assert!(result.am_depth > am_depth - 0.1);
            assert!(result.am_depth - result.noise < am_depth);
            assert!((curve.response - response).abs() < 0.2);
            assert!((curve.gradient - gradient).abs() < 0.02 + 0.02 * gradient);
        }
    }
}

/// A stereo station with RDS. The sum of the deviations is 72.75 kHz.
const STEREO: [(f64, f64); 5] = [
    (400.0, 30e3),
    (15_000.0, 12e3),
    (19_000.0, 6750.0),
    (39_000.0, 20e3),
    (57_000.0, 4e3),
];

fn verdict(result: &Multipath) -> Verdict {
    let curve = result.curve;
    let value = |value: fn(Curve) -> f64| {
        curve.map_or(Interval::UNKNOWN, |curve| Interval::new(value(curve), 0.0))
    };
    itu::reflections(&Reflections {
        am_depth: Interval::range(result.am_depth - result.noise, result.am_depth),
        response: value(|curve| curve.response),
        gradient: value(|curve| curve.gradient),
        width_hz: curve.map_or(0.0, |curve| curve.range_hz[1] - curve.range_hz[0]),
        // The signal of the test does not change, so one second is sufficient.
        seconds: 10.0,
    })
}

#[test]
fn a_clean_station_has_no_multipath() {
    for (level_db, noise_steps, largest) in [(-0.1, 0.0, 0.5), (-3.0, 0.5, 1.4)] {
        let result = measure(&STEREO, &[], level_db, noise_steps);
        println!("{level_db} dB: {result:?}");
        assert!(result.am_depth < largest, "{result:?}");
        let curve = result.curve.unwrap();
        assert!(curve.response < 0.1 && curve.gradient < 0.01, "{result:?}");
        assert_eq!(verdict(&result), Verdict::Inside);
    }
}

#[test]
fn noise_is_not_multipath() {
    // A weak station, and only noise.
    for (level_db, noise_steps) in [(-20.0, 0.6), (-200.0, 5.0)] {
        let result = measure(&STEREO, &[], level_db, noise_steps);
        println!("{level_db} dB: {result:?}");
        assert!(result.am_depth > 5.0, "{result:?}");
        // Noise can cause almost all of the AM depth.
        assert!(result.am_depth - result.noise < 0.5, "{result:?}");
        assert_eq!(verdict(&result), Verdict::NotSure);
    }
}

#[test]
fn a_station_without_modulation_is_not_sure() {
    let result = measure(&[], &[], -3.0, 0.5);
    assert_eq!(result.curve, None);
    assert_eq!(verdict(&result), Verdict::NotSure);
}

#[test]
fn the_verdict_for_reflections_of_a_stereo_station() {
    // The product of the amplitude and the delay can be 64 % µs for a short delay.
    for (delay, amplitude, expected) in [
        (12, 0.1, Verdict::Inside),
        (12, 0.15, Verdict::Outside),
        (48, 0.03, Verdict::Inside),
        (48, 0.1, Verdict::Outside),
    ] {
        let echo = Echo {
            delay,
            amplitude,
            turns: 0.2,
        };
        let result = measure(&STEREO, &[echo], -3.0, 0.5);
        println!("{echo:?}: {result:?}");
        assert_eq!(verdict(&result), expected, "{echo:?} {result:?}");
    }
}
