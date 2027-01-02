// SPDX-License-Identifier: AGPL-3.0-only

//! Reads an Icecast, Shoutcast or HLS station, and shows its data, its faults and its
//! loudness:
//!
//! `cargo run --release -p overseer-input --example stream-test -- <address> [options]`
//!
//! - `--time <seconds>`: the duration, usually 60 s.
//! - `--aac <file>`: the AAC library, which each user compiles.
//! - `--proxy <address>`: an HTTP proxy.
//! - `--bit-rate <bit/s>`: the largest bit rate of an HLS variant.
//! - `--versions`: shows the audio versions of an HLS station, and stops.
//! - `--version <number>`: reads this audio version, and not the automatic one.
//! - `--segments`: shows each HLS segment.

use std::error::Error;
use std::path::{Path, absolute};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use overseer_aac_sys::{Library, Position};
use overseer_audio::{Channel, Meter};
use overseer_input::stream::{
    Audio, Connection, Decoder, Delivery, Event, Fault, Item, Output, Reader, Segment, Settings,
    Title, Variant, Wait, variants,
};
use overseer_net::{Address, Stop};

/// The option for the separate process that tests a library.
const TRIAL: &str = "--aac-trial";

fn main() -> Result<(), Box<dyn Error>> {
    let mut address: Option<Address> = None;
    let mut time = Duration::from_secs(60);
    let mut library = None;
    let mut settings = Settings::default();
    let mut segments = false;
    let mut show_versions = false;
    let mut version: Option<usize> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            TRIAL => return Ok(Library::open(Path::new(&value()?))?.self_test()?),
            "--time" => time = Duration::from_secs(value()?.parse()?),
            "--aac" => library = Some(open_library(&absolute(value()?)?)?),
            "--bit-rate" => settings.largest_bit_rate = Some(value()?.parse()?),
            "--versions" => show_versions = true,
            "--version" => version = Some(value()?.parse()?),
            "--segments" => segments = true,
            "--proxy" => settings.network.proxy = Some(value()?.parse()?),
            _ => address = Some(arg.parse()?),
        }
    }
    let address = address.ok_or("Give the address of a station")?;
    if show_versions || version.is_some() {
        let mut list = variants(&address, settings.network.clone(), Stop::default())?;
        if show_versions {
            if list.is_empty() {
                println!("The station has only one version");
            }
            for (number, variant) in list.iter().enumerate() {
                println!("{:>3}  {}", number + 1, describe(variant));
            }
            return Ok(());
        }
        let index = version.and_then(|number| number.checked_sub(1));
        let index = index.filter(|index| *index < list.len());
        settings.variant = Some(list.swap_remove(index.ok_or("There is no such version")?));
    }
    let reader = Reader::open(address, settings)?;
    let mut station = Station::new(Decoder::new(library));
    station.show_segments = segments;
    let start = Instant::now();
    let result = loop {
        let Some(left) = time.checked_sub(start.elapsed()) else {
            break Ok(());
        };
        match reader.next(left) {
            Ok(item) => {
                let seconds = item.at.saturating_duration_since(start).as_secs_f64();
                if let Err(fault) = station.add(item, seconds) {
                    break Err(fault);
                }
            }
            Err(Wait::Late | Wait::End) => break Ok(()),
        }
    };
    station.finish();
    result
}

