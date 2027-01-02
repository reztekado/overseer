// SPDX-License-Identifier: AGPL-3.0-only

//! Measures a WAV file, to compare the results with a different meter:
//!
//! ```text
//! cargo run --release -p overseer-audio --example measure-wav -- file.wav
//! ```
//!
//! To also measure the speech, add the file with the networks:
//!
//! ```text
//! cargo run --release -p overseer-audio --example measure-wav -- file.wav speech/speech.safetensors
//! ```
//!
//! This is a tool for developers. It reads only usual files, with integers of
//! 16, 24 or 32 bits, or floating-point numbers of 32 or 64 bits.

use std::error::Error;

use overseer_audio::{
    Channel, Meter, PunchMeter, Spectrum, SpeechMeter, SpeechNetworks, SpeechZone, Window,
};

fn main() -> Result<(), Box<dyn Error>> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("give the name of a file")?;
    let wav = Wav::read(&std::fs::read(path)?).ok_or("this WAV file is not supported")?;
    let count = wav.channels.len();
    println!("{} Hz, {count} channels", wav.rate);

    // The usual sequence of the channels in a WAV file.
    let positions: &[Channel] = match count {
        6 => &[
            Channel::Front,
            Channel::Front,
            Channel::Front,
            Channel::LowFrequency,
            Channel::Surround,
            Channel::Surround,
        ],
        _ => &[Channel::Front; 2][..count.min(2)],
    };
    if positions.len() != count {
        return Err("only files with 1, 2 or 6 channels".into());
    }
    let mut meter = Meter::new(wav.rate, positions)?;
    let channels: Vec<&[f64]> = wav.channels.iter().map(Vec::as_slice).collect();
    meter.process(&channels, |_| {});
    meter.restart();
    let summary = meter.summary();
    println!(
        "Duration:             {:.3} s",
        summary.samples as f64 / f64::from(wav.rate)
    );
    print("Integrated loudness", summary.integrated, "LUFS");
    print("Loudness range", summary.loudness_range, "LU");
    print("Largest momentary", summary.largest_momentary, "LUFS");
    print("Largest short-term", summary.largest_short_term, "LUFS");
    print("Peak to loudness", summary.peak_to_loudness, "dB");
    print("Smallest PSR", summary.smallest_peak_to_short_term, "dB");
    if let Some(stereo) = summary.stereo {
        print("Correlation", stereo.correlation(), "");
        print("Left minus right", stereo.balance_db(), "dB");
        print("Side minus mid", stereo.side_to_mid_db(), "dB");
    }
    for (number, channel) in summary.channels.iter().enumerate() {
        println!("Channel {}:", number + 1);
        print("  True peak", Some(channel.true_peak_db), "dBTP");
        print("  Sample peak", Some(channel.sample_peak_db), "dBFS");
        print("  RMS (AES17)", Some(channel.rms_db), "dBFS");
        println!(
            "  DC {:+.6}, {} clips, {} invalid samples",
            channel.dc, channel.clips, channel.invalid
        );
    }

    let mut spectrum = Spectrum::new(wav.rate, 4096, Window::BlackmanHarris)?;
    spectrum.process(channels[0], channels[1.min(count - 1)]);
    let bandwidth = spectrum.lines().and_then(|lines| lines.bandwidth(-110.0));
    print("Bandwidth, -110 dB/Hz", bandwidth, "Hz");

    measure_punch(wav.rate, channels[0], channels[1.min(count - 1)])?;
    if let Some(networks) = std::env::args_os().nth(2) {
        let networks = SpeechNetworks::read(&std::fs::read(networks)?)?;
        measure_speech(&networks, wav.rate, channels[0], channels[1.min(count - 1)])?;
    }
    Ok(())
}

