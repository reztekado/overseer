// SPDX-License-Identifier: AGPL-3.0-only

//! A test of the FM tuner, with a real RTL-SDR dongle or with a recording of
//! the program `rtl_sdr`. It writes no files.
//!
//! ```text
//! fm-tuner <station in MHz> [gain in dB] [seconds]
//! fm-tuner <station in MHz> <file> <centre in MHz>
//! ```
//!
//! The values are only for information. They have no comparison with limits.

use std::error::Error;
use std::f64::consts::TAU;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use overseer_fm::tuner::Tuner;
use overseer_input::receiver::{
    Gap, Receiver, RecordedReceiver, RtlSdrReceiver, Samples, Settings, Wanted, queue,
};

const SAMPLE_RATE: f64 = 2.4e6;
/// The centre of the received range is at this distance above the station.
const OFFSET_HZ: f64 = 600e3;
const PILOT_HZ: f64 = 19e3;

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
    let (mut mpx, mut signal) = (Vec::new(), Signal::new(tuner.sample_rate()));
    let (mut time, mut gaps) = (Duration::ZERO, 0);
    while signal.seconds() < seconds {
        let block = match reader.next(Duration::from_secs(3)) {
            Ok(block) => block.ok_or("the receiver gives no samples")?,
            Err(_) => break,
        };
        if block.gap_before != Gap::None {
            gaps += 1;
            tuner.restart(block.first_sample);
        }
        if let Samples::U8(bytes) = block.samples() {
            let start = Instant::now();
            mpx.clear();
            let first = tuner.next_output();
            tuner.process(bytes, &mut mpx);
            time += start.elapsed();
            signal.add(first, &mpx);
            signal.add_level(tuner.station(), tuner.scale());
        }
    }
    receiver.stop();
    if signal.values.is_empty() {
        return Err("the receiver gave no samples".into());
    }
    signal.print();
    println!(
        "Tuner: {:.1} ms for 1 s of radio. Gaps: {gaps}",
        time.as_secs_f64() * 1000.0 / signal.seconds()
    );
    Ok(())
}

/// The values of the complete signal.
struct Signal {
    rate: f64,
    values: Vec<f64>,
    /// The sums of the pilot. One sum has 0.1 s, so a small frequency error of
    /// the crystal has no effect.
    pilot: Vec<[f64; 2]>,
    power: f64,
    powers: u64,
}

impl Signal {
    fn new(rate: f64) -> Self {
        Self {
            rate,
            values: Vec::new(),
            pilot: Vec::new(),
            power: 0.0,
            powers: 0,
        }
    }

    fn seconds(&self) -> f64 {
        self.values.len() as f64 / self.rate
    }

    fn add(&mut self, first: u64, mpx: &[f64]) {
        let part = (self.rate / 10.0) as usize;
        for (hz, n) in mpx.iter().zip(first..) {
            if self.values.len().is_multiple_of(part) {
                self.pilot.push([0.0; 2]);
            }
            self.values.push(*hz);
            let (sin, cos) = (TAU * (PILOT_HZ / self.rate * n as f64).fract()).sin_cos();
            if let Some([re, im]) = self.pilot.last_mut() {
                *re += 2.0 * hz * cos / part as f64;
                *im += 2.0 * hz * sin / part as f64;
            }
        }
    }

    fn add_level(&mut self, station: &[[i32; 2]], scale: f64) {
        for [i, q] in station {
            self.power += (f64::from(*i) * scale).powi(2) + (f64::from(*q) * scale).powi(2);
            self.powers += 1;
        }
    }

    fn print(&self) {
        let count = self.values.len() as f64;
        let carrier = self.values.iter().sum::<f64>() / count;
        let (mut low, mut high, mut power) = (0.0_f64, 0.0_f64, 0.0);
        for hz in &self.values {
            let deviation = hz - carrier;
            low = low.min(deviation);
            high = high.max(deviation);
            power += deviation * deviation / count;
        }
        // The last part is not complete.
        let parts = (self.pilot.len() - 1).max(1);
        let pilot = self.pilot[..parts]
            .iter()
            .map(|[re, im]| re.hypot(*im))
            .sum::<f64>()
            / parts as f64;
        println!("Time: {:.2} s", self.seconds());
        println!(
            "Level: {:.1} dB (0 dB is the maximum)",
            10.0 * (self.power / self.powers as f64).log10()
        );
        println!("Carrier: {carrier:+.0} Hz from the station frequency (no crystal correction)");
        println!(
            "Largest deviation: {:+.1} kHz and {:+.1} kHz, with the noise",
            low / 1e3,
            high / 1e3
        );
        println!("Pilot: {:.2} kHz", pilot / 1e3);
        // 0 dBr is a sine with the peak deviation 19 kHz.
        println!(
            "MPX power: {:+.1} dBr in this time",
            10.0 * (power / (19e3_f64.powi(2) / 2.0)).log10()
        );
    }
}
