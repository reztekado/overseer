// SPDX-License-Identifier: AGPL-3.0-only

//! The signals above RDS, with calculated stations.

use std::f64::consts::TAU;
use std::io::Read;

use overseer_fm::rds;
use overseer_fm::secondary::{Kind, Receiver, Signal};
use overseer_fm::tuner::Tuner;
use overseer_sim::radio::{Radio, Station, Tone};
use overseer_sim::rds::{Rds, RdsSamples, bits, bits_type_c};

const SECONDS: usize = 6;

/// Numbers from 0 to 1 without an order.
fn random(seed: u64) -> impl FnMut() -> f64 {
    let mut state = 88_172_645_463_325_252 ^ seed;
    move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 11) as f64 + 0.5) / 2_f64.powi(53)
    }
}

/// The groups of the 57 kHz subcarrier.
fn main_bits() -> Vec<bool> {
    let groups: Vec<[u16; 4]> = (0..97)
        .map(|n: u16| [0xC123, 0x2400 | (n % 16), n, n.wrapping_mul(40_503)])
        .collect();
    bits(&groups)
}

fn rds(deviation_hz: f64) -> Rds {
    Rds {
        deviation_hz,
        subcarrier_hz: 57e3,
        periods: 48.0,
        delay: 0.0,
        phase_degrees: 0.0,
        bits: main_bits(),
    }
}

/// A stream of RDS2. Some of its groups have the bit in the block 2 that is the
/// version in the other types.
fn upper(stream: usize, deviation_hz: f64) -> Rds {
    let mut random = random(stream as u64);
    let mut word = || (random() * 65_536.0) as u16;
    let groups: Vec<[u16; 4]> = (0..89)
        .map(|_| [0x2000 | word() >> 4, word(), word(), word()])
        .collect();
    Rds::upper(stream, deviation_hz, bits_type_c(&groups))
}

/// An MPX signal with a pilot, RDS, these streams, noise with this rms value in the
/// full band of 240 kHz, and a different signal.
fn mpx(streams: &[Rds], noise_hz: f64, other: impl Fn(f64) -> f64) -> Vec<f64> {
    let mut samples: Vec<RdsSamples> = streams
        .iter()
        .chain([&rds(2000.0)])
        .map(|rds| RdsSamples::new(rds, 480e3))
        .collect();
    let mut random = random(0);
    (0..480_000 * SECONDS)
        .map(|n| {
            let time = n as f64 / 480e3;
            let pilot = 6750.0 * (TAU * 19e3 * time).cos();
            let noise = (-2.0 * random().ln()).sqrt() * (TAU * random()).cos();
            let rds: f64 = samples.iter_mut().map(RdsSamples::next_sample).sum();
            pilot + rds + noise_hz * noise + other(time)
        })
        .collect()
}

fn receive(mpx: &[f64]) -> Vec<Signal> {
    let (mut rds, mut receiver) = (rds::Receiver::new(480e3), Receiver::new(480e3));
    for block in mpx.chunks(65_536) {
        rds.process(block, |_| {});
        receiver.process(block);
    }
    let counts = rds.blocks().counts();
    assert!(counts.blocks > 50 && counts.errors < counts.blocks / 5);
    let signals = receiver.signals(&rds).unwrap();
    println!("{signals:?}");
    signals
}

fn check_streams(signals: &[Signal], streams: &[Rds], largest_error: f64) {
    assert_eq!(signals.len(), streams.len(), "{signals:?}");
    for (signal, stream) in signals.iter().zip(streams) {
        let number = [66.5e3, 71.25e3, 76e3]
            .iter()
            .position(|x| *x == stream.subcarrier_hz);
        assert_eq!(signal.kind, Kind::Rds2(number.unwrap() as u8 + 1));
        let [smallest, largest] = signal.deviation_hz;
        let level = (smallest + largest) / 2.0;
        let error = (level / stream.deviation_hz - 1.0).abs();
        assert!(error < largest_error, "{level}");
        assert!((smallest..=largest).contains(&stream.deviation_hz));
        let middle = (signal.from_hz + signal.to_hz) / 2.0;
        assert!((middle - stream.subcarrier_hz).abs() < 0.1, "{middle}");
    }
}

