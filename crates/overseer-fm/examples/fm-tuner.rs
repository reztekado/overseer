// SPDX-License-Identifier: AGPL-3.0-only

//! A test of the FM tuner and the modulation meter, with a real RTL-SDR dongle or with a recording of
//! the program `rtl_sdr`. It writes no files.
//!
//! ```text
//! fm-tuner <station in MHz> [gain in dB] [seconds]
//! fm-tuner <station in MHz> <file> <centre in MHz>
//! ```
//!
//! `--ppm <error> <uncertainty>` gives the measured error of the crystal, for
//! example `--ppm -2.66 0.26`. Without it, the uncertainty of the frequencies
//! comes from the tolerance of the crystal.
//!
//! The program compares the values with the limits of the ITU and of Anatel.
//! It cannot examine the reception. Use `--good-reception` only if the station is
//! strong and has no reflections and no interference (Recommendation ITU-R
//! SM.1268-5, Annex 2, § 2). Without it, the results that depend on the
//! reception are "not sure".

use std::error::Error;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use overseer_fm::modulation::{CARRIER_UNCERTAINTY_HZ, Meter, PILOT_UNCERTAINTY_HZ};
use overseer_fm::tuner::Tuner;
use overseer_input::receiver::{
    CrystalError, Gap, Receiver, RecordedReceiver, RtlSdrReceiver, Samples, Settings, Wanted, queue,
};
use overseer_rules::{Interval, Verdict, anatel, itu};

const SAMPLE_RATE: f64 = 2.4e6;
/// The centre of the received range is at this distance above the station.
const OFFSET_HZ: f64 = 600e3;
/// The uncertainty of the pilot deviation: the tests have an error of 2 Hz, but
/// there was no comparison with a calibrated instrument.
const PILOT_DEVIATION_UNCERTAINTY_HZ: f64 = 100.0;

fn main() -> ExitCode {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let length = arguments.len();
    arguments.retain(|x| x != "--good-reception");
    let good = arguments.len() < length;
    match measured_error(&mut arguments).and_then(|crystal| run(&arguments, crystal, good)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERROR: {error}");
            eprintln!("Use: fm-tuner <station in MHz> [gain in dB] [seconds]");
            eprintln!("  or: fm-tuner <station in MHz> <file> <centre in MHz>");
            eprintln!("Measured error of the crystal: --ppm <error> <uncertainty>");
            eprintln!("No reflections and no interference: --good-reception");
            ExitCode::FAILURE
        }
    }
}

/// Takes the option `--ppm` and its two values out of the arguments.
fn measured_error(arguments: &mut Vec<String>) -> Result<Option<CrystalError>, Box<dyn Error>> {
    let Some(start) = arguments.iter().position(|x| x == "--ppm") else {
        return Ok(None);
    };
    if arguments.len() < start + 3 {
        return Err("--ppm needs the error and its uncertainty".into());
    }
    let values: Vec<String> = arguments.drain(start..start + 3).collect();
    let crystal = CrystalError::measured(values[1].parse()?, values[2].parse()?)?;
    Ok(Some(crystal))
}

