// SPDX-License-Identifier: AGPL-3.0-only

//! Decodes an MP3 file, and shows its data, its levels and its interruptions.
//!
//! `cargo run --release -p overseer-input --example mp3-test -- <file> [output]`
//!
//! The output contains the samples without a header: 32-bit floating point,
//! little-endian, interleaved.

use std::error::Error;
use std::io::{BufWriter, Write};
use std::time::Instant;

use overseer_input::mp3::{Decoder, Frame, Output};

#[derive(Default)]
struct Summary {
    frames: u32,
    seconds: f64,
    lost_bytes: u64,
    incorrect_checksums: u32,
    lowest_rate: Option<u32>,
    highest_rate: Option<u32>,
    peak: f32,
    squares: f64,
    values: u64,
    text: String,
}

impl Summary {
    fn add(&mut self, frame: &Frame<'_>) {
        let text = format!(
            "{:?}, {} Hz, {:?}, emphasis {:?}, copyright {}, original {}",
            frame.version(),
            frame.sample_rate(),
            frame.mode(),
            frame.emphasis(),
            frame.copyright(),
            frame.original()
        );
        if text != self.text && self.frames < 20 {
            println!("frame {}: {text}", self.frames);
            self.text = text;
        }
        if let Some(reason) = frame.interruption {
            println!("frame {}: {reason:?}", self.frames);
        } else {
            for sample in frame.samples {
                self.peak = self.peak.max(sample.abs());
                self.squares += f64::from(*sample).powi(2);
            }
            self.values += frame.samples.len() as u64;
        }
        self.frames += 1;
        self.seconds +=
            (frame.samples.len() / frame.channels()) as f64 / f64::from(frame.sample_rate());
        self.lost_bytes += frame.lost_bytes;
        self.incorrect_checksums += u32::from(frame.checksum == Some(false));
        if let Some(rate) = frame.bit_rate() {
            self.lowest_rate = Some(self.lowest_rate.map_or(rate, |low| low.min(rate)));
            self.highest_rate = self.highest_rate.max(Some(rate));
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let data = std::fs::read(args.next().ok_or("Give the path of an MP3 file")?)?;
    let mut file = args
        .next()
        .map(std::fs::File::create)
        .transpose()?
        .map(BufWriter::new);
    let mut decoder = Decoder::new()?;
    let mut summary = Summary::default();
    let mut add = |frame: &Frame<'_>| -> std::io::Result<()> {
        summary.add(frame);
        if let Some(file) = &mut file {
            for sample in frame.samples {
                file.write_all(&sample.to_le_bytes())?;
            }
        }
        Ok(())
    };
    let start = Instant::now();
    // Blocks of this size, as from a network.
    for mut block in data.chunks(1460) {
        loop {
            let (output, used) = decoder.decode(block)?;
            block = &block[used..];
            match output {
                Output::Frame(frame) => add(&frame)?,
                Output::NoSync => {}
                Output::NeedData => break,
            }
        }
    }
    loop {
        match decoder.finish()? {
            Output::Frame(frame) => add(&frame)?,
            Output::NoSync => {}
            Output::NeedData => break,
        }
    }
    let time = start.elapsed().as_secs_f64();
    println!("{:?}", decoder.info());
    println!(
        "{} frames, {:.3} s, {:?} to {:?} kbit/s, {} lost bytes, {} incorrect checksums",
        summary.frames,
        summary.seconds,
        summary.lowest_rate,
        summary.highest_rate,
        summary.lost_bytes,
        summary.incorrect_checksums
    );
    if summary.values > 0 {
        println!(
            "without the interruptions: peak {:.2} dBFS, RMS {:.2} dBFS",
            20.0 * summary.peak.log10(),
            10.0 * (summary.squares / summary.values as f64).log10()
        );
    }
    println!("{:.0} times faster than real time", summary.seconds / time);
    Ok(())
}
