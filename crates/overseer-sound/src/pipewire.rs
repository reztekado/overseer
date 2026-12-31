// SPDX-License-Identifier: AGPL-3.0-only

//! PipeWire, the sound system of Fedora.
//!
//! PipeWire always gives 32-bit floating point samples. These are exact for a
//! device with up to 24 bits.
//!
//! PipeWire can change the rate or the level of the samples. Thus this module
//! asks for the exact rate and makes sure of these conditions, also during the
//! measurement:
//!
//! - The device and the graph of PipeWire have the rate of the request.
//! - The device is the clock of the graph, so PipeWire does not adapt its rate.
//! - The software volumes are 100 %.
//! - No other source is connected to our stream.

use std::time::{Duration, Instant};

use overseer_pipewire_sys as sys;

use crate::playback::{OpenOutput, Player, playback};
use crate::queue::{Writer, queue};
use crate::stream::OpenDevice;
use crate::{
    Actual, Device, Encoding, End, Error, InputRequest, InputStream, Layout, OutputRequest,
    OutputStream, PathState, SoundOutput, SoundSystem, System, find_device,
};

/// The longest time that PipeWire can use to start a device.
const START_TIME: Duration = Duration::from_secs(5);
/// The time between two looks at the state during the start.
const LOOK_INTERVAL: Duration = Duration::from_millis(20);
/// PipeWire tells only the limits of the rates. We show the usual rates between
/// them.
const USUAL_RATES_HZ: [u32; 8] = [
    32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 384_000,
];

/// The PipeWire sound system.
#[derive(Clone, Copy, Debug)]
pub struct PipeWire {
    library: sys::Library,
}

impl PipeWire {
    /// Opens the PipeWire library of the computer.
    pub fn new() -> Result<Self, Error> {
        let library = sys::Library::load().map_err(not_available)?;
        Ok(Self { library })
    }
}

impl SoundSystem for PipeWire {
    fn system(&self) -> System {
        System::PipeWire
    }

    fn devices(&self) -> Result<Vec<Device>, Error> {
        let devices = self.library.devices().map_err(not_available)?;
        Ok(devices.into_iter().map(describe).collect())
    }

    fn open_input(&self, request: &InputRequest) -> Result<InputStream, Error> {
        let encoding = request.encoding.unwrap_or(Encoding::F32);
        if encoding != Encoding::F32 {
            return Err(Error::Encoding {
                requested: encoding,
                available: vec![Encoding::F32],
            });
        }
        let devices = self.devices()?;
        let device = find_device(&devices, &request.device)?;
        if device.channels == 0 || request.channels > device.channels {
            return Err(Error::Channels {
                requested: request.channels,
                available: device.channels,
            });
        }

        let (writer, reader) = queue(Layout::F32, device.channels, request.rate_hz)?;
        let handler = Handler {
            writer: Some(writer),
            xrun: None,
        };
        let stream = self
            .library
            .open(
                &device.name,
                request.rate_hz,
                u32::from(device.channels),
                Box::new(handler),
            )
            .map_err(|error| match error {
                sys::Error::NoDevice => Error::DeviceNotFound(request.device.clone()),
                // The device changed after the list was made.
                sys::Error::Channels => not_available(sys::Error::NotAvailable(
                    "the number of channels of the device changed".to_owned(),
                )),
                error => not_available(error),
            })?;
        let status = wait_for_start(&stream, request.rate_hz)?;
        let open = Open {
            stream,
            rate_hz: request.rate_hz,
        };
        let actual = Actual {
            system: System::PipeWire,
            rate_hz: request.rate_hz,
            channels: device.channels,
            encoding: Encoding::F32,
            device_bits: (status.device_bits != 0).then_some(status.device_bits),
            path: open.path(),
        };
        open.stream.start();
        Ok(InputStream::new(actual, reader, Box::new(open)))
    }
}

impl SoundOutput for PipeWire {
    fn outputs(&self) -> Result<Vec<Device>, Error> {
        let devices = self.library.outputs().map_err(not_available)?;
        Ok(devices.into_iter().map(describe).collect())
    }

    /// If the user removes the device, PipeWire selects a different one.
    fn open_output(&self, request: &OutputRequest) -> Result<OutputStream, Error> {
        let (sender, player) = playback(request)?;
        let device = match &request.device {
            Some(name) => Some(find_device(&self.outputs()?, name)?.name.clone()),
            None => None,
        };
        let player = self
            .library
            .play(
                device.as_deref(),
                request.rate_hz,
                u32::from(request.channels),
                player,
            )
            .map_err(not_available)?;
        Ok(OutputStream::new(
            System::PipeWire,
            sender,
            Box::new(player),
        ))
    }
}

impl sys::Source for Player {
    fn fill(&mut self, bytes: &mut [u8]) {
        Player::fill(self, bytes);
    }
}

impl OpenOutput for sys::Player<Player> {
    fn is_ended(&self) -> bool {
        sys::Player::is_ended(self)
    }
}