/// Shows the punch for each second.
fn measure_punch(rate: u32, left: &[f64], right: &[f64]) -> Result<(), Box<dyn Error>> {
    let mut meter = PunchMeter::new(rate)?;
    println!("Punch of the last 7 s:");
    let seconds = left.chunks(rate as usize).zip(right.chunks(rate as usize));
    for (number, (left, right)) in seconds.enumerate() {
        meter.process(left, right);
        if let Some(punch) = meter.punch() {
            println!(
                "  {:>5} s: P95 {:.2} dB, P95M {:.2} %, mean {:.2} dB",
                number + 1,
                punch.p95,
                punch.p95m.unwrap_or(f64::NAN),
                punch.mean
            );
        }
    }
    Ok(())
}

/// Shows the speech clarity, the speech loudness and its distance from the
/// programme for each second.
fn measure_speech(
    networks: &SpeechNetworks,
    rate: u32,
    left: &[f64],
    right: &[f64],
) -> Result<(), Box<dyn Error>> {
    let mut meter = SpeechMeter::new(networks, rate)?;
    println!("Speech, mean of the last 10 s:");
    let seconds = left.chunks(rate as usize).zip(right.chunks(rate as usize));
    for (number, (left, right)) in seconds.enumerate() {
        meter.process(left, right);
        if let Some(speech) = meter.speech() {
            println!(
                "  {:>5} s: clarity {:>3.0} % ({}), loudness {:.1} LUFS, {:+.1} LU",
                number + 1,
                speech.clarity,
                match speech.zone {
                    SpeechZone::Clear => "green",
                    SpeechZone::Problematic => "yellow",
                    SpeechZone::Unclear => "red",
                },
                speech.loudness,
                speech.above_programme
            );
        }
    }
    Ok(())
}

fn print(name: &str, value: Option<f64>, unit: &str) {
    match value {
        Some(value) => println!("{:<21} {value:.2} {unit}", format!("{name}:")),
        None => println!("{:<21} no result", format!("{name}:")),
    }
}

struct Wav {
    rate: u32,
    channels: Vec<Vec<f64>>,
}

impl Wav {
    fn read(file: &[u8]) -> Option<Self> {
        if file.get(..4)? != b"RIFF" || file.get(8..12)? != b"WAVE" {
            return None;
        }
        let u16_at = |data: &[u8], at: usize| {
            Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
        };
        let u32_at = |data: &[u8], at: usize| {
            Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
        };
        let mut format = None;
        let mut rest = &file[12..];
        loop {
            let name = rest.get(..4)?;
            let size = u32_at(rest, 4)? as usize;
            let data = &rest[8..];
            // Some programs write an incorrect size for the last part.
            let data = &data[..size.min(data.len())];
            if name == b"fmt " {
                let tag = match u16_at(data, 0)? {
                    // The real type is in the extension.
                    0xfffe => u16_at(data, 24)?,
                    tag => tag,
                };
                format = Some((tag, u16_at(data, 2)?, u32_at(data, 4)?, u16_at(data, 14)?));
            } else if name == b"data" {
                let (tag, channels, rate, bits) = format?;
                return Some(Self {
                    rate,
                    channels: samples(data, tag, channels.into(), bits)?,
                });
            }
            rest = rest.get(8 + size + size % 2..)?;
        }
    }
}

fn samples(data: &[u8], tag: u16, channels: usize, bits: u16) -> Option<Vec<Vec<f64>>> {
    let value: fn(&[u8]) -> Option<f64> = match (tag, bits) {
        // The bytes go to the top of a 32-bit integer.
        (1, 16 | 24 | 32) => |bytes| {
            let mut word = [0; 4];
            word[4 - bytes.len()..].copy_from_slice(bytes);
            Some(f64::from(i32::from_le_bytes(word)) / 2_147_483_648.0)
        },
        (3, 32) => |bytes| Some(f32::from_le_bytes(bytes.try_into().ok()?).into()),
        (3, 64) => |bytes| Some(f64::from_le_bytes(bytes.try_into().ok()?)),
        _ => return None,
    };
    if channels == 0 {
        return None;
    }
    let size = usize::from(bits / 8);
    (0..channels)
        .map(|channel| {
            data.chunks_exact(size * channels)
                .map(|frame| value(&frame[channel * size..][..size]))
                .collect()
        })
        .collect()
}