#[test]
fn finds_and_measures_each_stream_of_rds2() {
    for streams in [
        vec![upper(1, 2000.0)],
        vec![upper(2, 1000.0)],
        vec![upper(3, 7500.0)],
        vec![upper(1, 2000.0), upper(2, 2000.0), upper(3, 2000.0)],
        // A strong stream is next to a weak one.
        vec![upper(1, 1000.0), upper(2, 4000.0), upper(3, 1000.0)],
    ] {
        check_streams(&receive(&mpx(&streams, 100.0, |_| 0.0)), &streams, 0.01);
    }
}

#[test]
fn finds_rds2_in_strong_noise() {
    // The ratio of a symbol to its noise is 10 dB.
    let streams = [upper(1, 2000.0), upper(2, 2000.0), upper(3, 2000.0)];
    let mpx = mpx(&streams, 6360.0, |_| 0.0);
    let mut receiver = Receiver::new(480e3);
    receiver.process(&mpx);
    let signals = receiver.signals(&rds::Receiver::new(480e3)).unwrap();
    println!("{signals:?}");
    check_streams(&signals, &streams, 0.03);
}

#[test]
fn a_different_signal_is_not_rds2() {
    /// A tone in the channel.
    fn tone(hz: f64, time: f64) -> f64 {
        (TAU * hz * time).sin()
    }
    type Other = (f64, f64, f64, fn(f64) -> f64);
    let others: [Other; 5] = [
        // FM audio at 67 kHz with a deviation of 5 kHz.
        (67e3, 7500.0, 1.0, |t| {
            (TAU * 67e3 * t + 5.0 * tone(1000.0, t) + 2.0 * tone(370.0, t)).cos()
        }),
        // The same at 92 kHz.
        (92e3, 7500.0, 1.0, |t| {
            (TAU * 92e3 * t + 5.0 * tone(1000.0, t)).cos()
        }),
        // A tone, as from a harmonic of the pilot.
        (76e3, 500.0, 1.0, |t| (TAU * 76e3 * t).cos()),
        // AM with a modulation of 100 %.
        (71.25e3, 2000.0, 2.0, |t| {
            (1.0 + tone(1187.5, t)) * (TAU * 71.25e3 * t).cos()
        }),
        // Data with two frequencies and the bit rate of RDS.
        (66.5e3, 2000.0, 1.0, |t| {
            let bit = (t * 1187.5) as u64;
            let side = if bit * bit % 7 < 3 { 1.0 } else { -1.0 };
            (TAU * (66.5e3 + side * 1187.5) * t).cos()
        }),
    ];
    for (frequency, level, peak, signal) in others {
        let signals = receive(&mpx(&[], 100.0, |t| level * signal(t)));
        let [signal] = signals[..] else {
            panic!("{frequency}: {signals:?}");
        };
        assert_eq!(signal.kind, Kind::Unknown, "{frequency}");
        assert!(signal.from_hz < frequency && signal.to_hz > frequency);
        let [smallest, largest] = signal.deviation_hz;
        assert!((smallest..=largest).contains(&(level * peak)));
    }
}

#[test]
fn the_symbols_of_rds_without_its_blocks_are_not_rds2() {
    let mut random = random(5);
    let bits = (0..10_007).map(|_| random() < 0.5).collect();
    let signals = receive(&mpx(&[Rds::upper(2, 2000.0, bits)], 100.0, |_| 0.0));
    let [signal] = signals[..] else {
        panic!("{signals:?}");
    };
    assert_eq!(signal.kind, Kind::Unknown);
    let [smallest, largest] = signal.deviation_hz;
    assert!((smallest..=largest).contains(&2000.0));
    // The two methods for the rms value agree.
    assert!((signal.rms_hz - 1000.0).abs() < 40.0);
}

