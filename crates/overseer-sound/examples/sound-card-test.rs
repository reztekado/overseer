// SPDX-License-Identifier: AGPL-3.0-only

//! A test of a real sound card, for a person. It shows the input devices, or it
//! records one device and shows what overseer finds. It writes no files.

use std::process::ExitCode;

const USAGE: &str = "\
Usage:
  sound-card-test                             Show the input devices
  sound-card-test <device> [rate] [seconds]   Test a device

Use a complete address from the list. A name without audio: is for PipeWire.
The usual values are 192000 Hz and 10 seconds.";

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

#[cfg(not(target_os = "linux"))]
fn run(_: &[&str]) -> Result<(), String> {
    Err(format!("{USAGE}\n\nThis system has no sound system yet."))
}

#[cfg(target_os = "linux")]
use linux::run;

#[cfg(target_os = "linux")]
mod linux {
    use std::time::{Duration, Instant};

    use overseer_sound::jack::Jack;
    use overseer_sound::pipewire::PipeWire;
    use overseer_sound::{
        Address, BitUse, Block, Error, Event, InputRequest, InputStream, PathState, SoundSystem,
        System,
    };

    use super::USAGE;

    pub fn run(args: &[&str]) -> Result<(), String> {
        let number = |text: &str| text.parse::<u32>().map_err(|_| USAGE.to_owned());
        let (device, rate_hz, seconds) = match args {
            [] => {
                show_devices(System::PipeWire);
                show_devices(System::Jack);
                return Ok(());
            }
            [device] if !device.starts_with('-') => (device, 192_000, 10),
            [device, rate] => (device, number(rate)?, 10),
            [device, rate, seconds] => (device, number(rate)?, number(seconds)?),
            _ => return Err(USAGE.to_owned()),
        };
        let address = if device.starts_with("audio:") {
            device.parse().map_err(|error: Error| error.to_string())?
        } else {
            Address {
                system: System::PipeWire,
                device: (*device).to_owned(),
            }
        };
        let request = InputRequest {
            device: address.device,
            rate_hz,
            channels: 1,
            encoding: None,
        };
        let stream = open_system(address.system)
            .and_then(|system| system.open_input(&request))
            .map_err(|error| error.to_string())?;
        test(stream, Duration::from_secs(u64::from(seconds)))
    }

    fn open_system(system: System) -> Result<Box<dyn SoundSystem>, Error> {
        match system {
            System::PipeWire => Ok(Box::new(PipeWire::new()?)),
            System::Jack => Ok(Box::new(Jack::new()?)),
            system => Err(Error::SystemNotAvailable {
                system,
                reason: "this program does not have it".to_owned(),
            }),
        }
    }

    /// Shows the devices of one system, or the reason why there are none.
    fn show_devices(system: System) {
        println!("{system}:");
        let devices = match open_system(system).and_then(|system| system.devices()) {
            Ok(devices) => devices,
            Err(error) => {
                println!("  {error}\n");
                return;
            }
        };
        if devices.is_empty() {
            println!("  No input devices");
        }
        for device in devices {
            println!("  {}", device.description);
            println!("    Address:  {}", device.address());
            println!("    Channels: {}", device.channels);
            println!("    Rates:    {:?} Hz", device.rates_hz);
        }
        println!();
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
}
