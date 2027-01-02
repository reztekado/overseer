// SPDX-License-Identifier: AGPL-3.0-only

//! The full path of calculated stations: 8-bit samples to the MPX signal.

use std::f64::consts::TAU;
use std::io::Read;

use overseer_fm::tuner::Tuner;
use overseer_sim::radio::{Radio, Station, Tone};

const CARRIER: f64 = 104.5e6;
const CENTRE: f64 = 105.1e6;
const RATE: f64 = 2.4e6;
/// One second, and the samples that the filters need.
const SAMPLES: u64 = 2_400_000 + 5 * 128 + 160;

/// A stereo station with RDS: tones with their frequency and peak deviation.
const MPX: [(f64, f64); 5] = [
    (400.0, 30e3),
    (15_000.0, 10e3),
    (19_000.0, 6750.0),
    (39_000.0, 20e3),
    (57_000.0, 4e3),
];

fn station(carrier_hz: f64, level_db: f64, tones: &[(f64, f64)]) -> Station {
    Station {
        carrier_hz,
        level_db,
        tones: tones
            .iter()
            .map(|&(frequency_hz, deviation_hz)| Tone {
                frequency_hz,
                deviation_hz,
            })
            .collect(),
        rds: vec![],
        echoes: vec![],
    }
}

fn radio(stations: Vec<Station>) -> Radio {
    Radio {
        centre_hz: CENTRE,
        sample_rate: RATE,
        crystal_ppm: 0.0,
        noise_steps: 0.5,
        dc_steps: [0.1, -0.1],
        stations,
        seed: 3,
    }
}

/// One second of the MPX signal at 104.5 MHz, and the number of its first sample.
fn tune(radio: &Radio) -> (u64, Vec<f64>) {
    let mut bytes = Vec::new();
    radio.samples(SAMPLES).read_to_end(&mut bytes).unwrap();
    let factor = 1.0 + radio.crystal_ppm * 1e-6;
    let mut tuner = Tuner::new(CARRIER, CENTRE * factor, RATE * factor, |_| 1.0).unwrap();
    let first = tuner.next_output();
    let mut mpx = Vec::new();
    for block in bytes.chunks(131_072) {
        tuner.process(block, &mut mpx);
    }
    mpx.truncate(480_000);
    assert_eq!(mpx.len(), 480_000);
    (first, mpx)
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = values.fold((0.0, 0), |(sum, count), x| (sum + x, count + 1));
    sum / f64::from(count)
}

/// The peak deviation of one tone, in phase with the calculated signal.
fn deviation(first: u64, mpx: &[f64], frequency: f64) -> f64 {
    mean(mpx.iter().zip(first..).map(|(hz, n)| {
        let time = (5.0 * n as f64 + 79.5) / RATE;
        2.0 * hz * (TAU * frequency * time).cos()
    }))
}

/// Makes sure that the rest is only the noise of the receiver.
///
/// The noise in the MPX signal is that of an ideal demodulator: its density
/// increases with the frequency. The filter stops between 100 kHz and 120 kHz.
fn only_noise(rest: f64, level_db: f64) {
    // The noise of the test receiver, and the steps of the 8-bit converter
    let noise = 0.25 + 1.0 / 12.0;
    let power = 127.5_f64.powi(2) * 10_f64.powf(level_db / 10.0);
    let rms = |limit: f64| (2.0 / 3.0 * limit.powi(3) * noise / power / RATE).sqrt();
    let (low, high) = (rms(100e3), rms(112e3));
    println!("rest {rest:.1} Hz, expected {low:.1} Hz to {high:.1} Hz");
    assert!(rest > low && rest < high, "{rest}");
}

/// The rms value of all that is not in the calculated signal.
fn rest(first: u64, mpx: &[f64], tones: &[(f64, f64)]) -> f64 {
    let offset = mean(mpx.iter().copied());
    mean(mpx.iter().zip(first..).map(|(hz, n)| {
        let time = (5.0 * n as f64 + 79.5) / RATE;
        let signal: f64 = tones
            .iter()
            .map(|(f, deviation)| deviation * (TAU * f * time).cos())
            .sum();
        (hz - offset - signal).powi(2)
    }))
    .sqrt()
}

