// SPDX-License-Identifier: AGPL-3.0-only

//! A test of the FM tuner, the modulation meter and the RDS receiver, with a real
//! RTL-SDR dongle or with a recording of the program `rtl_sdr`. It also finds the
//! signals above RDS. It writes no files, except the audio if you ask for it.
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
//! `--audio <file>` writes the audio of the station into a new WAV file, with 32-bit
//! floating-point numbers. `--de-emphasis <0, 50 or 75>` selects the time constant
//! in µs. Without it, the program uses 50 µs.
//!
//! The program compares the values with the limits of the ITU and of Anatel.
//! It examines the reflections, but it cannot examine the other conditions for the
//! reception. Use `--good-reception` only if the station is strong and has no
//! interference (Recommendation ITU-R SM.1268-5, Annex 2, § 2). Without it, or if
//! the reflections are too strong, the results that depend on the reception are
//! "not sure". If the program is not sure about the reflections, the option also
//! confirms that they are weak.

use std::error::Error;
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use overseer_fm::modulation::{CARRIER_UNCERTAINTY_HZ, Meter, PILOT_UNCERTAINTY_HZ};
use overseer_fm::multipath::{self, Curve, Multipath};
use overseer_fm::rds::data::{Clock, Data, Decoder, content_type, programme_type};
use overseer_fm::rds::frequencies::{Alternatives, Frequency};
use overseer_fm::rds::{self, PilotPhase};
use overseer_fm::secondary::{self, Kind, Signal};
use overseer_fm::stereo::{self, Deemphasis};
use overseer_fm::tuner::Tuner;
use overseer_input::receiver::{
    CrystalError, Gap, Receiver, RecordedReceiver, RtlSdrReceiver, Samples, Settings, Wanted, queue,
};
use overseer_rules::{Interval, Verdict, anatel, itu, itu::Reflections};

const SAMPLE_RATE: f64 = 2.4e6;
/// The centre of the received range is at this distance above the station.
const OFFSET_HZ: f64 = 600e3;
/// The uncertainty of the pilot deviation: the tests have an error of 2 Hz, but
/// there was no comparison with a calibrated instrument.
const PILOT_DEVIATION_UNCERTAINTY_HZ: f64 = 100.0;
/// The uncertainty of the AM depth and of the channel response in percent, and of
/// the gradient in percent for each kHz. This is an estimate for the filters in
/// the dongle: in the recordings of a real station, the sum of the effects of the
/// dongle and of the reception was 0.7 % and 0.07 %/kHz.
const LEVEL_UNCERTAINTY: [f64; 2] = [0.7, 0.07];

