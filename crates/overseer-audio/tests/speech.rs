// SPDX-License-Identifier: AGPL-3.0-only

//! The speech meter with a real voice. `tests/speech/README.md` contains the
//! source of the voice.

use overseer_audio::{Channel, Error, Meter, Speech, SpeechMeter, SpeechNetworks};
use overseer_sim::audio::noise;

const RATE: u32 = 48_000;

fn networks() -> SpeechNetworks {
    SpeechNetworks::read(include_bytes!("../../../speech/speech.safetensors")).unwrap()
}

/// 6 s of Portuguese speech at 16 kHz.
fn voice() -> Vec<f32> {
    let samples = include_bytes!("speech/voice.wav")[44..].as_chunks::<2>().0;
    let value = |&x| f32::from(i16::from_le_bytes(x)) / 32_768.0;
    samples.iter().map(value).collect()
}

/// Repeats a signal with 16 kHz, and changes it to 48 kHz with straight lines
/// between the samples.
fn at_48_khz(signal: &[f32], seconds: usize) -> Vec<f64> {
    let sample = |n: usize| {
        let position = n as f64 / 3.0;
        let (whole, part) = (position as usize, position.fract() as f32);
        let value = |n: usize| signal[n % signal.len()];
        f64::from(value(whole) * (1.0 - part) + value(whole + 1) * part)
    };
    (0..seconds * RATE as usize).map(sample).collect()
}

/// The result at the end of each second.
fn measure(signal: &[f64]) -> Vec<Option<Speech>> {
    let mut meter = SpeechMeter::new(&networks(), RATE).unwrap();
    let second = |second: &[f64]| {
        meter.process(second, second);
        meter.speech()
    };
    signal.chunks(RATE as usize).map(second).collect()
}

/// Noise with less energy at high frequencies.
fn soft_noise(samples: usize) -> Vec<f32> {
    let (mut state, mut last) = (1_u32, 0.0_f32);
    let next = |_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        last = 0.9 * last + 0.1 * (state as f32 / u32::MAX as f32 - 0.5);
        last
    };
    (0..samples).map(next).collect()
}

fn rms(signal: &[f32]) -> f32 {
    (signal.iter().map(|x| x * x).sum::<f32>() / signal.len() as f32).sqrt()
}

/// The voice with noise. `above_noise` is its level above the noise in dB, and
/// `level` is the change of the level of the mix in dB.
fn mix(above_noise: Option<f32>, level: f32) -> Vec<f32> {
    let voice = voice();
    let noise = soft_noise(voice.len());
    let amount = above_noise.map_or(0.0, |db| {
        rms(&voice) / rms(&noise) * 10_f32.powf(-db / 20.0)
    });
    let gain = 10_f32.powf(level / 20.0);
    let mix = voice.iter().zip(noise);
    mix.map(|(x, n)| gain * (x + amount * n)).collect()
}

/// The volume of the full signal has no effect, and noise decreases the
/// clarity. Without the anchor, the mix with 4 dB had 56 % at 0 dB and 12 % at
/// -20 dB.
#[test]
fn noise_changes_the_clarity_and_the_volume_does_not() {
    let clarity = |above_noise| {
        let [usual, quiet] = std::thread::scope(|scope| {
            [0.0, -20.0]
                .map(|level| {
                    scope.spawn(move || measure(&at_48_khz(&mix(above_noise, level), 12))[11])
                })
                .map(|result| result.join().unwrap().unwrap())
        });
        assert!(
            (usual.clarity - quiet.clarity).abs() < 1.0,
            "{above_noise:?}: {usual:?} {quiet:?}"
        );
        assert!((usual.loudness - quiet.loudness - 20.0).abs() < 0.1);
        assert!(usual.above_programme.abs() < 2.0 && quiet.above_programme.abs() < 2.0);
        usual.clarity
    };
    let [clean, little, much] = [None, Some(10.0), Some(4.0)].map(clarity);
    assert!(clean > 90.0, "{clean}");
    assert!((70.0..85.0).contains(&little), "{little}");
    assert!((45.0..65.0).contains(&much), "{much}");
}

