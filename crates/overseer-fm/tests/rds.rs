// SPDX-License-Identifier: AGPL-3.0-only

//! The RDS receiver with calculated stations.

use std::f64::consts::TAU;
use std::io::Read;

use overseer_fm::rds::blocks::{Block, Group};
use overseer_fm::rds::{PilotPhase, Receiver};
use overseer_fm::tuner::Tuner;
use overseer_sim::radio::{Radio, Station, Tone};
use overseer_sim::rds::{Rds, RdsSamples, bits};

/// The number of groups in the message. It has no simple relation to one second.
const GROUPS: u16 = 97;

/// Groups with different data. The data of the block 3 is the number.
fn message() -> Vec<[u16; 4]> {
    (0..GROUPS)
        .map(|n| [0xC123, 0x2400 | (n % 16), n, n.wrapping_mul(40_503)])
        .collect()
}

fn rds(deviation_hz: f64, phase_degrees: f64, offset_hz: f64) -> Rds {
    Rds {
        deviation_hz,
        subcarrier_hz: 57e3 + offset_hz,
        periods: 48.0,
        delay: 0.0,
        phase_degrees,
        bits: bits(&message()),
    }
}

/// An MPX signal without the radio path: RDS, a pilot, and noise with this rms
/// value in Hz in the full band of 240 kHz.
fn mpx(rds: &Rds, pilot_hz: f64, noise_hz: f64, seconds: usize) -> Vec<f64> {
    let mut samples = RdsSamples::new(rds, 480e3);
    let mut state = 88_172_645_463_325_252_u64;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 11) as f64 + 0.5) / 2_f64.powi(53)
    };
    (0..480_000 * seconds)
        .map(|n| {
            let pilot = pilot_hz * (TAU * 19.0 * (n % 480) as f64 / 480.0).cos();
            let noise = (-2.0 * random().ln()).sqrt() * (TAU * random()).cos();
            samples.next_sample() + pilot + noise_hz * noise
        })
        .collect()
}

fn receive(mpx: &[f64], block: usize) -> (Receiver, Vec<Group>) {
    let mut receiver = Receiver::new(480e3);
    let mut groups = Vec::new();
    for block in mpx.chunks(block) {
        receiver.process(block, |group| groups.push(group));
    }
    (receiver, groups)
}

/// All the groups after the first one must be in the message, in its sequence.
fn check_groups(groups: &[Group]) {
    let message = message();
    let Block::Correct(first) = groups[1][2] else {
        panic!("{:?}", groups[1]);
    };
    for (n, group) in groups.iter().skip(1).enumerate() {
        let sent = message[(usize::from(first) + n) % message.len()];
        assert_eq!(*group, sent.map(Block::Correct), "{n}");
    }
}

