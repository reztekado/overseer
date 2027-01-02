// SPDX-License-Identifier: AGPL-3.0-only

//! Tests a compiled AAC library, and decodes files with it.
//!
//! `cargo run --release -p overseer-aac-sys --example aac-test -- <library> [file...]`
//!
//! Without a parameter, it uses the library next to this program, and all the
//! `.aac` and `.loas` files there. It writes a `.wav` file for each of them, so
//! that you can listen to the result.
//!
//! A file must have ADTS headers, or LOAS headers and the ending `.loas`.

use std::error::Error;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use overseer_aac_sys::{FILE_NAME, Format, Library, Output};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let result = match args.split_first() {
        Some((library, files)) => test(library, files, false),
        None => test_folder(),
    };
    match &result {
        Ok(()) => println!("\nRESULT: PASS"),
        Err(error) => println!("\nRESULT: FAIL: {error}"),
    }
    // After a double click, Windows closes the window at the end.
    if cfg!(windows) && args.is_empty() {
        println!("Push Enter to close this window.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    ExitCode::from(u8::from(result.is_err()))
}

fn test_folder() -> Result {
    let program = std::env::current_exe()?;
    let folder = program.parent().ok_or("the program has no folder")?;
    let name = FILE_NAME.ok_or("there is no AAC library for this type of computer")?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.extension()
                .is_some_and(|ending| ending == "aac" || ending == "loas")
        })
        .collect();
    files.sort();
    test(&folder.join(name), &files, true)
}

fn test(library: &Path, files: &[PathBuf], write: bool) -> Result {
    println!("Library: {}", library.display());
    let library = Library::open(&std::path::absolute(library)?)?;
    println!("Decoder: {}", library.description());
    library.self_test()?;
    println!("Self-test: pass");
    let mut problems = 0;
    for file in files {
        println!("\n{}", file.display());
        if let Err(error) = decode(&library, file, write) {
            println!("  Problem: {error}");
            problems += 1;
        }
    }
    if problems > 0 {
        return Err(format!("{problems} files with a problem").into());
    }
    Ok(())
}

fn decode(library: &Library, file: &Path, write: bool) -> Result {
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
    // The sample rate and the channels of the WAV file, and its samples.
    let mut wave = None;
    let mut samples = Vec::new();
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
                    // A WAV file has only one sample rate and number of channels.
                    let form = (frame.sample_rate(), channels);
                    if write && *wave.get_or_insert(form) == form {
                        samples.extend_from_slice(frame.samples);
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
                        println!("  Frame {frames}: {new}");
                        text = new;
                    }
                }
            }
        }
    }
    println!(
        "  {frames} frames, {seconds:.3} s of audio in {:.3} s. \
         {replaced} replaced, {no_sync} without sync, {errors} errors",
        start.elapsed().as_secs_f64()
    );
    for (square, peak) in squares.iter().zip(peaks).filter(|(_, peak)| *peak > 0.0) {
        println!(
            "  Level {:.2} dBFS rms, peak {:.2} dBFS",
            10.0 * (square / count as f64).log10(),
            20.0 * peak.log10()
        );
    }
    if let Some((rate, channels)) = wave {
        let path = file.with_extension("wav");
        write_wave(&path, rate, channels, &samples)?;
        println!("  Listen to {}", path.display());
    }
    if frames == 0 {
        return Err("there is no AAC frame in this file".into());
    }
    Ok(())
}

/// Writes a WAV file with 32-bit floating point samples.
fn write_wave(path: &Path, rate: u32, channels: usize, samples: &[f32]) -> Result {
    let size = u32::try_from(samples.len() * 4)?;
    let channels = u16::try_from(channels)?;
    let frame = channels * 4;
    let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(36 + size).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16_u32.to_le_bytes())?;
    file.write_all(&3_u16.to_le_bytes())?;
    file.write_all(&channels.to_le_bytes())?;
    file.write_all(&rate.to_le_bytes())?;
    file.write_all(&(rate * u32::from(frame)).to_le_bytes())?;
    file.write_all(&frame.to_le_bytes())?;
    file.write_all(&32_u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&size.to_le_bytes())?;
    for sample in samples {
        file.write_all(&sample.to_le_bytes())?;
    }
    file.flush()?;
    Ok(())
}
