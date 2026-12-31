// SPDX-License-Identifier: AGPL-3.0-only

//! Tests a compiled AAC library, and decodes a file with it.
//!
//! `cargo run --release -p overseer-aac-sys --example aac-test -- <library> [file]`
//!
//! The file must have ADTS headers, or LOAS headers and the ending `.loas`.

use std::error::Error;
use std::path::Path;
use std::time::Instant;

use overseer_aac_sys::{Format, Library, Output};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("Give the path of the AAC library")?;
    let library = Library::open(&std::path::absolute(path)?)?;
    println!("{}", library.description());
    library.self_test()?;
    println!("The self-test passed");
    if let Some(file) = args.next() {
        decode(&library, Path::new(&file))?;
    }
    Ok(())
}

fn decode(library: &Library, file: &Path) -> Result<(), Box<dyn Error>> {
    let data = std::fs::read(file)?;
    let format = match file.extension() {
        Some(ending) if ending == "loas" => Format::Loas,
        _ => Format::Adts,
    };
    let mut decoder = library.decoder(format)?;
    let (mut frames, mut replaced, mut no_sync, mut errors) = (0_u32, 0_u32, 0_u32, 0_u32);
    let mut seconds = 0.0;
    let mut squares = [0.0_f64; 8];
    let mut peaks = [0.0_f32; 8];
    let mut count = 0_usize;
    let mut text = String::new();
    let start = Instant::now();
    // Blocks of this size, as from a network.
    for mut block in data.chunks(1460) {
        loop {
            let (output, used) = match decoder.decode(block) {
                Ok(result) => result,
                Err(error) => {
                    errors += 1;
                    if errors == 100 {
                        return Err(error.into());
                    }
                    continue;
                }
            };
            block = &block[used..];
            match output {
                Output::NeedData => break,
                Output::NoSync => no_sync += 1,
                Output::Frame(frame) => {
                    frames += 1;
                    replaced += u32::from(frame.replaced);
                    let channels = frame.channels();
                    for samples in frame.samples.chunks(channels) {
                        for (channel, sample) in samples.iter().enumerate() {
                            squares[channel] += f64::from(*sample).powi(2);
                            peaks[channel] = peaks[channel].max(sample.abs());
                        }
                        count += 1;
                    }
                    seconds +=
                        (frame.samples.len() / channels) as f64 / f64::from(frame.sample_rate());
                    let positions: Vec<_> = (0..channels).map(|c| frame.position(c)).collect();
                    let new = format!(
                        "{}, {} Hz, {positions:?}, AAC part {} Hz and {} channels, \
                         declared loudness {:?}, range control {}, delay {}",
                        frame.codec(),
                        frame.sample_rate(),
                        frame.core_sample_rate(),
                        frame.core_channels(),
                        frame.declared_loudness(),
                        frame.has_range_control(),
                        frame.delay(),
                    );
                    if new != text {
                        println!("Frame {frames}: {new}");
                        text = new;
                    }
                }
            }
        }
    }
    println!(
        "{frames} frames, {seconds:.3} s of audio in {:.3} s. \
         {replaced} replaced, {no_sync} without sync, {errors} errors",
        start.elapsed().as_secs_f64()
    );
    for (square, peak) in squares.iter().zip(peaks).filter(|(_, peak)| *peak > 0.0) {
        println!(
            "Level {:.2} dBFS rms, peak {:.2} dBFS",
            10.0 * (square / count as f64).log10(),
            20.0 * peak.log10()
        );
    }
    Ok(())
}