/// Opens the AAC library. A damaged file can stop the process, so a different
/// process tests it first.
fn open_library(path: &Path) -> Result<Library, Box<dyn Error>> {
    let mut trial = Command::new(std::env::current_exe()?)
        .arg(TRIAL)
        .arg(path)
        .stdin(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = trial.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(10) {
            trial.kill()?;
            break trial.wait()?;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if !status.success() {
        return Err("the AAC library did not pass its test".into());
    }
    let library = Library::open(path)?;
    println!("AAC library: {}", library.description());
    Ok(library)
}

/// The measurement of audio with one format.
struct Section {
    sample_rate: u32,
    codec: &'static str,
    /// The number of bits, if the codec has it.
    bits: Option<u32>,
    meter: Meter,
    /// The samples of each channel.
    channels: Vec<Vec<f64>>,
}

impl Section {
    fn new(audio: &Audio<'_>) -> Result<Self, overseer_audio::Error> {
        let positions: Vec<_> = (0..audio.channels)
            .map(|channel| match audio.position(channel) {
                Position::Side | Position::Back => Channel::Surround,
                Position::LowFrequency => Channel::LowFrequency,
                Position::Front | Position::Other => Channel::Front,
            })
            .collect();
        Ok(Self {
            sample_rate: audio.sample_rate,
            codec: audio.codec,
            bits: audio.bits,
            meter: Meter::new(audio.sample_rate, &positions)?,
            channels: vec![Vec::new(); audio.channels],
        })
    }

    fn agrees_with(&self, audio: &Audio<'_>) -> bool {
        (self.sample_rate, self.codec, self.bits, self.channels.len())
            == (audio.sample_rate, audio.codec, audio.bits, audio.channels)
    }

    /// Measures the samples. Gives the last loudness.
    fn measure(&mut self, samples: &[f32]) -> Option<(Option<f64>, Option<f64>)> {
        let count = self.channels.len();
        for (number, channel) in self.channels.iter_mut().enumerate() {
            channel.clear();
            let samples = samples.iter().skip(number).step_by(count);
            channel.extend(samples.map(|sample| f64::from(*sample)));
        }
        let channels: Vec<_> = self.channels.iter().map(Vec::as_slice).collect();
        let mut last = None;
        self.meter.process(&channels, |step| {
            last = Some((step.momentary, step.short_term));
        });
        last
    }

    fn show(mut self) {
        self.meter.restart();
        let summary = self.meter.summary();
        println!(
            "Measured: {}{}, {} Hz, {} channels, {:.1} s",
            self.codec,
            self.bits
                .map_or(String::new(), |bits| format!(" ({bits} bits)")),
            self.sample_rate,
            self.channels.len(),
            summary.samples as f64 / f64::from(self.sample_rate)
        );
        show("Integrated loudness", summary.integrated, "LUFS");
        show("Loudness range", summary.loudness_range, "LU");
        show("Largest momentary", summary.largest_momentary, "LUFS");
        show("Largest short-term", summary.largest_short_term, "LUFS");
        for (number, channel) in summary.channels.iter().enumerate() {
            let name = format!("True peak, channel {}", number + 1);
            show(&name, Some(channel.true_peak_db), "dBTP");
        }
    }
}

/// Shows a new title. An empty text repeats the last title.
fn show_title(last: &mut Option<String>, title: Title, time: f64) {
    if !title.text.is_empty() && title.title != *last {
        let text = title.title.as_deref().unwrap_or(&title.text);
        println!("{time:8.2}  Title: {text}");
        *last = title.title;
    }
}

fn show(name: &str, value: Option<f64>, unit: &str) {
    match value {
        Some(value) => println!("  {name:<21} {value:>7.2} {unit}"),
        None => println!("  {name:<21} no result"),
    }
}

/// All that the program knows about the station.
struct Station {
    decoder: Decoder,
    declared: Option<String>,
    section: Option<Section>,
    delivery: Delivery,
    bytes: u64,
    /// The seconds of audio that were not measured, because they come after an
    /// interruption.
    not_measured: f64,
    interrupted: bool,
    title: Option<String>,
    /// The time of the next line with the loudness.
    next_line: f64,
    /// The HLS segments, and their declared duration in seconds.
    segments: u64,
    segment_seconds: f64,
    show_segments: bool,
}

impl Station {
    fn new(decoder: Decoder) -> Self {
        Self {
            decoder,
            declared: None,
            section: None,
            delivery: Delivery::default(),
            bytes: 0,
            not_measured: 0.0,
            interrupted: false,
            title: None,
            next_line: 0.0,
            segments: 0,
            segment_seconds: 0.0,
            show_segments: false,
        }
    }

    fn add(&mut self, item: Item, time: f64) -> Result<(), Box<dyn Error>> {
        match item.event {
            Event::Connected(connection) => {
                show_connection(&connection, time);
                self.decoder.connected(connection.declared.as_deref());
                self.declared = connection.declared;
            }
            Event::Segment(segment) => self.segment(&segment, item.at, time)?,
            Event::Problem(problem) => println!("{time:8.2}  WARNING  {problem}"),
            Event::Data(data) => self.decode(&data, item.at, time)?,
            Event::Title(title) => {
                show_title(&mut self.title, title, time);
            }
            Event::UnknownBlock => println!("{time:8.2}  WARNING  Incorrect title data"),
            Event::Failed(fault, delay) => {
                println!("{time:8.2}  WARNING  {fault}. Next attempt in {delay:?}");
            }
            Event::Lost(fault, delay) => {
                println!("{time:8.2}  WARNING  {fault}. Next attempt in {delay:?}");
                self.delivery.add(item.at, 0.0);
                self.end_connection();
            }
            Event::Waited(waited) => {
                println!("{time:8.2}  WARNING  This program was too slow for {waited:?}");
            }
            Event::Stopped(Fault::Ended) => println!("{time:8.2}  End of the recording"),
            Event::Stopped(fault) => return Err(fault.to_string().into()),
        }
        Ok(())
    }

    fn segment(&mut self, segment: &Segment, at: Instant, time: f64) -> Result<(), Box<dyn Error>> {
        self.segments += 1;
        self.segment_seconds += segment.seconds;
        if self.show_segments {
            println!(
                "{time:8.2}  Segment {}: {:.3} s, {}{}",
                segment.number,
                segment.seconds,
                segment.declared.as_deref().unwrap_or("no type"),
                segment
                    .title
                    .as_ref()
                    .map_or(String::new(), |title| format!(", {title}")),
            );
        }
        if segment.too_long {
            println!("{time:8.2}  WARNING  The segment is longer than the target duration");
        }
        if segment.discontinuity {
            println!("{time:8.2}  Discontinuity");
        }
        self.declared.clone_from(&segment.declared);
        self.run(at, time, |decoder, give| {
            decoder.segment(segment, give);
        })
    }

    fn decode(&mut self, data: &[u8], at: Instant, time: f64) -> Result<(), Box<dyn Error>> {
        self.bytes += data.len() as u64;
        self.run(at, time, |decoder, give| decoder.decode(data, give))
    }

    fn run(
        &mut self,
        at: Instant,
        time: f64,
        operation: impl FnOnce(&mut Decoder, &mut dyn FnMut(Output<'_>)),
    ) -> Result<(), Box<dyn Error>> {
        let mut seconds = 0.0;
        let mut loudness = None;
        let mut result = Ok(());
        let Self {
            decoder,
            declared,
            section,
            not_measured,
            interrupted,
            title: last_title,
            ..
        } = self;
        operation(decoder, &mut |output| match output {
            Output::Format(format) => {
                println!("{time:8.2}  Format: {format}");
                // The declared type is that of the container, which comes first.
                if let Some(declared) = declared.take()
                    && format.agrees_with(Some(&declared)) == Some(false)
                {
                    println!("{time:8.2}  WARNING  The server declares {declared}");
                }
            }
            Output::Title(title) => show_title(last_title, title, time),
            Output::NotDecoded(reason) => println!("{time:8.2}  Not measured: {reason}"),
            Output::Audio(audio) => {
                seconds += audio.seconds();
                if let Some(reason) = audio.interruption {
                    if !*interrupted {
                        println!("{time:8.2}  Interruption: {reason:?}");
                        if let Some(section) = section {
                            section.meter.restart();
                        }
                    }
                    *interrupted = true;
                    *not_measured += audio.seconds();
                    return;
                }
                *interrupted = false;
                if !section
                    .as_ref()
                    .is_some_and(|section| section.agrees_with(&audio))
                {
                    if let Some(section) = section.take() {
                        section.show();
                    }
                    match Section::new(&audio) {
                        Ok(new) => *section = Some(new),
                        Err(error) => result = Err(error),
                    }
                }
                if let Some(section) = section {
                    loudness = section.measure(audio.samples).or(loudness);
                }
            }
        });
        result?;
        self.delivery.add(at, seconds);
        if let Some((Some(momentary), Some(short_term))) = loudness
            && time >= self.next_line
        {
            println!("{time:8.2}  Momentary {momentary:.1} LUFS, short-term {short_term:.1} LUFS");
            self.next_line = time + 10.0;
        }
        Ok(())
    }

    /// Shows the speed of the server, and prepares the next connection.
    fn end_connection(&mut self) {
        let delivery = std::mem::take(&mut self.delivery);
        let bytes = std::mem::take(&mut self.bytes);
        if delivery.audio() > 0.0 {
            println!(
                "Connection: {:.1} s of audio in {:.1} s, {:.1} kbit/s. Longest time without \
                 data {:.2} s. A player must wait {:.2} s before it starts",
                delivery.audio(),
                delivery.time().as_secs_f64(),
                bytes as f64 * 0.008 / delivery.audio(),
                delivery.longest_gap().as_secs_f64(),
                delivery.necessary_wait()
            );
        }
    }

    fn finish(mut self) {
        let result = self.run(Instant::now(), 0.0, |decoder, give| decoder.finish(give));
        if let Err(error) = result {
            println!("WARNING  {error}");
        }
        self.end_connection();
        if self.segments > 0 {
            println!(
                "HLS: {} segments with a declared duration of {:.2} s",
                self.segments, self.segment_seconds
            );
        }
        if self.not_measured > 0.0 {
            println!(
                "Not measured after interruptions: {:.2} s",
                self.not_measured
            );
        }
        match self.section {
            Some(section) => section.show(),
            None => println!("Audio: not measured"),
        }
    }
}

/// One line with all that the station declares about an audio version.
fn describe(variant: &Variant) -> String {
    let mut text = format!("{} bit/s", variant.bit_rate);
    for (name, value) in [
        ("", &variant.codecs),
        ("audio ", &variant.audio_name),
        ("language ", &variant.language),
        ("channels ", &variant.channels),
    ] {
        if let Some(value) = value {
            text += &format!(", {name}{value}");
        }
    }
    if variant.video {
        text += ", with video";
    }
    text
}

fn show_connection(connection: &Connection, time: f64) {
    for address in &connection.before {
        println!("{time:8.2}  Step: {address}");
    }
    println!("{time:8.2}  Connected: {}", connection.address);
    let times = connection.times;
    println!(
        "          {}, name {:.0?}, connection {:.0?}, encryption {}, answer {:.0?}",
        connection.peer,
        times.name,
        times.connect,
        times
            .encryption
            .map_or("none".to_owned(), |time| format!("{time:.0?}")),
        times.answer
    );
    if let Some(time) = connection.without_data {
        println!("          {:.1} s without data", time.as_secs_f64());
    }
    if let Some(hls) = &connection.hls {
        for (number, variant) in hls.variants.iter().enumerate() {
            println!(
                "          {} {}. {}",
                if hls.selected == Some(number) {
                    "Selected:"
                } else {
                    "Variant: "
                },
                number + 1,
                describe(variant)
            );
        }
        println!(
            "          HLS version {}, target duration {:?}{}",
            hls.version,
            hls.target_duration,
            if hls.recording { ", a recording" } else { "" }
        );
    }
    let station = &connection.station;
    for (name, value) in [
        ("Type", &connection.declared),
        ("Name", &station.name),
        ("Description", &station.description),
        ("Genre", &station.genre),
        ("Page", &station.url),
        ("Bit rate", &station.bit_rate),
        ("Audio", &station.audio),
        ("Server", &station.server),
    ] {
        if let Some(value) = value {
            println!("          {name}: {value}");
        }
    }
}