#[test]
fn gives_the_correct_deviation_of_each_part() {
    let (first, mpx) = tune(&radio(vec![station(CARRIER + 250.0, -3.0, &MPX)]));
    let carrier = mean(mpx.iter().copied());
    assert!((carrier - 250.0).abs() < 1.0, "{carrier}");
    for (frequency, expected) in MPX {
        let result = deviation(first, &mpx, frequency);
        println!("{frequency} Hz: {:.2} Hz", result - expected);
        assert!((result - expected).abs() < 3.0, "{frequency} {result}");
    }
    only_noise(rest(first, &mpx, &MPX), -3.0);
}

#[test]
fn the_peak_deviation_is_in_the_limits_of_the_itu() {
    // Recommendation ITU-R SM.1268-5, Table 3: 2 kHz up to 80 kHz.
    for (frequency, deviation) in [(1000.0, 75e3), (15_000.0, 75e3), (400.0, 20e3)] {
        let tones = [(frequency, deviation)];
        let (_, mpx) = tune(&radio(vec![station(CARRIER, -3.0, &tones)]));
        let peak = mpx.iter().fold(0.0_f64, |peak, hz| peak.max(hz.abs()));
        println!("{frequency} Hz: {:.0} Hz too high", peak - deviation);
        assert!((peak - deviation).abs() < 700.0, "{frequency} {peak}");
    }
}

#[test]
fn uses_the_corrected_values_of_the_crystal() {
    let mut radio = radio(vec![station(CARRIER, -3.0, &[])]);
    radio.crystal_ppm = -100.0;
    let (_, mpx) = tune(&radio);
    let carrier = mean(mpx.iter().copied());
    assert!(carrier.abs() < 1.0, "{carrier}");
}

#[test]
fn other_stations_do_not_change_the_result() {
    // The same level at 400 kHz, and 10 dB more at 800 kHz.
    let (first, mpx) = tune(&radio(vec![
        station(CARRIER, -16.0, &MPX),
        station(CARRIER + 400e3, -16.0, &[(700.0, 75e3)]),
        station(CARRIER - 400e3, -16.0, &[(900.0, 75e3)]),
        station(CARRIER + 800e3, -6.0, &[(1100.0, 75e3)]),
    ]));
    for (frequency, expected) in MPX {
        let result = deviation(first, &mpx, frequency);
        println!("{frequency} Hz: {:.2} Hz", result - expected);
        assert!((result - expected).abs() < 10.0, "{frequency} {result}");
    }
    only_noise(rest(first, &mpx, &MPX), -16.0);
}

#[test]
fn receives_a_station_above_the_centre() {
    let mut radio = radio(vec![station(CARRIER + 250.0, -3.0, &MPX)]);
    radio.centre_hz = 103.9e6;
    let mut bytes = Vec::new();
    radio.samples(240_000).read_to_end(&mut bytes).unwrap();
    let mut tuner = Tuner::new(CARRIER, 103.9e6, RATE, |_| 1.0).unwrap();
    let first = tuner.next_output();
    let mut mpx = Vec::new();
    tuner.process(&bytes, &mut mpx);
    // The positive direction of the frequency must stay positive.
    let result = deviation(first, &mpx[..43_200], 400.0);
    assert!((result - 30e3).abs() < 30.0, "{result}");
    assert!((mean(mpx[..43_200].iter().copied()) - 250.0).abs() < 10.0);
}

#[test]
fn continues_with_the_correct_time_after_a_gap() {
    let radio = radio(vec![station(CARRIER, -3.0, &MPX)]);
    let mut bytes = Vec::new();
    radio.samples(50_000).read_to_end(&mut bytes).unwrap();
    let mut tuner = Tuner::new(CARRIER, CENTRE, RATE, |_| 1.0).unwrap();
    let first = tuner.next_output();
    let mut all = Vec::new();
    tuner.process(&bytes, &mut all);
    tuner.restart(20_003);
    let next = tuner.next_output();
    let mut output = Vec::new();
    tuner.process(&bytes[2 * 20_003..], &mut output);
    assert!(output == all[(next - first) as usize..]);
}

#[test]
fn refuses_a_station_at_the_wrong_position() {
    for station in [CENTRE, CENTRE - 621e3, CENTRE + 300e3, f64::NAN] {
        assert!(Tuner::new(station, CENTRE, RATE, |_| 1.0).is_err());
    }
    let error = Tuner::new(104.9e6, CENTRE, RATE, |_| 1.0).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the station is -200000 Hz from the centre of the receiver, but it must be 600000 Hz below or above it"
    );
}
