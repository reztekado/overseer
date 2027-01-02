// SPDX-License-Identifier: AGPL-3.0-only

//! The punch meter with calculated beats.

use std::f64::consts::TAU;

use overseer_audio::{Error, Punch, PunchMeter};

/// Two beats in each second. `rise` is the time of the rise in seconds.
fn beats(frequency: f64, rise: f64) -> impl Fn(f64) -> f64 {
    move |time| {
        let part = time % 0.5;
        let envelope = (part / rise).min(1.0) * (-(part - rise).max(0.0) / 0.08).exp();
        0.5 * envelope * (TAU * frequency * time).sin()
    }
}

fn samples(rate: u32, seconds: u32, signal: impl Fn(f64) -> f64) -> Vec<f64> {
    (0..rate * seconds)
        .map(|n| signal(f64::from(n) / f64::from(rate)))
        .collect()
}

/// The result after 24 s.
fn measure(rate: u32, signal: impl Fn(f64) -> f64) -> Punch {
    let mut meter = PunchMeter::new(rate).unwrap();
    let samples = samples(rate, 24, signal);
    meter.process(&samples, &samples);
    meter.punch().unwrap()
}

#[test]
fn fast_beats_have_more_punch() {
    let fast = measure(48_000, beats(65.0, 0.002));
    let slow = measure(48_000, beats(65.0, 0.08));
    assert!(fast.p95 > slow.p95 + 3.0, "{fast:?} {slow:?}");
    // A constant tone has no transients.
    let tone = measure(48_000, |time| 0.3 * (TAU * 250.0 * time).sin());
    assert!(tone.p95 < -90.0 && tone.mean < -99.0, "{tone:?}");
    assert!(fast.p95m < slow.p95m && slow.p95m < tone.p95m);
}

#[test]
fn the_level_has_no_effect() {
    let signal = beats(125.0, 0.003);
    let high = measure(48_000, &signal);
    let low = measure(48_000, |time| 0.1 * signal(time));
    // After a change of the programme, the level before it has no effect.
    let changed = measure(48_000, |time| {
        signal(time) * if time < 12.0 { 1.0 } else { 0.1 }
    });
    for other in [low, changed] {
        assert!((high.p95 - other.p95).abs() < 0.1, "{high:?} {other:?}");
        assert!((high.mean - other.mean).abs() < 0.1, "{high:?} {other:?}");
    }
}

/// In the listening tests of the authors, the music was mono and had -23 LUFS.
#[test]
fn stereo_has_no_effect() {
    let mono = samples(48_000, 12, beats(125.0, 0.003));
    let side = samples(48_000, 12, |time| 0.3 * (TAU * 440.0 * time).sin());
    let channel = |sign: f64| -> Vec<f64> {
        let samples = mono.iter().zip(&side);
        samples.map(|(mono, side)| mono + sign * side).collect()
    };
    let punch = |left: &[f64], right: &[f64]| {
        let mut meter = PunchMeter::new(48_000).unwrap();
        meter.process(left, right);
        meter.punch().unwrap()
    };
    let expected = punch(&mono, &mono);
    let stereo = punch(&channel(1.0), &channel(-1.0));
    assert!((stereo.p95 - expected.p95).abs() < 1e-3, "{stereo:?}");
    assert!((stereo.mean - expected.mean).abs() < 1e-3, "{stereo:?}");
}

#[test]
fn block_sizes_and_a_restart_do_not_change_a_bit() {
    // At 22 050 Hz, the blocks have two different lengths.
    for rate in [22_050, 48_000] {
        let signal = samples(rate, 11, beats(125.0, 0.003));
        let mut meter = PunchMeter::new(rate).unwrap();
        let mut results = Vec::new();
        for size in [signal.len(), 1023, 7] {
            for block in signal.chunks(size) {
                meter.process(block, block);
            }
            results.push(meter.punch().unwrap());
            meter.restart();
            assert!(meter.punch().is_none());
        }
        assert!(results[0] == results[1] && results[0] == results[2]);
    }
}

#[test]
fn results_start_after_10_s() {
    let mut meter = PunchMeter::new(48_000).unwrap();
    let mut add = |signal: &[f64]| {
        meter.process(signal, signal);
        meter.punch()
    };
    assert!(add(&samples(48_000, 9, beats(125.0, 0.003))).is_none());
    assert!(add(&samples(48_000, 1, beats(125.0, 0.003))).is_some());
    // Silence has no loudness.
    assert!(add(&vec![0.0; 11 * 48_000]).is_none());
}

#[test]
fn invalid_samples_have_no_effect_later() {
    let mut signal = samples(48_000, 12, beats(125.0, 0.003));
    signal[1000] = f64::NAN;
    signal[2000] = f64::INFINITY;
    let mut meter = PunchMeter::new(48_000).unwrap();
    meter.process(&signal, &signal);
    let punch = meter.punch().unwrap();
    assert!(punch.p95.is_finite() && punch.mean.is_finite());
}

#[test]
fn refuses_rates_that_are_not_suitable() {
    let error = |rate| PunchMeter::new(rate).unwrap_err();
    assert_eq!(error(7999), Error::SampleRate(7999));
    assert_eq!(error(48_001), Error::PunchSampleRate(48_001));
    for rate in [
        8000, 11_025, 16_000, 22_050, 24_000, 32_000, 44_100, 88_200, 96_000, 176_400, 192_000,
        384_000,
    ] {
        assert!(PunchMeter::new(rate).is_ok(), "{rate}");
    }
}