/// A voice that is much quieter than the programme before it gets a low value.
/// LUFS-L is the loudness of the voice after 10 s, but LUFS-I keeps the value
/// low. Without the loud programme, the same voice has no decrease.
#[test]
fn a_quiet_voice_after_a_loud_programme_decreases_the_clarity() {
    let after_a_loud_programme = |level: f64| {
        let voice = at_48_khz(&voice(), 22);
        let gain = 10_f64.powf(level / 20.0);
        // The loudness of this noise is that of the voice.
        let mut signal = noise(1.0, 12 * RATE as usize, 1);
        let loudness = |signal: &[f64]| {
            let mut meter = Meter::new(RATE, &[Channel::Front; 2]).unwrap();
            meter.process(&[signal, signal], |_| {});
            meter.summary().integrated.unwrap()
        };
        let change = 10_f64.powf((loudness(&voice) - loudness(&signal)) / 20.0);
        signal.iter_mut().for_each(|x| *x *= change);
        signal.extend(voice.iter().map(|x| gain * x));
        let results = measure(&signal);
        [results[17].unwrap(), results[33].unwrap()]
    };
    let [start, _] = after_a_loud_programme(0.0);
    assert!(start.clarity > 85.0, "{start:?}");
    let [start, end] = after_a_loud_programme(-12.0);
    assert!(
        start.clarity < 50.0 && start.above_programme < -9.0,
        "{start:?}"
    );
    assert!(
        end.clarity < 80.0 && (-10.0..-6.0).contains(&end.above_programme),
        "{end:?}"
    );
    let alone = measure(&at_48_khz(&mix(None, -12.0), 22))[21].unwrap();
    assert!(
        alone.clarity > 85.0 && alone.above_programme > -2.0,
        "{alone:?}"
    );
}

/// Loud music after the voice is not an error of the voice.
#[test]
fn a_loud_programme_after_the_voice_has_no_effect() {
    let mut signal = at_48_khz(&mix(None, -12.0), 8);
    signal.extend(noise(0.5, RATE as usize, 1));
    let results = measure(&signal);
    let [before, after] = [results[7].unwrap(), results[8].unwrap()];
    assert!(
        (before.clarity - after.clarity).abs() < 10.0,
        "{before:?} {after:?}"
    );
}

#[test]
fn results_need_speech() {
    let mut signal = at_48_khz(&voice(), 8);
    signal.extend(noise(0.1, 6 * RATE as usize, 1));
    let results = measure(&signal);
    assert!(results[0].is_none());
    // The loudness is that of the speech, without the pauses.
    let loudness = results[7].unwrap().loudness;
    assert!((-25.0..-22.0).contains(&loudness), "{loudness}");
    // The values stay for some time, and then stop.
    assert!(results[8].is_some() && results[12].is_none() && results[13].is_none());
    assert!(measure(&vec![0.0; 3 * RATE as usize])[2].is_none());
}

#[test]
fn block_sizes_and_a_restart_do_not_change_a_bit() {
    let signal = at_48_khz(&voice(), 5);
    let networks = networks();
    // At 22 050 Hz, the blocks have two different lengths.
    for rate in [22_050, 48_000] {
        let mut meter = SpeechMeter::new(&networks, rate).unwrap();
        let mut results = Vec::new();
        for size in [signal.len(), 1023, 7] {
            for block in signal.chunks(size) {
                meter.process(block, block);
            }
            results.push(meter.speech().unwrap());
            meter.restart();
            assert!(meter.speech().is_none());
        }
        assert!(results[0] == results[1] && results[0] == results[2]);
    }
}

#[test]
fn invalid_samples_have_no_effect_later() {
    let mut signal = at_48_khz(&voice(), 5);
    signal[1000] = f64::NAN;
    signal[2000] = f64::INFINITY;
    let speech = measure(&signal)[4].unwrap();
    assert!(speech.clarity > 70.0 && speech.loudness < 0.0);
}

#[test]
fn refuses_rates_and_files_that_are_not_suitable() {
    let networks = networks();
    let error = |rate| SpeechMeter::new(&networks, rate).unwrap_err();
    assert_eq!(error(7999), Error::SampleRate(7999));
    assert_eq!(error(11_025), Error::SpeechSampleRate(11_025));
    for rate in [16_000, 32_000, 44_100, 96_000, 192_000, 384_000] {
        assert!(SpeechMeter::new(&networks, rate).is_ok(), "{rate}");
    }
    let file = include_bytes!("../../../speech/speech.safetensors");
    for file in [&file[..0], &file[..1000], &file[..file.len() - 2]] {
        assert_eq!(
            SpeechNetworks::read(file).unwrap_err(),
            Error::SpeechNetworks
        );
    }
}