fn main() -> ExitCode {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let length = arguments.len();
    arguments.retain(|x| x != "--good-reception");
    let good = arguments.len() < length;
    let result = measured_error(&mut arguments).and_then(|crystal| {
        let audio = audio(&mut arguments)?;
        run(&arguments, crystal, good, audio)
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ERROR: {error}");
            eprintln!("Use: fm-tuner <station in MHz> [gain in dB] [seconds]");
            eprintln!("  or: fm-tuner <station in MHz> <file> <centre in MHz>");
            eprintln!("Measured error of the crystal: --ppm <error> <uncertainty>");
            eprintln!("Audio of the station: --audio <new WAV file> --de-emphasis <0, 50 or 75>");
            eprintln!("Strong station without interference: --good-reception");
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

/// Takes the options for the audio out of the arguments.
fn audio(arguments: &mut Vec<String>) -> Result<(Deemphasis, Option<Wav>), Box<dyn Error>> {
    let mut option = |name: &str| -> Result<Option<String>, String> {
        let Some(start) = arguments.iter().position(|x| x == name) else {
            return Ok(None);
        };
        if arguments.len() < start + 2 {
            return Err(format!("{name} needs a value"));
        }
        Ok(arguments.drain(start..start + 2).next_back())
    };
    let deemphasis = match option("--de-emphasis")?.as_deref() {
        Some("0") => Deemphasis::None,
        None | Some("50") => Deemphasis::Us50,
        Some("75") => Deemphasis::Us75,
        Some(_) => return Err("the de-emphasis must be 0, 50 or 75".into()),
    };
    let file = option("--audio")?;
    let wav = file.map(|path| Wav::new(&path).map_err(|error| format!("{path}: {error}")));
    Ok((deemphasis, wav.transpose()?))
}

fn run(
    arguments: &[String],
    measured: Option<CrystalError>,
    good: bool,
    (deemphasis, mut wav): (Deemphasis, Option<Wav>),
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
    let mut multipath = multipath::Meter::new(tuner.sample_rate());
    let mut rds = rds::Receiver::new(tuner.sample_rate());
    let mut others = secondary::Receiver::new(tuner.sample_rate());
    let (mut decoder, mut has_rds) = (Decoder::new(station_hz), false);
    let mut stereo = stereo::Decoder::new(tuner.sample_rate(), deemphasis);
    let (mut left, mut right, mut sound) = (Vec::new(), Vec::new(), Sound::default());
    let (mut time, mut gaps) = ([Duration::ZERO; 6], 0);
    while level.samples as f64 / tuner.sample_rate() < seconds {
        let block = match reader.next(Duration::from_secs(3)) {
            Ok(block) => block.ok_or("the receiver gives no samples")?,
            Err(_) => break,
        };
        if block.gap_before != Gap::None {
            gaps += 1;
            tuner.restart(block.first_sample);
            meter.restart();
            multipath.restart();
            rds.restart();
            others.restart();
            stereo.restart();
        }
        if let Samples::U8(bytes) = block.samples() {
            let start = Instant::now();
            mpx.clear();
            tuner.process(bytes, &mut mpx);
            time[0] += start.elapsed();
            let start = Instant::now();
            meter.process(&mpx);
            time[1] += start.elapsed();
            let start = Instant::now();
            rds.process(&mpx, |group| decoder.add(&group));
            has_rds |= rds.has_rds();
            time[2] += start.elapsed();
            let start = Instant::now();
            others.process(&mpx);
            time[3] += start.elapsed();
            let start = Instant::now();
            multipath.process(tuner.station());
            time[4] += start.elapsed();
            let start = Instant::now();
            left.clear();
            right.clear();
            stereo.process(&mpx, &mut left, &mut right);
            time[5] += start.elapsed();
            sound.add(&left, &right);
            if let Some(wav) = &mut wav {
                wav.add(&left, &right)?;
            }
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
    sound.print(stereo.is_stereo(), deemphasis);
    if let Some(wav) = wav {
        wav.finish()?;
    }
    let reflections = multipath.result().map_or(Verdict::NotSure, reflections);
    print_multipath(multipath.result());
    let text = match reflections {
        Verdict::Inside => "sufficiently weak",
        Verdict::NotSure => "not sure",
        Verdict::Outside => "TOO STRONG. Noise or a different station can also be the cause",
    };
    println!("  Reflections, ITU condition: {text}");
    print_rds(&rds, decoder.data(), crystal);
    let signals = others.signals(&rds);
    print_signals(signals.as_deref());
    let good = good && reflections != Verdict::Outside;
    compare(&meter, &tuner, station_hz, crystal, good, has_rds);
    compare_secondary(&meter, &rds, has_rds, signals.as_deref(), good);
    println!(
        "Calculation for 1 s of radio: tuner {:.1} ms, measurements {:.1} ms, RDS {:.1} ms, signals above RDS {:.1} ms, multipath {:.1} ms, audio {:.1} ms. Gaps: {gaps}",
        time[0].as_secs_f64() * 1000.0 / length,
        time[1].as_secs_f64() * 1000.0 / length,
        time[2].as_secs_f64() * 1000.0 / length,
        time[3].as_secs_f64() * 1000.0 / length,
        time[4].as_secs_f64() * 1000.0 / length,
        time[5].as_secs_f64() * 1000.0 / length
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

/// The levels of the audio: the sum of the squares and the largest value in the left
/// and in the right channel.
#[derive(Default)]
struct Sound {
    channels: [(f64, f64); 2],
    samples: usize,
}

impl Sound {
    fn add(&mut self, left: &[f64], right: &[f64]) {
        for ((squares, peak), samples) in self.channels.iter_mut().zip([left, right]) {
            for x in samples {
                *squares += x * x;
                *peak = peak.max(x.abs());
            }
        }
        self.samples += left.len();
    }

    fn print(&self, is_stereo: bool, deemphasis: Deemphasis) {
        if self.samples == 0 {
            println!("Audio: not sufficient time");
            return;
        }
        let [left, right] = self.channels.map(|(squares, peak)| {
            let rms = 10.0 * (squares / self.samples as f64).log10();
            format!("{rms:.1} dB rms, peak {:.1} dB", 20.0 * peak.log10())
        });
        println!(
            "Audio: {}, de-emphasis {:.0} µs, 0 dB is 75 kHz",
            if is_stereo { "stereo" } else { "mono" },
            deemphasis.seconds() * 1e6
        );
        println!("  Left: {left}. Right: {right}");
    }
}

/// A WAV file with two channels, 48 kHz and 32-bit floating-point numbers.
struct Wav {
    file: BufWriter<File>,
    /// The length of the samples in bytes.
    length: u32,
}

impl Wav {
    /// Makes a new file. It never changes a file that exists.
    fn new(path: &str) -> io::Result<Self> {
        let mut wav = Self {
            file: BufWriter::new(File::create_new(path)?),
            length: 0,
        };
        wav.header()?;
        Ok(wav)
    }

    fn header(&mut self) -> io::Result<()> {
        const RATE: u32 = 48_000;
        self.file.write_all(b"RIFF")?;
        self.file.write_all(&(self.length + 36).to_le_bytes())?;
        self.file.write_all(b"WAVEfmt ")?;
        self.file.write_all(&16_u32.to_le_bytes())?;
        // Floating-point numbers, two channels
        self.file.write_all(&[3, 0, 2, 0])?;
        self.file.write_all(&RATE.to_le_bytes())?;
        self.file.write_all(&(RATE * 8).to_le_bytes())?;
        // 8 bytes for the two channels, 32 bits for each one
        self.file.write_all(&[8, 0, 32, 0])?;
        self.file.write_all(b"data")?;
        self.file.write_all(&self.length.to_le_bytes())
    }

    fn add(&mut self, left: &[f64], right: &[f64]) -> Result<(), Box<dyn Error>> {
        let bytes = u32::try_from(left.len() * 8)?;
        self.length = self
            .length
            .checked_add(bytes)
            .filter(|length| *length < u32::MAX - 36)
            .ok_or("the WAV file is too long")?;
        for sample in left.iter().zip(right).flat_map(|(l, r)| [*l, *r]) {
            self.file.write_all(&(sample as f32).to_le_bytes())?;
        }
        Ok(())
    }

    /// Writes the correct length.
    fn finish(mut self) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        self.header()?;
        self.file.flush()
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

/// The effect of reflected waves.
fn print_multipath(multipath: Option<Multipath>) {
    println!();
    let Some(result) = multipath else {
        println!("Multipath: not sufficient time");
        return;
    };
    println!(
        "Multipath, mean of {} s: AM depth {:.1} %, of which noise can cause {:.1} %",
        result.seconds, result.am_depth, result.noise
    );
    match result.curve {
        Some(curve) => println!(
            "  Channel response {:.1} %, gradient {:.2} %/kHz, from {:+.0} to {:+.0} kHz",
            curve.response,
            curve.gradient,
            curve.range_hz[0] / 1e3,
            curve.range_hz[1] / 1e3
        ),
        None => println!("  Channel response: not sufficient modulation"),
    }
}

/// Compares the multipath reception with the condition of the ITU.
fn reflections(result: Multipath) -> Verdict {
    let [level, slope] = LEVEL_UNCERTAINTY;
    let value = |value: fn(Curve) -> f64, uncertainty| {
        let value = result.curve.map(value);
        value.map_or(Interval::UNKNOWN, |x| Interval::new(x, uncertainty))
    };
    itu::reflections(&Reflections {
        am_depth: Interval::range(
            result.am_depth - result.noise - level,
            result.am_depth + level,
        ),
        response: value(|curve| curve.response, level),
        gradient: value(|curve| curve.gradient, slope),
        width_hz: result
            .curve
            .map_or(0.0, |curve| curve.range_hz[1] - curve.range_hz[0]),
        seconds: result.seconds as f64,
    })
}

/// The measurements and the data of RDS.
fn print_rds(rds: &rds::Receiver, data: &Data, crystal: CrystalError) {
    println!();
    let Some(result) = rds.measurement() else {
        println!("RDS: none");
        return;
    };
    println!(
        "RDS: {:.2} kHz ±{:.2} kHz, {:.2} Hz ±{:.2} Hz, signal to noise {:.0} dB",
        result.deviation_hz / 1e3,
        result.deviation_uncertainty_hz / 1e3,
        result.frequency_hz,
        crystal.uncertainty_hz(result.frequency_hz) + rds::FREQUENCY_UNCERTAINTY_HZ,
        result.signal_to_noise_db
    );
    match result.phase {
        PilotPhase::Locked {
            degrees,
            uncertainty,
        } => println!("  Phase to the pilot: {degrees:.1} degrees ±{uncertainty:.1} degrees"),
        PilotPhase::NotLocked => println!("  Phase to the pilot: not constant"),
        PilotPhase::NoPilot => println!("  Phase to the pilot: there is no pilot"),
    }
    let counts = rds.blocks().counts();
    println!(
        "  Blocks: {}, with errors {} ({:.2} %), corrected {}, position lost {} times",
        counts.blocks,
        counts.errors,
        100.0 * counts.errors as f64 / counts.blocks.max(1) as f64,
        counts.corrected,
        counts.losses
    );
    print_data(data);
}

/// The signals from 60 to 99 kHz.
fn print_signals(signals: Option<&[Signal]>) {
    println!();
    let Some(signals) = signals else {
        println!("Signals above RDS: not sufficient time");
        return;
    };
    if signals.is_empty() {
        println!("Signals above RDS, 60 to 99 kHz: none (RDS2: none)");
    }
    for signal in signals {
        let name = match signal.kind {
            Kind::Rds2(stream) => format!("RDS2, stream {stream}"),
            Kind::RdsCopy => "Copy of RDS, from distortion or reflections".to_owned(),
            Kind::Unknown => "Signal, type not known".to_owned(),
        };
        let [smallest, largest] = signal.deviation_hz;
        println!(
            "{name}: {:.1} to {:.1} kHz, level {:.2} to {:.2} kHz",
            signal.from_hz / 1e3,
            signal.to_hz / 1e3,
            smallest / 1e3,
            largest / 1e3
        );
    }
}

fn print_data(data: &Data) {
    let line = |name: &str, value: Option<String>| {
        if let Some(value) = value {
            println!("  {name}: {value}");
        }
    };
    let yes = |value: bool| if value { "yes" } else { "no" }.to_owned();
    let quoted = |text: &Option<String>| text.as_ref().map(|text| format!("{text:?}"));
    let hex = |value| format!("{value:04X}");
    line("Identification (PI)", data.identification.map(hex));
    line(
        "Country code (ECC)",
        data.country_code.map(|code| format!("{code:02X}")),
    );
    line("Station name (PS)", quoted(&data.name));
    if data.name_changes > 0 {
        line("Name changes", Some(data.name_changes.to_string()));
    }
    line("Long station name", quoted(&data.long_name));
    let programme = data.programme_type;
    line(
        "Programme type (PTY)",
        programme.map(|code| format!("{code}, {}", programme_type(code))),
    );
    line("Programme type name", quoted(&data.programme_type_name));
    line("Traffic programme (TP)", data.traffic_programme.map(yes));
    line(
        "Traffic announcement (TA)",
        data.traffic_announcement.map(yes),
    );
    line("RadioText", quoted(&data.radio_text));
    line("Enhanced RadioText", quoted(&data.enhanced_radio_text));
    for (tags, text) in [
        (&data.radio_text_plus, &data.radio_text),
        (&data.enhanced_radio_text_plus, &data.enhanced_radio_text),
    ] {
        if let (Some(tags), Some(text)) = (tags, text) {
            for (content, part) in tags.parts(text) {
                line(content_type(content), Some(format!("{part:?}")));
            }
        }
    }
    line("Clock (local time)", data.clock.map(|clock| local(&clock)));
    line(
        "Alternative frequencies (AF)",
        frequencies(&data.alternatives),
    );
    line(
        "Alternative frequencies with 9 bits",
        frequencies(&data.long_alternatives),
    );
    for (&identification, network) in &data.other_networks {
        let name = network.name.as_deref().unwrap_or("?");
        line(
            "Other station",
            Some(format!("{identification:04X} {name:?}")),
        );
    }
    for (&identification, application) in &data.applications {
        let value = format!("{identification:04X} in {}", group(application.group));
        line("Application (ODA)", Some(value));
    }
    let groups = data
        .groups
        .iter()
        .enumerate()
        .filter(|(_, count)| **count > 0);
    let groups = groups.map(|(n, count)| format!("{} {count}", group(n as u8)));
    line("Groups", Some(groups.collect::<Vec<_>>().join(", ")));
}

fn group(code: u8) -> String {
    format!("{}{}", code >> 1, if code & 1 == 0 { "A" } else { "B" })
}

fn local(clock: &Clock) -> String {
    let (date, hour, minute) = clock.local();
    let date = date.map_or("no date".to_owned(), |(year, month, day)| {
        format!("{year}-{month:02}-{day:02}")
    });
    format!(
        "{date} {hour:02}:{minute:02}, {:+.1} h from UTC",
        f64::from(clock.offset_minutes) / 60.0
    )
}

fn frequencies(alternatives: &Alternatives) -> Option<String> {
    let text = |frequency: Frequency| match frequency {
        Frequency::Fm(frequency) => format!("{:.1} MHz", f64::from(frequency) / 10.0),
        // The MF frequencies are those of the Americas.
        Frequency::LfMf(_) => frequency
            .khz(true)
            .map_or("?".to_owned(), |khz| format!("{khz} kHz")),
    };
    if let Some(list) = &alternatives.list {
        if list.is_empty() {
            return Some("the station has none".to_owned());
        }
        return Some(
            list.iter()
                .copied()
                .map(text)
                .collect::<Vec<_>>()
                .join(", "),
        );
    }
    let lists = alternatives.transmitters.iter().map(|(&tuned, list)| {
        let list = list.iter().map(|x| text(x.frequency));
        format!("{} -> {}", text(tuned), list.collect::<Vec<_>>().join(", "))
    });
    let lists = lists.collect::<Vec<_>>().join("; ");
    (!lists.is_empty()).then_some(lists)
}

/// Compares the values with the limits.
fn compare(
    meter: &Meter,
    tuner: &Tuner,
    station_hz: f64,
    crystal: CrystalError,
    good: bool,
    has_rds: bool,
) {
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
    let seconds = statistics.samples() as f64 / tuner.sample_rate();
    let itu = if good {
        let part = statistics.part_above(itu::DEVIATION_KHZ);
        itu::deviation(part, seconds)
    } else {
        Verdict::NotSure
    };
    let peak = level(meter.largest_frequent_peak_hz(), Interval::deviation);
    // Without a pilot there is no stereo, and the higher limit does not apply. The
    // program cannot find secondary channels other than RDS.
    let secondary = match (pilot.frequency_hz, has_rds) {
        (None, _) => Some(false),
        (Some(_), true) => Some(true),
        (Some(_), false) => None,
    };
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

/// Compares the secondary channels, which include RDS, with the limits of Anatel.
fn compare_secondary(
    meter: &Meter,
    rds: &rds::Receiver,
    has_rds: bool,
    signals: Option<&[Signal]>,
    good: bool,
) {
    let (Some(pilot), Some(signals)) = (meter.pilot(), signals) else {
        return;
    };
    let stereo = pilot.frequency_hz.is_some();
    let channels = |from_hz: f64| {
        let signals = signals.iter().filter(move |x| x.to_hz > from_hz);
        signals.map(|signal| {
            let [smallest, largest] = signal.deviation_hz;
            match signal.kind {
                Kind::Rds2(_) => Interval::range(smallest, largest),
                // The cause can be the reception, and not the station.
                Kind::RdsCopy | Kind::Unknown => Interval::range(0.0, largest),
            }
        })
    };
    let first = match rds.measurement() {
        Some(x) => Interval::new(x.deviation_hz, x.deviation_uncertainty_hz),
        None if has_rds => Interval::UNKNOWN,
        None => Interval::new(0.0, 0.0),
    };
    let mut sum: Interval = channels(0.0).chain([first]).sum();
    if !stereo {
        // In mono, channels are possible from 20 kHz. The program does not find
        // those below 60 kHz.
        sum = sum.or_more();
    }
    let mut above: Interval = channels(75e3).sum();
    if !good {
        (sum, above) = (Interval::UNKNOWN, Interval::UNKNOWN);
    }
    let sum = anatel::secondary_channels(sum, stereo);
    let above = anatel::secondary_channels_above_75_khz(above);
    for (name, verdict) in [("RDS and others", sum), ("Above 75 kHz", above)] {
        println!("{name:<18} {:<17} {}", "no limit", text(verdict));
    }
    println!();
}

fn text(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Inside => "in the limit",
        Verdict::NotSure => "not sure",
        Verdict::Outside => "OUT OF THE LIMIT",
    }
}
