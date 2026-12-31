// SPDX-License-Identifier: AGPL-3.0-only

//! A test of a real sound card, for a person. It shows the devices, records one
//! input and shows what overseer finds, or plays a tone. It writes no files.

use std::process::ExitCode;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use overseer_sound::alsa::Alsa;
#[cfg(windows)]
use overseer_sound::asio::Asio;
#[cfg(target_os = "linux")]
use overseer_sound::jack::Jack;
#[cfg(target_os = "linux")]
use overseer_sound::pipewire::PipeWire;
#[cfg(windows)]
use overseer_sound::wasapi::{Mode, Wasapi};
use overseer_sound::{
    Address, BitUse, Block, Device, Error, Event, InputRequest, InputStream, OutputRequest,
    PathState, SoundOutput, SoundSystem, System,
};

const USAGE: &str = "\
Usage:
  sound-card-test                                      Show the devices
  sound-card-test <device> [rate] [seconds] [shared]   Test an input
  sound-card-test tone [output] [seconds]              Play a quiet tone

The device is a number or an address from the list. The output is a number from
the list of outputs, and without it, the tone uses the usual device.
The usual values are 192000 Hz and 10 seconds.
For WASAPI on Windows, the test uses exclusive mode. The word shared selects
shared mode.";

/// The sound systems of this computer.
#[cfg(target_os = "linux")]
const SYSTEMS: [System; 3] = [System::PipeWire, System::Jack, System::Alsa];
#[cfg(windows)]
const SYSTEMS: [System; 2] = [System::Wasapi, System::Asio];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[&str]) -> Result<(), String> {
    let (args, shared) = match args {
        [args @ .., "shared"] => (args, true),
        args => (args, false),
    };
    let number = |text: &str| text.parse::<u32>().map_err(|_| USAGE.to_owned());
    let (device, rate_hz, seconds) = match args {
        [] => {
            show_devices(shared);
            return Ok(());
        }
        ["tone"] => return play_tone(None, 5),
        ["tone", output] => return play_tone(Some(number(output)?), 5),
        ["tone", output, seconds] => return play_tone(Some(number(output)?), number(seconds)?),
        [device] if !device.starts_with('-') => (device, 192_000, 10),
        [device, rate] => (device, number(rate)?, 10),
        [device, rate, seconds] => (device, number(rate)?, number(seconds)?),
        _ => return Err(USAGE.to_owned()),
    };
    let address = find_address(device, shared)?;
    println!("Device:            {address}");
    let request = InputRequest {
        device: address.device,
        rate_hz,
        channels: 1,
        encoding: None,
    };
    let stream = open_system(address.system, shared)
        .and_then(|system| system.open_input(&request))
        .map_err(|error| error.to_string())?;
    test(stream, Duration::from_secs(u64::from(seconds)))
}

/// Reads an address, or finds the device with this number in the list.
fn find_address(text: &str, shared: bool) -> Result<Address, String> {
    let Ok(number) = text.parse::<usize>() else {
        return text.parse().map_err(|error: Error| error.to_string());
    };
    SYSTEMS
        .into_iter()
        .filter_map(|system| devices(system, shared).ok())
        .flatten()
        .nth(number.wrapping_sub(1))
        .map(|device| Address {
            system: device.system,
            device: device.full_name,
        })
        .ok_or_else(|| format!("The list has no device {number}"))
}

#[cfg(target_os = "linux")]
fn open_system(system: System, _: bool) -> Result<Box<dyn SoundSystem>, Error> {
    match system {
        System::PipeWire => Ok(Box::new(PipeWire::new()?)),
        System::Jack => Ok(Box::new(Jack::new()?)),
        System::Alsa => Ok(Box::new(Alsa::new()?)),
        system => Err(unknown(system)),
    }
}

#[cfg(windows)]
fn open_system(system: System, shared: bool) -> Result<Box<dyn SoundSystem>, Error> {
    let mode = if shared {
        Mode::Shared
    } else {
        Mode::Exclusive
    };
    match system {
        System::Wasapi => Ok(Box::new(Wasapi::new(mode))),
        System::Asio => Ok(Box::new(Asio)),
        system => Err(unknown(system)),
    }
}

/// The sound system for listening.
#[cfg(target_os = "linux")]
fn open_output_system() -> Result<impl SoundOutput, Error> {
    PipeWire::new()
}

#[cfg(windows)]
fn open_output_system() -> Result<impl SoundOutput, Error> {
    Ok(Wasapi::new(Mode::Shared))
}

fn unknown(system: System) -> Error {
    Error::SystemNotAvailable {
        system,
        reason: "this program does not have it".to_owned(),
    }
}

fn devices(system: System, shared: bool) -> Result<Vec<Device>, Error> {
    open_system(system, shared)?.devices()
}

/// Shows the devices of each system, or the reason why there are none.
fn show_devices(shared: bool) {
    let mut number = 0;
    for system in SYSTEMS {
        println!("{system}:");
        match devices(system, shared) {
            Err(error) => println!("  {error}"),
            Ok(devices) if devices.is_empty() => println!("  No input devices"),
            Ok(devices) => {
                for device in devices {
                    number += 1;
                    println!("  {number}. {}", device.description);
                    println!("     Address:  {}", device.address());
                    println!("     Channels: {}", device.channels);
                    println!("     Rates:    {:?} Hz", device.rates_hz);
                    println!("     Formats:  {:?}", device.encodings);
                }
            }
        }
        println!();
    }
    println!("Outputs, for listening:");
    match open_output_system().and_then(|system| system.outputs()) {
        Err(error) => println!("  {error}"),
        Ok(outputs) if outputs.is_empty() => println!("  No output devices"),
        Ok(outputs) => {
            for (number, output) in (1..).zip(outputs) {
                println!("  {number}. {}", output.description);
            }
        }
    }
}

