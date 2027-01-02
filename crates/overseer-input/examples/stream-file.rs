// SPDX-License-Identifier: AGPL-3.0-only

//! Decodes a file as if a station sent it, and shows its data, its levels and
//! its interruptions. It decodes MP3, FLAC, and Ogg with FLAC or Opus:
//!
//! `cargo run --release -p overseer-input --example stream-file -- <file> [output]`
//!
//! The output contains all the samples without a header: 32-bit floating point,
//! little-endian, interleaved.

use std::error::Error;
use std::io::{BufWriter, Write};
use std::time::Instant;

use overseer_input::stream::{Decoder, Interruption, Output};

/// The data of a part of the file that has one format.
#[derive(Default)]
struct Part {
    text: String,
    interruption: Option<Interruption>,
    peak: f32,
    squares: f64,
    values: u64,
}

impl Part {
    fn show(&self) {
        let rms = (self.squares / self.values.max(1) as f64).sqrt();
        println!(
            "{}, {:?}: {} samples, peak {:.6}, RMS {rms:.6}",
            self.text, self.interruption, self.values, self.peak
        );
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let mut data = std::fs::read(args.next().ok_or("Give the name of a file")?)?;
    let mut output = match args.next() {
        Some(name) => Some(BufWriter::new(std::fs::File::create(name)?)),
        None => None,
    };
    // The end of a FLAC frame is known only when the next data starts.
    data.extend_from_slice(b"fLaC");
    data.resize(data.len() + 64, 0);

    let mut decoder = Decoder::new(None);
    let mut part = Part::default();
    let mut seconds = 0.0;
    let mut result = Ok(());
    let start = Instant::now();
    for data in data.chunks(1460) {
        decoder.decode(data, |found| match found {
            Output::Format(format) => println!("Format: {format}"),
            Output::Title(title) => println!("Title: {:?}, {}", title.title, title.text),
            Output::NotDecoded(reason) => println!("Not decoded: {reason}"),
            Output::Audio(audio) => {
                seconds += audio.seconds();
                let bits = audio
                    .bits
                    .map_or(String::new(), |bits| format!(" {bits} bits"));
                let text = format!(
                    "{}{bits}, {} Hz, {} channels",
                    audio.codec, audio.sample_rate, audio.channels
                );
                if text != part.text || audio.interruption != part.interruption {
                    if part.values > 0 {
                        part.show();
                    }
                    part = Part {
                        text,
                        interruption: audio.interruption,
                        ..Part::default()
                    };
                }
                for sample in audio.samples {
                    part.peak = part.peak.max(sample.abs());
                    part.squares += f64::from(*sample).powi(2);
                    if let Some(output) = &mut output
                        && let Err(error) = output.write_all(&sample.to_le_bytes())
                    {
                        result = Err(error);
                    }
                }
                part.values += audio.samples.len() as u64;
            }
        });
    }
    let time = start.elapsed().as_secs_f64();
    result?;
    if let Some(output) = &mut output {
        output.flush()?;
    }
    part.show();
    println!(
        "{seconds:.3} s of audio in {time:.3} s: {:.0} times real time",
        seconds / time
    );
    Ok(())
}
