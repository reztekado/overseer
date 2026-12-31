// SPDX-License-Identifier: AGPL-3.0-only

//! A test with a real RTL-SDR dongle. It writes no files.
//!
//! ```text
//! rtlsdr_test <station in MHz> [gain in dB] [seconds]
//! ```

use std::process::ExitCode;
use std::time::{Duration, Instant};

use overseer_input::receiver::{
    CrystalError, Gap, Receiver, RtlSdrReceiver, Samples, Wanted, queue,
};

/// The distance between the station and the centre of the received range.
const OFFSET_HZ: f64 = 600e3;

fn main() -> ExitCode {
    let numbers: Option<Vec<f64>> = std::env::args().skip(1).map(|x| x.parse().ok()).collect();
    let (station, gain, seconds) = match numbers.as_deref() {
        Some(&[station]) => (station, 20.7, 60.0),
        Some(&[station, gain]) => (station, gain, 60.0),
        Some(&[station, gain, seconds]) => (station, gain, seconds),
        _ => {
            eprintln!("Use: rtlsdr_test <station in MHz> [gain in dB] [seconds]");
            eprintln!("Example: rtlsdr_test 104.5 20.7 60");
            return ExitCode::from(2);
        }
    };
    match test(station * 1e6, gain, seconds) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            println!("ERROR: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Shows each step, and if the oscillator of the tuner was stable.
fn print_log(receiver: &RtlSdrReceiver) {
    for step in receiver.log() {
        println!("  Step {step}");
    }
}

/// Returns true if there was no loss.
fn test(station_hz: f64, gain_db: f64, seconds: f64) -> Result<bool, Box<dyn std::error::Error>> {
    let dongles = RtlSdrReceiver::list();
    println!("Dongles: {}", dongles.len());
    for dongle in &dongles {
        match &dongle.serial {
            Ok(serial) => println!(
                "  USB port {}, serial number {serial}, {}",
                dongle.connector, dongle.name
            ),
            Err(error) => println!("  USB port {}: {error}", dongle.connector),
        }
    }
    let first = dongles.first().ok_or("no RTL-SDR dongle is connected")?;
    let mut receiver = RtlSdrReceiver::open(&first.connector)?;
    let description = receiver.describe().clone();
    println!("Name: {}", description.name);
    println!("Gain values: {:?}", description.gains_db);
    print_log(&receiver);

    let result = receiver.configure(&Wanted {
        centre_hz: station_hz + OFFSET_HZ,
        sample_rate: 2.4e6,
        gain_db,
    });
    print_log(&receiver);
    let settings = result?;
    println!(
        "Centre: {:.1} Hz (wanted {:.1} Hz)",
        settings.centre_hz,
        station_hz + OFFSET_HZ
    );
    println!("Sample rate: {:.3} Hz", settings.sample_rate);
    println!("Gain: {:.1} dB", settings.gain_db.unwrap_or(f64::NAN));
    println!(
        "Uncertainty because of the crystal: {:.0} Hz",
        CrystalError::unknown(&description).uncertainty_hz(station_hz)
    );
    println!("Reception for {seconds} seconds ...");

    let (writer, reader) = queue(75, RtlSdrReceiver::BLOCK_BYTES, 1);
    receiver.start(writer)?;
    let mut counts = [0_u64; 256];
    let (mut samples, mut gaps, mut lost, mut unknown) = (0_u64, 0_u64, 0_u64, 0_u64);
    let (mut first_block, mut last_time) = (None, Instant::now());
    let end = loop {
        match reader.next(Duration::from_secs(3)) {
            Ok(Some(block)) => {
                last_time = block.time;
                // The time of a block is that of its last sample. Thus the clock
                // comparison starts after the first block.
                let (start, before) = *first_block.get_or_insert((
                    block.time,
                    block.first_sample + block.samples().len() as u64,
                ));
                if let Samples::U8(bytes) = block.samples() {
                    for &byte in bytes {
                        counts[usize::from(byte)] += 1;
                    }
                }
                samples = block.first_sample + block.samples().len() as u64 - before;
                match block.gap_before {
                    Gap::None => {}
                    Gap::Samples(number) => {
                        gaps += 1;
                        lost += number;
                    }
                    Gap::Unknown => {
                        gaps += 1;
                        unknown += 1;
                    }
                }
                if (block.time - start).as_secs_f64() >= seconds {
                    receiver.stop();
                    break None;
                }
            }
            Ok(None) => return Err("the dongle gives no samples".into()),
            Err(end) => break Some(end),
        }
    };

    if let Some((start, _)) = first_block {
        let time = (last_time - start).as_secs_f64();
        println!("Time: {time:.3} s, samples: {samples}");
        println!(
            "Sample rate, compared with the clock of the computer: {:.0} Hz",
            samples as f64 / time
        );
    }
    let total: u64 = counts.iter().sum();
    let sum = |function: &dyn Fn(f64) -> f64| {
        let values = counts.iter().enumerate();
        values
            .map(|(x, &n)| function(x as f64 - 127.5) * n as f64)
            .sum::<f64>()
            / total as f64
    };
    let limits = (counts[0] + counts[255]) as f64 / total as f64;
    println!(
        "Level of all signals: {:.1} dB below the maximum",
        -10.0 * (2.0 * sum(&|x| x * x) / (127.5 * 127.5)).log10()
    );
    println!("Constant value: {:.2} steps", sum(&|x| x));
    println!("Values at the limits: {:.4} %", limits * 100.0);
    println!("Gaps: {gaps}, lost samples: {lost}, gaps with an unknown length: {unknown}");
    if let Some(end) = end {
        println!("The reception stopped too early: {:?}", end.reason);
        return Ok(false);
    }
    println!(
        "{}",
        if gaps == 0 {
            "RESULT: no loss"
        } else {
            "RESULT: samples are missing"
        }
    );
    Ok(gaps == 0)
}
