// SPDX-License-Identifier: AGPL-3.0-only

//! The measurements with calculated stations: 8-bit samples to the results.

use std::io::Read;

use overseer_fm::{modulation::Meter, tuner::Tuner};
use overseer_sim::radio::{Radio, Station, Tone};

const CARRIER: f64 = 104.5e6;
const CENTRE: f64 = 105.1e6;
const RATE: f64 = 2.4e6;

/// 2.1 s of one station with the level -3 dB and the usual receiver noise.
/// `correct` tells the tuner the crystal error.
fn measure(carrier_hz: f64, tones: &[(f64, f64)], crystal_ppm: f64, correct: bool) -> Meter {
    let radio = Radio {
        centre_hz: CENTRE,
        sample_rate: RATE,
        crystal_ppm,
        noise_steps: 0.5,
        dc_steps: [0.1, -0.1],
        stations: vec![Station {
            carrier_hz,
            level_db: -3.0,
            tones: tones
                .iter()
                .map(|&(frequency_hz, deviation_hz)| Tone {
                    frequency_hz,
                    deviation_hz,
                })
                .collect(),
            rds: vec![],
            echoes: vec![],
        }],
        seed: 5,
    };
    let mut bytes = Vec::new();
    radio.samples(5_040_000).read_to_end(&mut bytes).unwrap();
    let factor = if correct {
        1.0 + crystal_ppm * 1e-6
    } else {
        1.0
    };
    let mut tuner = Tuner::new(CARRIER, CENTRE * factor, RATE * factor, |_| 1.0).unwrap();
    let mut meter = Meter::new(tuner.sample_rate());
    let mut mpx = Vec::new();
    for block in bytes.chunks(131_072) {
        mpx.clear();
        tuner.process(block, &mut mpx);
        meter.process(&mpx);
    }
    meter
}

#[test]
fn a_stereo_station_has_the_correct_values() {
    // The tones have their peaks at the same time, at the start of each ms.
    let tones = [
        (1000.0, 30e3),
        (15_000.0, 10e3),
        (19_000.0, 6750.0),
        (39_000.0, 20e3),
        (57_000.0, 4e3),
    ];
    for crystal_ppm in [0.0, 50.0] {
        let meter = measure(CARRIER + 250.0, &tones, crystal_ppm, true);
        let carrier = meter.carrier_hz().unwrap();
        assert!((carrier - 250.0).abs() < 1.0, "{carrier}");

        let pilot = meter.pilot().unwrap();
        let frequency = pilot.frequency_hz.unwrap();
        println!("{pilot:?}");
        assert!((pilot.deviation_hz - 6750.0).abs() < 2.0, "{pilot:?}");
        assert!((frequency - 19e3).abs() < 0.005, "{pilot:?}");

        let squares: f64 = tones.iter().map(|(_, hz)| hz * hz).sum();
        let expected = 10.0 * (squares / 19e3_f64.powi(2)).log10();
        let power = meter.short_power_dbr().unwrap();
        println!("power: {:+.4} dB", power - expected);
        assert!((power - expected).abs() < 0.005, "{power} {expected}");

        let peak = meter.peaks().unwrap().positive_hz - 70_750.0;
        println!("peak: {peak:+.0} Hz");
        assert!((0.0..900.0).contains(&peak), "{peak}");
    }
}

#[test]
fn the_deviation_is_in_the_limits_of_the_itu() {
    // Recommendation ITU-R SM.1268-5, Table 3: 2 kHz up to 80 kHz, and 5 %
    // above. The peak of the last tone is often between two samples.
    for (frequency, deviation, limit) in [
        (400.0, 20e3, 900.0),
        (1000.0, 75e3, 900.0),
        (15_000.0, 75e3, 900.0),
        (1000.0, 100e3, 900.0),
        (31_185.0, 75e3, 900.0),
        (53_000.0, 40e3, 900.0),
    ] {
        let peaks = measure(CARRIER, &[(frequency, deviation)], 0.0, true)
            .peaks()
            .unwrap();
        for peak in [peaks.positive_hz, peaks.negative_hz] {
            println!("{frequency} Hz: {:+.0} Hz", peak - deviation);
            assert!((peak - deviation).abs() < limit, "{frequency} {peak}");
        }
    }
}

#[test]
fn a_crystal_error_changes_the_frequencies_but_not_the_pilot_level() {
    let pilot = measure(CARRIER, &[(19_000.0, 6750.0)], 100.0, false)
        .pilot()
        .unwrap();
    // A clock that is too fast makes each frequency too low.
    let expected = 19e3 / (1.0 + 100e-6);
    assert!((pilot.frequency_hz.unwrap() - expected).abs() < 0.005);
    assert!((pilot.deviation_hz - 6750.0).abs() < 2.0, "{pilot:?}");
}