#[test]
fn a_clean_signal_has_the_correct_values_and_no_errors() {
    for (deviation, phase, offset) in [
        (1000.0, 0.0, 0.0),
        (2000.0, 90.0, 0.0),
        (7500.0, 30.0, 0.0),
        (2000.0, 10.0, 6.0),
        (2000.0, 0.0, -12.0),
    ] {
        let rds = rds(deviation, phase, offset);
        let (receiver, groups) = receive(&mpx(&rds, 6750.0, 0.0, 6), 65_536);
        let result = receiver.measurement().unwrap();
        println!("{} groups, {result:?}", groups.len());
        check_groups(&groups);
        assert!(receiver.has_rds());
        // 6 s have 68.5 groups. The receiver keeps the last 0.9 s.
        assert!(groups.len() >= 56, "{}", groups.len());
        assert!((result.deviation_hz / deviation - 1.0).abs() < 1e-3);
        assert!((result.frequency_hz - rds.subcarrier_hz).abs() < 0.001);
        match result.phase {
            PilotPhase::Locked { degrees, .. } if offset == 0.0 => {
                assert!((degrees - phase).abs() < 0.1, "{degrees}");
            }
            // The pilot is exactly 19 kHz, so the phase changes.
            PilotPhase::NotLocked if offset != 0.0 => {}
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn the_errors_are_near_the_smallest_possible_number() {
    // The level 2 kHz has this ratio of a symbol to its noise. 27 symbols make a
    // block. The errors of a perfect receiver come from the normal distribution:
    // 2.1 % of the blocks at 10 dB, and 9.2 % at 8.6 dB.
    for (snr, lowest, highest) in [(13.0, 0.0, 0.002), (10.0, 0.01, 0.035), (8.6, 0.07, 0.12)] {
        let noise = 2000.0 / 10_f64.powf(snr / 20.0) / NOISE_PART;
        let (receiver, _) = receive(&mpx(&rds(2000.0, 0.0, 0.0), 6750.0, noise, 30), 65_536);
        let counts = receiver.blocks().counts();
        let rate = counts.errors as f64 / counts.blocks as f64;
        let result = receiver.measurement().unwrap();
        println!("{snr} dB: {rate:.4}, {counts:?}, {result:?}");
        assert!((lowest..=highest).contains(&rate), "{snr}: {rate}");
        assert!(counts.corrected * 10 >= counts.errors * 8);
        assert_eq!(counts.losses, 0);
        assert!((result.signal_to_noise_db - snr).abs() < 0.5);
        let error = (result.deviation_hz - 2000.0).abs();
        assert!(error < result.deviation_uncertainty_hz, "{error}");
        let PilotPhase::Locked {
            degrees,
            uncertainty,
        } = result.phase
        else {
            panic!("{result:?}");
        };
        assert!(degrees.abs() < uncertainty, "{degrees} {uncertainty}");
        assert!((result.frequency_hz - 57e3).abs() < 0.05);
    }
}

/// The noise of a symbol, divided by the noise in the full band of 240 kHz. This is
/// the square root of the sum of the squares of the receiver filters.
const NOISE_PART: f64 = 0.099_48;

#[test]
fn a_signal_without_rds_has_no_result() {
    for noise in [10.0, 1000.0] {
        let (receiver, groups) = receive(&mpx(&rds(0.0, 0.0, 0.0), 6750.0, noise, 20), 65_536);
        assert!(!receiver.has_rds());
        assert_eq!(receiver.measurement(), None);
        assert!(groups.is_empty());
    }
}

#[test]
fn a_mono_station_has_no_phase() {
    let (receiver, groups) = receive(&mpx(&rds(2000.0, 0.0, 3.0), 0.0, 100.0, 4), 65_536);
    check_groups(&groups);
    assert_eq!(receiver.measurement().unwrap().phase, PilotPhase::NoPilot);
}

#[test]
fn the_block_size_does_not_change_the_result() {
    let mpx = mpx(&rds(2000.0, 0.0, 0.0), 6750.0, 1000.0, 3);
    let (receiver, groups) = receive(&mpx, mpx.len());
    for size in [997, 4800, 5137] {
        let (other, other_groups) = receive(&mpx, size);
        assert_eq!(other.measurement(), receiver.measurement());
        assert_eq!(other_groups, groups);
    }
}

#[test]
fn finds_the_signal_again_after_a_gap() {
    let mpx = mpx(&rds(2000.0, 20.0, 0.0), 6750.0, 100.0, 6);
    let mut receiver = Receiver::new(480e3);
    receiver.process(&mpx[..1_440_000], |_| {});
    let blocks = receiver.blocks().counts().blocks;
    receiver.restart();
    assert_eq!(receiver.measurement(), None);
    let mut groups = Vec::new();
    // The new start has a different phase of the two waves.
    receiver.process(&mpx[1_500_007..], |group| groups.push(group));
    check_groups(&groups);
    let counts = receiver.blocks().counts();
    assert!(counts.blocks > blocks + 80 && counts.errors == 0);
    let PilotPhase::Locked { degrees, .. } = receiver.measurement().unwrap().phase else {
        panic!("the phase is not constant");
    };
    assert!((degrees - 20.0).abs() < 0.5, "{degrees}");
}

/// The full path: 8-bit samples of a stereo station with strong modulation.
#[test]
fn the_radio_path_does_not_change_the_result() {
    for (crystal_ppm, level_db, noise_steps) in
        [(0.0, -3.0, 0.5), (100.0, -3.0, 0.5), (0.0, -20.0, 0.6)]
    {
        let tones = [
            (1000.0, 30e3),
            (15_000.0, 8e3),
            (19_000.0, 6750.0),
            // The highest frequency of the stereo signal is the nearest to RDS.
            (23_000.0, 8e3),
            (53_000.0, 8e3),
        ];
        let radio = Radio {
            centre_hz: 105.1e6,
            sample_rate: 2.4e6,
            crystal_ppm,
            noise_steps,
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
                rds: vec![rds(2000.0, 90.0, 0.0)],
                echoes: vec![],
            }],
            seed: 9,
        };
        let mut bytes = Vec::new();
        radio.samples(8_400_000).read_to_end(&mut bytes).unwrap();
        // The tuner does not know the crystal error.
        let mut tuner = Tuner::new(104.5e6, 105.1e6, 2.4e6, |_| 1.0).unwrap();
        let mut mpx = Vec::new();
        tuner.process(&bytes, &mut mpx);
        let (receiver, groups) = receive(&mpx, 65_536);
        check_groups(&groups);
        let result = receiver.measurement().unwrap();
        println!("{} groups, {result:?}", groups.len());
        let error = (result.deviation_hz - 2000.0).abs();
        assert!(error < 20.0, "{error}");
        // A clock that is too fast makes each frequency too low.
        let expected = 57e3 / (1.0 + crystal_ppm * 1e-6);
        assert!((result.frequency_hz - expected).abs() < 0.05);
        let PilotPhase::Locked {
            degrees,
            uncertainty,
        } = result.phase
        else {
            panic!("{result:?}");
        };
        assert!((degrees - 90.0).abs() < uncertainty, "{degrees}");
    }
}