#[test]
fn a_copy_of_rds_is_not_rds2() {
    // Distortion of RDS and the pilot: the same data and the same time at 76 kHz.
    let copy = Rds {
        subcarrier_hz: 76e3,
        periods: 64.0,
        ..rds(400.0)
    };
    let signals = receive(&mpx(&[copy], 100.0, |_| 0.0));
    let [signal] = signals[..] else {
        panic!("{signals:?}");
    };
    assert_eq!(signal.kind, Kind::RdsCopy);
}

#[test]
fn finds_rds2_together_with_a_different_signal() {
    let streams = [upper(1, 2000.0)];
    let signals = receive(&mpx(&streams, 100.0, |t| {
        3000.0 * (TAU * 92e3 * t + 3.0 * (TAU * 800.0 * t).sin()).cos()
    }));
    assert_eq!(signals.len(), 2);
    check_streams(&signals[..1], &streams, 0.01);
    assert_eq!(signals[1].kind, Kind::Unknown);
}

#[test]
fn noise_and_a_short_time_give_no_signal() {
    let mpx = mpx(&[], 1000.0, |_| 0.0);
    assert!(receive(&mpx).is_empty());
    let rds = rds::Receiver::new(480e3);
    let mut receiver = Receiver::new(480e3);
    receiver.process(&mpx[..950_000]);
    assert_eq!(receiver.signals(&rds), None);
    receiver.process(&mpx[950_000..1_000_000]);
    assert!(receiver.signals(&rds).is_some());
    receiver.restart();
    assert_eq!(receiver.signals(&rds), None);
}

/// The full path: 8-bit samples of a stereo station with strong modulation.
fn check_radio_path(level_db: f64, streams: &[Rds]) {
    let tones = [
        (1000.0, 30e3),
        (15_000.0, 8e3),
        (19_000.0, 6750.0),
        (23_000.0, 8e3),
        (53_000.0, 8e3),
    ];
    let mut rds = vec![rds(2000.0)];
    rds.extend_from_slice(streams);
    let radio = Radio {
        centre_hz: 105.1e6,
        sample_rate: 2.4e6,
        crystal_ppm: 0.0,
        noise_steps: 0.6,
        dc_steps: [0.1, -0.1],
        stations: vec![Station {
            carrier_hz: 104.5e6 + 300.0,
            level_db,
            tones: tones
                .iter()
                .map(|&(frequency_hz, deviation_hz)| Tone {
                    frequency_hz,
                    deviation_hz,
                })
                .collect(),
            rds,
            echoes: vec![],
        }],
        seed: 9,
    };
    let mut bytes = Vec::new();
    let samples = if streams.is_empty() {
        7_200_000
    } else {
        12_000_000
    };
    radio.samples(samples).read_to_end(&mut bytes).unwrap();
    let mut tuner = Tuner::new(104.5e6, 105.1e6, 2.4e6, |_| 1.0).unwrap();
    let mut mpx = Vec::new();
    tuner.process(&bytes, &mut mpx);
    let signals = receive(&mpx);
    check_streams(&signals, streams, 0.02);
}

#[test]
fn a_strong_station_without_rds2_gives_no_wrong_signal() {
    check_radio_path(-3.0, &[]);
}

#[test]
fn a_weak_station_without_rds2_gives_no_wrong_signal() {
    check_radio_path(-35.0, &[]);
}

#[test]
fn the_radio_path_keeps_rds2() {
    check_radio_path(-3.0, &[1, 2, 3].map(|n| upper(n, 2000.0)));
}

#[test]
fn the_radio_path_keeps_rds2_of_a_weak_station() {
    check_radio_path(-20.0, &[1, 2, 3].map(|n| upper(n, 2000.0)));
}
