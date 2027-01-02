// SPDX-License-Identifier: AGPL-3.0-only

//! A test of the FM tuner and the modulation meter, with a real RTL-SDR dongle or with a recording of
//! the program `rtl_sdr`. It writes no files.
//!
//! ```text
//! fm-tuner <station in MHz> [gain in dB] [seconds]
//! fm-tuner <station in MHz> <file> <centre in MHz>
//! ```
//!
//! The values are only for information. They have no comparison with limits.

use std::error::Error;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use overseer_fm::{modulation::Meter, tuner::Tuner};
use overseer_input::receiver::{
    Gap, Receiver, RecordedReceiver, RtlSdrReceiver, Samples, Settings, Wanted, queue,
};

const SAMPLE_RATE: f64 = 2.4e6;
/// The centre of the received range is at this distance above the station.
const OFFSET_HZ: f64 = 600e3;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERROR: {error}");
            eprintln!("Use: fm-tuner <station in MHz> [gain in dB] [seconds]");
            eprintln!("  or: fm-tuner <station in MHz> <file> <centre in MHz>");
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: &[String]) -> Result<(), Box<dyn Error>> {
    let number = |n: usize, other: f64| arguments.get(n).map_or(Ok(other), |x| x.parse::<f64>());
    let station_hz = arguments
        .first()
        .ok_or("the station is missing")?
        .parse::<f64>()?
        * 1e6;
    let is_file = arguments.len() == 3 && arguments[1].parse::<f64>().is_err();
    let (mut receiver, seconds): (Box<dyn Receiver>, f64) = if is_file {
        let settings = Settings {
            centre_hz: arguments[2].parse::<f64>()? * 1e6,
            sample_rate: SAMPLE_RATE,
            gain_db: None,
        };
        let file = RecordedReceiver::from_file(arguments[1].clone().into(), settings, 100.0);
        (Box::new(file), f64::INFINITY)
    } else {
        let dongles = RtlSdrReceiver::list();
        let first = dongles.first().ok_or("no RTL-SDR dongle is connected")?;
        (
            Box::new(RtlSdrReceiver::open(&first.connector)?),
            number(2, 10.0)?,
        )
    };
    let settings = receiver.configure(&Wanted {
        centre_hz: station_hz + OFFSET_HZ,
        sample_rate: SAMPLE_RATE,
        gain_db: if is_file { 0.0 } else { number(1, 20.7)? },
    })?;
    let mut tuner = Tuner::new(
        station_hz,
        settings.centre_hz,
        settings.sample_rate,
        RtlSdrReceiver::filter_response,
    )?;

    let (writer, reader) = queue(75, RtlSdrReceiver::BLOCK_BYTES, 1);
    receiver.start(writer)?;
    let (mut mpx, mut level) = (Vec::new(), Level::default());
    let mut meter = Meter::new(tuner.sample_rate());
    let (mut time, mut gaps) = ([Duration::ZERO; 2], 0);
    while level.samples as f64 / tuner.sample_rate() < seconds {
        let block = match reader.next(Duration::from_secs(3)) {
            Ok(block) => block.ok_or("the receiver gives no samples")?,
            Err(_) => break,
        };
        if block.gap_before != Gap::None {
            gaps += 1;
            tuner.restart(block.first_sample);
            meter.restart();
        }
        if let Samples::U8(bytes) = block.samples() {
            let start = Instant::now();
            mpx.clear();
            tuner.process(bytes, &mut mpx);
            time[0] += start.elapsed();
            let start = Instant::now();
            meter.process(&mpx);
            time[1] += start.elapsed();
            level.add(tuner.station(), tuner.scale());
        }
    }
    receiver.stop();
    if level.samples == 0 {
        return Err("the receiver gave no samples".into());
    }
    let length = level.samples as f64 / tuner.sample_rate();
    println!("Time: {length:.2} s");
    println!(
        "Level: {:.1} dB (0 dB is the maximum)",
        10.0 * (level.power / level.samples as f64).log10()
    );
    print(&meter);
    println!(
        "Calculation for 1 s of radio: tuner {:.1} ms, measurements {:.1} ms. Gaps: {gaps}",
        time[0].as_secs_f64() * 1000.0 / length,
        time[1].as_secs_f64() * 1000.0 / length
    );
    Ok(())
}

/// The level of the station.
#[derive(Default)]
struct Level {
    power: f64,
    samples: u64,
}

impl Level {
    fn add(&mut self, station: &[[i32; 2]], scale: f64) {
        for [i, q] in station {
            self.power += (f64::from(*i) * scale).powi(2) + (f64::from(*q) * scale).powi(2);
        }
        self.samples += station.len() as u64;
    }
}

fn print(meter: &Meter) {
    let (Some(carrier), Some(pilot), Some(peaks)) =
        (meter.carrier_hz(), meter.pilot(), meter.peaks())
    else {
        println!("The signal is too short for the measurements.");
        return;
    };
    println!("Carrier: {carrier:+.1} Hz from the station frequency (no crystal correction)");
    match pilot.frequency_hz {
        Some(frequency) => println!(
            "Pilot: {:.3} kHz, {frequency:.3} Hz (no crystal correction)",
            pilot.deviation_hz / 1e3
        ),
        None => println!("Pilot: none"),
    }
    let kilohertz = |peaks: overseer_fm::modulation::Peaks| {
        let (positive, negative) = (peaks.positive_hz / 1e3, peaks.negative_hz / 1e3);
        format!("+{positive:.1} kHz and -{negative:.1} kHz, with the noise")
    };
    let statistics = meter.statistics();
    println!("Largest deviation, last second: {}", kilohertz(peaks));
    println!("Largest deviation, all: {}", kilohertz(statistics.peaks));
    println!(
        "Part of the time above 77 kHz: {:.1e}",
        statistics.part_above(77)
    );
    if let Some(power) = meter.short_power_dbr() {
        println!("MPX power, last second: {power:+.2} dBr");
    }
    match (meter.power_dbr(), meter.largest_power_dbr()) {
        (Some(power), Some(largest)) => {
            println!("MPX power, 60 s: {power:+.2} dBr, largest value {largest:+.2} dBr");
        }
        _ => println!("MPX power, 60 s: not sufficient time"),
    }
}