fn run(
    arguments: &[String],
    measured: Option<CrystalError>,
    good: bool,
) -> Result<(), Box<dyn Error>> {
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
    let crystal = measured.unwrap_or_else(|| CrystalError::unknown(receiver.describe()));
    let settings = settings.corrected(crystal);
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
    match measured {
        Some(_) => println!(
            "Crystal error: {:+} ppm ±{} ppm, measured",
            crystal.ppm, crystal.uncertainty_ppm
        ),
        None => println!(
            "Crystal error: not measured, ±{} ppm possible",
            crystal.uncertainty_ppm
        ),
    }
    print(&meter, station_hz, crystal);
    compare(&meter, tuner.sample_rate(), station_hz, crystal, good);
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

fn print(meter: &Meter, station_hz: f64, crystal: CrystalError) {
    let (Some(carrier), Some(pilot), Some(peaks)) =
        (meter.carrier_hz(), meter.pilot(), meter.peaks())
    else {
        println!("The signal is too short for the measurements.");
        return;
    };
    let uncertainty = crystal.uncertainty_hz(station_hz) + CARRIER_UNCERTAINTY_HZ;
    println!(
        "Carrier: {:.6} MHz, {carrier:+.0} Hz ±{:.0} Hz from the station frequency",
        (station_hz + carrier) / 1e6,
        uncertainty.ceil()
    );
    match pilot.frequency_hz {
        Some(frequency) => println!(
            "Pilot: {:.3} kHz, {frequency:.3} Hz ±{:.3} Hz",
            pilot.deviation_hz / 1e3,
            crystal.uncertainty_hz(frequency) + PILOT_UNCERTAINTY_HZ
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
    match meter.largest_frequent_peak_hz() {
        Some(peak) => println!(
            "Frequent peaks (more than 15 in 60 s): {:.1} kHz, with the noise",
            peak / 1e3
        ),
        None => println!("Frequent peaks: not sufficient time"),
    }
    match (meter.power_dbr(), meter.largest_power_dbr()) {
        (Some(power), Some(largest)) => {
            println!("MPX power, 60 s: {power:+.2} dBr, largest value {largest:+.2} dBr");
        }
        _ => println!("MPX power, 60 s: not sufficient time"),
    }
}

/// Compares the values with the limits.
fn compare(meter: &Meter, rate: f64, station_hz: f64, crystal: CrystalError, good: bool) {
    let (Some(carrier), Some(pilot)) = (meter.carrier_hz(), meter.pilot()) else {
        return;
    };
    let line = |name: &str, itu: &str, anatel: &str| println!("{name:<18} {itu:<17} {anatel}");
    let show = |name, itu, anatel| line(name, text(itu), text(anatel));
    // These values are only correct with good reception.
    let level = |value: Option<f64>, interval: fn(f64) -> Interval| {
        value.filter(|_| good).map_or(Interval::UNKNOWN, interval)
    };
    println!();
    line("Limits", "ITU", "Anatel");

    let uncertainty = crystal.uncertainty_hz(station_hz) + CARRIER_UNCERTAINTY_HZ;
    let interval = Interval::new(carrier, uncertainty);
    show("Carrier", itu::carrier(interval), anatel::carrier(interval));

    let statistics = meter.statistics();
    let seconds = statistics.samples() as f64 / rate;
    let itu = if good {
        let part = statistics.part_above(itu::DEVIATION_KHZ);
        itu::deviation(part, seconds)
    } else {
        Verdict::NotSure
    };
    let peak = level(meter.largest_frequent_peak_hz(), Interval::deviation);
    // The program cannot find RDS and other secondary channels. But without a
    // pilot there is no stereo, and the higher limit does not apply.
    let secondary = pilot.frequency_hz.is_none().then_some(false);
    show("Deviation", itu, anatel::deviation(peak, secondary));

    let power = level(meter.largest_power_dbr(), Interval::mpx_power);
    line(
        "MPX power",
        text(itu::mpx_power(power, seconds)),
        "no limit",
    );

    let Some(frequency) = pilot.frequency_hz else {
        println!("The pilot limits do not apply, because there is no pilot.");
        return;
    };
    let hz = level(Some(pilot.deviation_hz), |hz| {
        Interval::new(hz, PILOT_DEVIATION_UNCERTAINTY_HZ)
    });
    show(
        "Pilot deviation",
        itu::pilot_deviation(hz),
        anatel::pilot_deviation(hz),
    );
    let uncertainty = crystal.uncertainty_hz(frequency) + PILOT_UNCERTAINTY_HZ;
    let hz = Interval::new(frequency, uncertainty);
    show(
        "Pilot frequency",
        itu::pilot_frequency(hz),
        anatel::pilot_frequency(hz),
    );
    println!();
}

fn text(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Inside => "in the limit",
        Verdict::NotSure => "not sure",
        Verdict::Outside => "OUT OF THE LIMIT",
    }
}