/// Plays 440 Hz at -30 dBFS, in the same steps as a source in real time.
fn play_tone(output: Option<u32>, seconds: u32) -> Result<(), String> {
    const RATE_HZ: u32 = 48_000;
    const BLOCK: u32 = RATE_HZ / 100;
    let text = |error: Error| error.to_string();
    let system = open_output_system().map_err(text)?;
    let device = match output {
        None => None,
        Some(number) => {
            let index = (number as usize).wrapping_sub(1);
            let device = system.outputs().map_err(text)?.into_iter().nth(index);
            let device = device.ok_or_else(|| format!("The list has no output {number}"))?;
            println!("Output:          {}", device.description);
            Some(device.full_name)
        }
    };
    let request = OutputRequest {
        device,
        rate_hz: RATE_HZ,
        channels: 1,
    };
    let mut stream = system.open_output(&request).map_err(text)?;
    println!("Playing {seconds} seconds ...");
    let level = 10_f64.powf(-30.0 / 20.0);
    let step = std::f64::consts::TAU * 440.0 / f64::from(RATE_HZ);
    let start = Instant::now();
    let mut discarded = 0;
    for block in 0..seconds.saturating_mul(RATE_HZ / BLOCK) {
        let first = block * BLOCK;
        let samples: Vec<f32> = (first..first + BLOCK)
            .map(|frame| ((f64::from(frame) * step).sin() * level) as f32)
            .collect();
        discarded += stream.write(&samples);
        if stream.is_ended() {
            return Err("The output device stopped".to_owned());
        }
        let next = Duration::from_millis(10) * (block + 1);
        std::thread::sleep(next.saturating_sub(start.elapsed()));
    }
    println!("Discarded:       {discarded} frames");
    Ok(())
}

/// The results of one channel.
#[derive(Clone, Default)]
struct Channel {
    peak: f64,
    sum: f64,
    squares: f64,
    bits: BitUse,
}

fn test(mut stream: InputStream, time: Duration) -> Result<(), String> {
    let actual = stream.actual();
    println!("Rate:              {} Hz", actual.rate_hz);
    match actual.device_bits {
        Some(bits) => println!("Bits of the card:  {bits}"),
        None => println!("Bits of the card:  not known"),
    }
    println!("Path:              {}", describe(actual.path));
    println!("Recording {} seconds ...", time.as_secs());

    let mut channels = vec![Channel::default(); usize::from(actual.channels)];
    let mut block = Block::default();
    let mut values = Vec::new();
    let mut words = Vec::new();
    let (mut frames, mut gaps) = (0_u64, 0);
    let (mut first, mut last) = (None, None);
    let start = Instant::now();
    while start.elapsed() < time {
        match stream.read(&mut block, Duration::from_secs(1)) {
            Event::Samples => {
                frames += block.frames() as u64;
                let now = block.time_ns().map(|time| (block.first_frame(), time));
                first = first.or(now);
                last = now.or(last);
                for (number, channel) in (0..).zip(&mut channels) {
                    values.clear();
                    let result = block.channel_f64(number, &mut values);
                    result.map_err(|error| error.to_string())?;
                    for value in &values {
                        channel.peak = channel.peak.max(value.abs());
                        channel.sum += value;
                        channel.squares += value * value;
                    }
                    words.clear();
                    let step = usize::from(block.channels());
                    words.extend(block.words().iter().skip(usize::from(number)).step_by(step));
                    channel.bits.add(block.encoding(), &words);
                }
            }
            Event::Lost(loss) => {
                gaps += 1;
                println!("Lost samples:      {loss:?}");
            }
            Event::PathChanged(path) => println!("Path changed:      {}", describe(path)),
            Event::Timeout => println!("No samples for 1 second"),
            Event::Ended(end) => {
                println!("The stream ended:  {end:?}");
                break;
            }
        }
    }

    println!("Frames:            {frames}");
    println!("Gaps:              {gaps}");
    if let (Some(first), Some(last)) = (first, last)
        && last.1 > first.1
    {
        let seconds = (last.1 - first.1) as f64 / 1e9;
        let rate_hz = (last.0 - first.0) as f64 / seconds;
        let ppm = (rate_hz / f64::from(actual.rate_hz) - 1.0) * 1e6;
        println!("Clock of the card: {ppm:+.0} ppm against the computer (approximate)");
    }
    for (number, channel) in (1..).zip(&channels) {
        let count = frames.max(1) as f64;
        let mean = channel.sum / count;
        let rms = (channel.squares / count - mean * mean).max(0.0).sqrt();
        let bits = channel.bits.used_bits();
        println!(
            "Input {number}:           peak {:.1} dBFS, RMS {:.1} dBFS, DC {mean:+.6}, {}",
            decibels(channel.peak),
            decibels(rms),
            bits.map_or("only zeros".to_owned(), |bits| format!("{bits} bits used")),
        );
    }
    let actual = stream.actual();
    if actual.path == PathState::SystemMixer && actual.system == System::PipeWire {
        println!(
            "\nThe path is not checked. Set the input volume to 100 %, and select the \
             profile \"Pro Audio\" for the card. Then do the test again."
        );
    }
    Ok(())
}

fn decibels(value: f64) -> f64 {
    20.0 * value.log10()
}

fn describe(path: PathState) -> &'static str {
    match path {
        PathState::Direct => "direct: no other software is in the path",
        PathState::Checked => "checked: no software changes the samples",
        PathState::SystemMixer => "system mixer: other software can change the samples",
    }
}
