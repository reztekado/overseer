// SPDX-License-Identifier: AGPL-3.0-only

//! The speech meter with a real voice. `tests/speech/README.md` contains the
//! source of the voice.

use overseer_audio::{Error, Speech, SpeechMeter, SpeechNetworks};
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

/// The noise of the comparison with Desvio75.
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

/// The expected values come from a run of Desvio75 with the same signals.
///
/// They also show the known limit of the method: the level of the signal
/// changes the result.
#[test]
fn clarity_agrees_with_desvio75() {
    let voice = voice();
    let noise = soft_noise(voice.len());
    // The level of the voice above the noise, the level of the mix, and the
    // clarity.
    let cases = [
        (None, 0.0, 95.497),
        (None, -20.0, 87.698),
        (Some(10.0_f32), 0.0, 77.703),
        (Some(4.0), 0.0, 56.429),
        (Some(4.0), -20.0, 12.274),
    ];
    std::thread::scope(|scope| {
        for (above_noise, level, expected) in cases {
            let (voice, noise) = (&voice, &noise);
            scope.spawn(move || {
                let amount =
                    above_noise.map_or(0.0, |db| rms(voice) / rms(noise) * 10_f32.powf(-db / 20.0));
                let gain = 10_f32.powf(level / 20.0);
                let mix = voice.iter().zip(noise);
                let mix: Vec<f32> = mix.map(|(x, n)| gain * (x + amount * n)).collect();
                let clarity = measure(&at_48_khz(&mix, 12))[11].unwrap().clarity;
                assert!(
                    (clarity - expected).abs() < 0.05,
                    "{above_noise:?} {level}: {clarity}, not {expected}"
                );
            });
        }
    });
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
