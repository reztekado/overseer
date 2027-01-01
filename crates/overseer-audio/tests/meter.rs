// SPDX-License-Identifier: AGPL-3.0-only

//! The behaviour of the meter for signals with known values.

use overseer_audio::{Channel, Error, Meter, Step, Summary};
use overseer_sim::audio::{noise, tones};

const STEREO: [Channel; 2] = [Channel::Front; 2];

#[track_caller]
fn near(value: f64, expected: f64, limit: f64) {
    assert!((value - expected).abs() <= limit, "{value}, not {expected}");
}

#[test]
fn block_sizes_do_not_change_a_bit() {
    for rate in [11_025, 44_100, 96_000] {
        let (left, right) = (noise(0.3, 400_000, 1), noise(0.1, 400_000, 2));
        let mut expected: Option<(Vec<Step>, Summary)> = None;
        for size in [400_000, 480, 1, 1023] {
            let mut meter = Meter::new(rate, &STEREO).unwrap();
            let mut steps = Vec::new();
            for (left, right) in left.chunks(size).zip(right.chunks(size)) {
                meter.process(&[left, right], |step| steps.push(step.clone()));
            }
            meter.restart();
            let result = (steps, meter.summary());
            assert!(expected.get_or_insert(result.clone()) == &result, "{size}");
        }
    }
}

#[test]
fn shows_levels_peaks_and_dc() {
    let mut signal = tones(48_000, 997.0, &[(0.0, 5.0)]);
    for sample in &mut signal {
        *sample = *sample * 0.5 + 0.1;
    }
    let mut meter = Meter::new(48_000, &[Channel::Front]).unwrap();
    meter.process(&[&signal], |_| {});
    let summary = meter.summary();
    let channel = summary.channels[0];
    near(channel.sample_peak_db, 20.0 * 0.6_f64.log10(), 0.001);
    near(channel.dc, 0.1, 1e-4);
    near(channel.rms_db, 10.0 * (0.25_f64 + 0.02).log10(), 0.001);
    assert_eq!(channel.clips, 0);
    assert_eq!(summary.stereo, None);
    assert_eq!(summary.samples, 240_000);
}

#[test]
fn one_channel_can_count_as_two() {
    // BS.1770: a full-scale sine with 997 Hz on one channel has -3.01 LUFS.
    let signal = tones(48_000, 997.0, &[(0.0, 2.0)]);
    for (channel, expected) in [(Channel::Front, -3.01), (Channel::DualMono, 0.0)] {
        let mut meter = Meter::new(48_000, &[channel]).unwrap();
        meter.process(&[&signal], |_| {});
        near(meter.summary().integrated.unwrap(), expected, 0.01);
    }
}

#[test]
fn audio_above_24_khz_is_not_in_the_loudness() {
    let signal = tones(48_000, 1000.0, &[(-23.0, 4.0)]);
    let mut meter = Meter::new(48_000, &STEREO).unwrap();
    meter.process(&[&signal, &signal], |_| {});
    let expected = meter.summary().integrated.unwrap();
    for rate in [88_200, 96_000, 176_400, 192_000, 384_000] {
        let audio = tones(rate, 1000.0, &[(-23.0, 4.0)]);
        let high = tones(rate, 30_000.0, &[(-3.0, 4.0)]);
        let signal: Vec<f64> = audio.iter().zip(&high).map(|(a, b)| a + b).collect();
        let mut meter = Meter::new(rate, &STEREO).unwrap();
        meter.process(&[&signal, &signal], |_| {});
        let summary = meter.summary();
        near(summary.integrated.unwrap(), expected, 0.005);
        assert!(summary.channels[0].sample_peak_db > -3.1);
    }
}

#[test]
fn a_gap_does_not_mix_the_audio_before_and_after_it() {
    let (loud, soft) = (
        tones(48_000, 1000.0, &[(-10.0, 3.5)]),
        tones(48_000, 1000.0, &[(-40.0, 3.5)]),
    );
    let mut meter = Meter::new(48_000, &STEREO).unwrap();
    meter.process(&[&loud, &loud], |_| {});
    meter.restart();
    let mut steps = Vec::new();
    meter.process(&[&soft, &soft], |step| steps.push(step.clone()));
    assert!(steps[..39].iter().all(|step| step.momentary.is_none()));
    assert!(steps[..299].iter().all(|step| step.short_term.is_none()));
    for step in &steps {
        for value in [step.momentary, step.short_term].into_iter().flatten() {
            near(value, -40.0, 0.1);
        }
    }
    let summary = meter.summary();
    near(summary.largest_momentary.unwrap(), -10.0, 0.1);
    near(summary.integrated.unwrap(), -10.0, 0.1);
    assert_eq!(summary.samples, 7 * 48_000);
}