/// Waits until the stream operates and PipeWire told all its values.
///
/// The change of the rate takes some time, so an incorrect rate is an error only
/// at the end of the time.
fn wait_for_start(stream: &sys::Stream, rate_hz: u32) -> Result<sys::Status, Error> {
    let start = Instant::now();
    loop {
        let status = stream.status();
        let rates = [status.graph_rate_hz, status.device_rate_hz];
        let known = status.device_volume != 0 && status.stream_volume != 0;
        if status.streaming == 1 && rates == [rate_hz; 2] && known {
            return Ok(status);
        }
        if start.elapsed() > START_TIME {
            if status.streaming == 0 || status.graph_rate_hz == 0 {
                return Err(not_available(sys::Error::NotAvailable(
                    "the device did not start".to_owned(),
                )));
            }
            if let Some(rate) = rates.into_iter().find(|rate| ![0, rate_hz].contains(rate)) {
                return Err(Error::Rate {
                    requested: rate_hz,
                    available: vec![rate],
                });
            }
            // Something is not known, so the path is not "checked".
            return Ok(status);
        }
        std::thread::sleep(LOOK_INTERVAL);
    }
}

/// The path for this state of PipeWire.
fn path(status: &sys::Status, rate_hz: u32) -> PathState {
    let unchanged = status.graph_rate_hz == rate_hz
        && status.device_rate_hz == rate_hz
        && status.device_bits != 0
        && status.device_volume == 1
        && status.stream_volume == 1
        && status.clock_of_device == 1
        && status.other_source == 0;
    if unchanged {
        PathState::Checked
    } else {
        PathState::SystemMixer
    }
}

fn describe(device: sys::Device) -> Device {
    let rates = device.rate_min_hz..=device.rate_max_hz;
    Device {
        system: System::PipeWire,
        full_name: device.name.clone(),
        name: device.name,
        description: device.description,
        channels: u16::try_from(device.channels).unwrap_or(0),
        rates_hz: USUAL_RATES_HZ
            .into_iter()
            .filter(|rate| rates.contains(rate))
            .collect(),
        encodings: vec![Encoding::F32],
    }
}

fn not_available(error: sys::Error) -> Error {
    let reason = match error {
        sys::Error::NotAvailable(reason) => reason,
        sys::Error::NoDevice => "the device is not there".to_owned(),
        sys::Error::Channels => "the number of channels is different".to_owned(),
    };
    Error::SystemNotAvailable {
        system: System::PipeWire,
        reason,
    }
}

struct Open {
    stream: sys::Stream,
    rate_hz: u32,
}

impl OpenDevice for Open {
    fn path(&self) -> PathState {
        path(&self.stream.status(), self.rate_hz)
    }
}

/// Writes the samples of PipeWire into the queue.
struct Handler {
    /// `None` after the end.
    writer: Option<Writer>,
    /// The counter of the lost frames at the last block.
    xrun: Option<u64>,
}

impl sys::Handler for Handler {
    fn process(&mut self, cycle: &sys::Cycle, bytes: &[u8]) {
        let Some(writer) = &mut self.writer else {
            return;
        };
        if self.xrun.is_some_and(|before| before != cycle.xrun) {
            // The device itself lost samples. PipeWire only estimates how many,
            // and it does not include them in the position.
            writer.lost(None);
        }
        self.xrun = Some(cycle.xrun);
        writer.write(bytes, Some(cycle.position), Some(cycle.time_ns));
    }

    fn end(&mut self, reason: sys::End) {
        if let Some(writer) = self.writer.take() {
            writer.end(match reason {
                sys::End::Removed => End::Removed,
                sys::End::Rate(rate_hz) => End::RateChanged(rate_hz),
                sys::End::Failed(number) => End::Failed(number),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use overseer_pipewire_sys::Handler as _;

    use super::*;
    use crate::{Block, Event, Loss, LossCause};

    #[test]
    fn each_condition_is_necessary_for_a_checked_path() {
        let good = sys::Status {
            streaming: 1,
            channels: 2,
            graph_rate_hz: 192_000,
            device_rate_hz: 192_000,
            device_bits: 24,
            device_volume: 1,
            stream_volume: 1,
            clock_of_device: 1,
            other_source: 0,
        };
        assert_eq!(path(&good, 192_000), PathState::Checked);
        assert_eq!(path(&good, 48_000), PathState::SystemMixer);
        let changes: [fn(&mut sys::Status); 9] = [
            |status| status.graph_rate_hz = 48_000,
            |status| status.device_rate_hz = 48_000,
            |status| status.device_rate_hz = 0,
            |status| status.device_bits = 0,
            |status| status.device_volume = 2,
            |status| status.device_volume = 0,
            |status| status.stream_volume = 2,
            |status| status.clock_of_device = 2,
            |status| status.other_source = 1,
        ];
        for change in changes {
            let mut status = good;
            change(&mut status);
            assert_eq!(path(&status, 192_000), PathState::SystemMixer);
        }
    }

    #[test]
    fn reports_a_loss_of_the_device_and_a_jump() {
        let (writer, mut reader) = queue(Layout::F32, 1, 48_000).unwrap();
        let mut handler = Handler {
            writer: Some(writer),
            xrun: None,
        };
        for (position, xrun) in [(100, 7), (102, 7), (104, 50), (109, 50)] {
            let cycle = sys::Cycle {
                position,
                time_ns: 1,
                xrun,
            };
            handler.process(&cycle, &[0; 8]);
        }
        handler.end(sys::End::Rate(44_100));
        let mut block = Block::default();
        let mut events = Vec::new();
        for _ in 0..7 {
            events.push(reader.read(&mut block, Duration::ZERO));
        }
        let lost = |first_frame, frames| {
            Event::Lost(Loss {
                first_frame,
                frames,
                cause: LossCause::Device,
            })
        };
        assert_eq!(
            events,
            [
                Event::Samples,
                Event::Samples,
                lost(4, None),
                Event::Samples,
                lost(6, Some(3)),
                Event::Samples,
                Event::Ended(End::RateChanged(44_100)),
            ]
        );
    }
}