#[test]
fn includes_the_last_samples_in_the_peaks() {
    let mut signal = vec![0.0; 1000];
    signal[999] = 0.5;
    let mut meter = Meter::new(48_000, &[Channel::Front]).unwrap();
    meter.process(&[&signal], |_| {});
    meter.restart();
    let channel = meter.summary().channels[0];
    near(channel.sample_peak_db, -6.0206, 1e-4);
    near(channel.true_peak_db, -6.0206, 1e-4);
}

#[test]
fn a_sudden_start_or_stop_does_not_increase_the_true_peak() {
    // Each part starts and stops at the peak of the sine. With silence around
    // it, the true peak would be too high.
    let signal: Vec<f64> = tones(48_000, 1000.0, &[(-6.0, 1.0)])[12..].to_vec();
    let mut meter = Meter::new(48_000, &[Channel::Front]).unwrap();
    for part in [&signal[..4801], &signal[..9601]] {
        meter.process(&[part], |_| {});
        meter.restart();
    }
    near(meter.summary().channels[0].true_peak_db, -6.0, 0.001);
}

#[test]
fn counts_clips_and_invalid_samples() {
    let mut signal = vec![0.0; 4800];
    signal[100..102].fill(1.0);
    // This clip is in two steps.
    signal[478..483].fill(-1.0);
    signal[1000..1003].fill(32_767.0 / 32_768.0);
    signal[2000] = f64::NAN;
    signal[2001] = f64::INFINITY;
    signal[2002] = -1e300;
    let mut meter = Meter::new(48_000, &[Channel::Front]).unwrap();
    meter.process(&[&signal], |_| {});
    let channel = meter.summary().channels[0];
    assert_eq!((channel.clips, channel.invalid), (2, 3));
    assert!(channel.rms_db.is_finite());
}

#[test]
fn shows_the_peak_to_loudness_ratios() {
    // A tone has the same ratio at each level: -23 dBFS is -23 LUFS.
    let signal = tones(48_000, 1000.0, &[(-23.0, 5.0)]);
    let mut meter = Meter::new(48_000, &STEREO).unwrap();
    meter.process(&[&signal, &signal], |_| {});
    let summary = meter.summary();
    near(summary.peak_to_loudness.unwrap(), 0.0, 0.1);
    near(summary.smallest_peak_to_short_term.unwrap(), 0.0, 0.1);

    // After a step of 20 dB, the peak falls by 0.5 dB each second.
    let signal = tones(48_000, 1000.0, &[(-10.0, 1.0), (-30.0, 9.0)]);
    let mut meter = Meter::new(48_000, &STEREO).unwrap();
    let mut last = None;
    meter.process(&[&signal, &signal], |step| last = step.peak_to_short_term);
    near(last.unwrap(), 20.0 - 4.5, 0.1);
}

#[test]
fn silence_and_short_signals_have_no_loudness() {
    let mut meter = Meter::new(48_000, &STEREO).unwrap();
    let empty = meter.summary();
    assert_eq!((empty.samples, empty.integrated), (0, None));
    let silence = vec![0.0; 48_000 * 4];
    let mut last = None;
    meter.process(&[&silence, &silence], |step| last = Some(step.clone()));
    let last = last.unwrap();
    assert_eq!(last.momentary, Some(f64::NEG_INFINITY));
    assert_eq!(last.short_term, Some(f64::NEG_INFINITY));
    assert_eq!(last.peak_to_short_term, None);
    let summary = meter.summary();
    assert_eq!(summary.integrated, None);
    assert_eq!(summary.loudness_range, None);
    assert_eq!(summary.peak_to_loudness, None);
    assert_eq!(summary.channels[0].true_peak_db, f64::NEG_INFINITY);
    assert_eq!(summary.stereo.unwrap().correlation(), None);
}

#[test]
fn refuses_incorrect_settings() {
    for rate in [0, 7999, 384_001] {
        let error = Meter::new(rate, &STEREO).unwrap_err();
        assert_eq!(error, Error::SampleRate(rate));
    }
    assert_eq!(Meter::new(48_000, &[]).unwrap_err(), Error::NoChannels);
}
