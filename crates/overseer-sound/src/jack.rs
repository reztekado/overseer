// SPDX-License-Identifier: AGPL-3.0-only

//! JACK, a sound server for music programs on Linux.
//!
//! JACK always gives 32-bit floating point samples, and it does not change them
//! between two programs. The server sets the rate, and overseer cannot change it.
//!
//! A device is one output port, for example `system:capture_1`, or all the output
//! ports of one JACK program, for example `system`. `system` is the sound card.
//!
//! PipeWire has a library that replaces the JACK library. It can change the rate
//! and the level, and JACK has no function that tells it. Thus the path is
//! [`PathState::SystemMixer`] with this library. It is also `SystemMixer` if the
//! samples come from a different program and not from the sound card.

use std::sync::Arc;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::time::{Duration, Instant};

use ::jack as api;

use crate::queue::{Writer, queue};
use crate::stream::OpenDevice;
use crate::{
    Actual, Device, Encoding, End, Error, InputRequest, InputStream, Layout, PathState,
    SoundSystem, System, find_device,
};

/// The name of overseer in the list of JACK programs.
const CLIENT_NAME: &str = "overseer";
/// The JACK program that contains the ports of the sound card.
const SOUND_CARD: &str = "system";
/// The type of the ports with audio. Other ports have MIDI data.
const AUDIO: &str = "32 bit float mono audio";
/// The longest time until JACK calls our function for the first time.
const START_TIME: Duration = Duration::from_secs(5);
/// The time between two looks at the state during the start.
const LOOK_INTERVAL: Duration = Duration::from_millis(5);
/// Larger blocks of JACK become more than one block in the queue.
const BLOCK_FRAMES: usize = 2048;
const SAMPLE_BYTES: usize = size_of::<f32>();

/// The JACK sound system.
#[derive(Clone, Copy, Debug)]
pub struct Jack {
    /// The library is the one of PipeWire, or it does not tell what it is.
    replaced: bool,
}

impl Jack {
    /// Opens the JACK library of the computer. The server can start later.
    pub fn new() -> Result<Self, Error> {
        // Without this, the library writes its messages between our own ones.
        api::set_logger(api::LoggerType::None);
        api::jack_sys::load_functions().map_err(not_available)?;
        let version = overseer_jack_sys::version();
        Ok(Self {
            replaced: version.is_none_or(|text| text.contains("PipeWire")),
        })
    }
}

impl SoundSystem for Jack {
    fn system(&self) -> System {
        System::Jack
    }

    fn devices(&self) -> Result<Vec<Device>, Error> {
        Ok(devices(&connect()?))
    }

    fn open_input(&self, request: &InputRequest) -> Result<InputStream, Error> {
        let encoding = request.encoding.unwrap_or(Encoding::F32);
        if encoding != Encoding::F32 {
            return Err(Error::Encoding {
                requested: encoding,
                available: vec![Encoding::F32],
            });
        }
        let client = connect()?;
        let devices = devices(&client);
        let device = find_device(&devices, &request.device)?;
        if request.channels > device.channels {
            return Err(Error::Channels {
                requested: request.channels,
                available: device.channels,
            });
        }
        same_rate(client.sample_rate(), request.rate_hz)?;

        let sources: Vec<String> = output_ports(&client)
            .into_iter()
            .filter(|port| *port == device.name || program(port) == device.name)
            .collect();
        let from_sound_card = sources.iter().all(|source| {
            let flags = client.port_by_name(source).map(|port| port.flags());
            program(source) == SOUND_CARD
                && matches!(flags, Some(Ok(flags)) if flags.contains(api::PortFlags::IS_PHYSICAL))
        });
        let ports = (1..=sources.len())
            .map(|number| client.register_port(&format!("in_{number}"), api::AudioIn::default()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(not_available)?;
        let connections: Vec<Connection> = ports
            .iter()
            .zip(sources)
            .map(|(port, source)| Connection {
                port: port.clone_unowned(),
                source,
            })
            .collect();

        let (writer, reader) = queue(Layout::F32, device.channels, request.rate_hz)?;
        let shared = Arc::new(Shared::default());
        let process = Process {
            stream: Some(Stream::new(writer)),
            rate_hz: request.rate_hz,
            interleaved: vec![0; BLOCK_FRAMES * SAMPLE_BYTES * ports.len()],
            ports,
            count_connections: !self.replaced,
            shared: Arc::clone(&shared),
        };
        let notifications = Notifications {
            connections: connections.iter().map(Connection::copy).collect(),
            shared: Arc::clone(&shared),
        };
        let client = client
            .activate_async(notifications, process)
            .map_err(not_available)?;
        for connection in &connections {
            let port = connection.port.name().map_err(not_available)?;
            client
                .as_client()
                .connect_ports_by_name(&connection.source, &port)
                .map_err(not_available)?;
        }
        let open = Open {
            _client: client,
            connections,
            direct: from_sound_card && !self.replaced,
        };
        // The interface of PipeWire knows the correct rate only now.
        same_rate(wait_for_rate(&shared)?, request.rate_hz)?;
        shared.started.store(true, Release);
        let actual = Actual {
            system: System::Jack,
            rate_hz: request.rate_hz,
            channels: device.channels,
            encoding: Encoding::F32,
            device_bits: None,
            path: open.path(),
        };
        Ok(InputStream::new(actual, reader, Box::new(open)))
    }
}

/// Connects to the server, but does not start one.
fn connect() -> Result<api::Client, Error> {
    match api::Client::new(CLIENT_NAME, api::ClientOptions::NO_START_SERVER) {
        Ok((client, _)) => Ok(client),
        Err(api::Error::ClientError(status))
            if status.contains(api::ClientStatus::SERVER_FAILED) =>
        {
            Err(not_available("no JACK server operates"))
        }
        Err(error) => Err(not_available(error)),
    }
}

fn same_rate(server: u32, requested: u32) -> Result<(), Error> {
    if server == requested {
        return Ok(());
    }
    Err(Error::Rate {
        requested,
        available: vec![server],
    })
}

fn wait_for_rate(shared: &Shared) -> Result<u32, Error> {
    let start = Instant::now();
    loop {
        let rate_hz = shared.rate_hz.load(Relaxed);
        if rate_hz != 0 {
            return Ok(rate_hz);
        }
        if start.elapsed() > START_TIME {
            return Err(not_available("the server did not start our connection"));
        }
        std::thread::sleep(LOOK_INTERVAL);
    }
}

fn not_available(reason: impl ToString) -> Error {
    Error::SystemNotAvailable {
        system: System::Jack,
        reason: reason.to_string(),
    }
}

fn output_ports(client: &api::Client) -> Vec<String> {
    client.ports(None, Some(AUDIO), api::PortFlags::IS_OUTPUT)
}

/// The name of the JACK program that a port belongs to.
fn program(port: &str) -> &str {
    port.split_once(':').map_or(port, |(program, _)| program)
}

/// Each program with its number of ports, and then each port.
fn devices(client: &api::Client) -> Vec<Device> {
    let ports = output_ports(client);
    let mut programs: Vec<(&str, u16)> = Vec::new();
    for name in ports.iter().map(|port| program(port)) {
        match programs.iter_mut().find(|(known, _)| *known == name) {
            Some((_, count)) => *count = count.saturating_add(1),
            None => programs.push((name, 1)),
        }
    }
    let rate_hz = client.sample_rate();
    let device = |name: &str, description, channels| Device {
        system: System::Jack,
        name: name.to_owned(),
        full_name: name.to_owned(),
        description,
        channels,
        rates_hz: vec![rate_hz],
        encodings: vec![Encoding::F32],
    };
    let all_ports = programs.iter().map(|(name, count)| {
        let description = if *name == SOUND_CARD {
            "The sound card of the JACK server, all inputs".to_owned()
        } else {
            format!("The JACK program {name}, all outputs")
        };
        device(name, description, *count)
    });
    let one_port = ports.iter().map(|port| {
        let aliases = client.port_by_name(port).map(|port| port.aliases());
        let alias = match aliases {
            Some(Ok(aliases)) => aliases.into_iter().next(),
            _ => None,
        };
        device(port, alias.unwrap_or_else(|| port.clone()), 1)
    });
    all_ports.chain(one_port).collect()
}

/// One of our ports, and the port that it must be connected to.
struct Connection {
    port: api::Port<api::Unowned>,
    source: String,
}

impl Connection {
    fn copy(&self) -> Self {
        Self {
            port: self.port.clone_unowned(),
            source: self.source.clone(),
        }
    }
}

/// The values that the threads of JACK and overseer share.
#[derive(Default)]
struct Shared {
    /// All the ports are connected, and the measurement can start.
    started: AtomicBool,
    /// The rate at the last call of our function, or 0 before the first call.
    rate_hz: AtomicU32,
    /// The number of messages about lost samples.
    losses: AtomicU32,
    /// A source is not connected any more.
    disconnected: AtomicBool,
}

/// Keeps the connection open. The first field closes first.
struct Open {
    _client: api::AsyncClient<Notifications, Process>,
    connections: Vec<Connection>,
    /// The samples come directly from the card through a JACK server.
    direct: bool,
}

impl OpenDevice for Open {
    fn path(&self) -> PathState {
        // JACK adds the samples of all the sources of a port.
        let other_source = self
            .connections
            .iter()
            .any(|connection| matches!(connection.port.connected_count(), Ok(count) if count > 1));
        if self.direct && !other_source {
            PathState::Direct
        } else {
            PathState::SystemMixer
        }
    }

    fn end(&self) -> Option<End> {
        // The crate sets this when the server stops.
        let stopped = self.connections.iter().any(|c| !c.port.is_valid());
        stopped.then_some(End::Stopped)
    }
}

/// Our functions for the messages of JACK. JACK does not call them in its audio
/// thread.
struct Notifications {
    connections: Vec<Connection>,
    shared: Arc<Shared>,
}

impl api::NotificationHandler for Notifications {
    fn xrun(&mut self, _: &api::Client) -> api::Control {
        self.shared.losses.fetch_add(1, Relaxed);
        api::Control::Continue
    }

    fn ports_connected(
        &mut self,
        _: &api::Client,
        _: api::PortId,
        _: api::PortId,
        connected: bool,
    ) {
        if connected || !self.shared.started.load(Acquire) {
            return;
        }
        let gone = self
            .connections
            .iter()
            .any(|c| matches!(c.port.is_connected_to(&c.source), Ok(false)));
        if gone {
            self.shared.disconnected.store(true, Relaxed);
        }
    }
}

/// Our function for the audio thread of JACK.
struct Process {
    /// `None` after the end.
    stream: Option<Stream>,
    ports: Vec<api::Port<api::AudioIn>>,
    rate_hz: u32,
    /// Reserved memory for the samples of all the ports.
    interleaved: Vec<u8>,
    /// Count the connections in the audio thread. A JACK server does this
    /// without a lock, but the library of PipeWire uses a lock.
    count_connections: bool,
    shared: Arc<Shared>,
}

impl Process {
    /// The reason to stop, if there is one.
    fn end(&self, rate_hz: u32) -> Option<End> {
        if rate_hz != self.rate_hz {
            return Some(End::RateChanged(rate_hz));
        }
        let no_source = |port: &api::Port<_>| matches!(port.connected_count(), Ok(0));
        let disconnected = self.shared.disconnected.load(Relaxed)
            || self.count_connections && self.ports.iter().any(no_source);
        disconnected.then_some(End::Removed)
    }
}

impl api::ProcessHandler for Process {
    fn process(&mut self, client: &api::Client, scope: &api::ProcessScope) -> api::Control {
        let rate_hz = client.sample_rate();
        self.shared.rate_hz.store(rate_hz, Relaxed);
        if self.stream.is_none() || !self.shared.started.load(Acquire) {
            return api::Control::Continue;
        }
        if let Some(end) = self.end(rate_hz) {
            if let Some(stream) = self.stream.take() {
                stream.writer.end(end);
            }
            return api::Control::Continue;
        }
        let Some(stream) = &mut self.stream else {
            return api::Control::Continue;
        };
        let position = stream.position(scope.last_frame_time());
        stream.compare_losses(self.shared.losses.load(Relaxed));
        let mut time_ns = scope
            .cycle_times()
            .ok()
            .map(|times| times.current_usecs * 1000);
        let frames = scope.n_frames() as usize;
        let frame_bytes = self.ports.len() * SAMPLE_BYTES;
        for start in (0..frames).step_by(BLOCK_FRAMES) {
            let count = BLOCK_FRAMES.min(frames - start);
            let bytes = &mut self.interleaved[..count * frame_bytes];
            for (channel, port) in self.ports.iter().enumerate() {
                let samples = port.as_slice(scope);
                if samples.len() != frames {
                    // The server stops at this moment.
                    return api::Control::Continue;
                }
                let places = bytes.as_chunks_mut::<SAMPLE_BYTES>().0;
                let places = places.iter_mut().skip(channel).step_by(self.ports.len());
                for (place, sample) in places.zip(&samples[start..start + count]) {
                    *place = sample.to_le_bytes();
                }
            }
            stream
                .writer
                .write(bytes, Some(position + start as u64), time_ns.take());
        }
        api::Control::Continue
    }
}

/// The writer of the queue, and the counters at the last call.
struct Stream {
    writer: Writer,
    /// The frame counter of JACK, and the same position with 64 bits.
    last: Option<(u32, u64)>,
    losses: Option<u32>,
}

impl Stream {
    fn new(writer: Writer) -> Self {
        Self {
            writer,
            last: None,
            losses: None,
        }
    }

    /// Converts the counter of JACK, which starts again after 2^32 frames.
    fn position(&mut self, counter: u32) -> u64 {
        // The first position is not zero, because the counter can also go back.
        let position = self.last.map_or(1 << 63, |(last, position)| {
            let step = counter.wrapping_sub(last).cast_signed();
            position.wrapping_add_signed(i64::from(step))
        });
        self.last = Some((counter, position));
        position
    }

    /// The counter of JACK does not include the samples that the card lost, and
    /// the message of JACK has no number.
    fn compare_losses(&mut self, losses: u32) {
        if self.losses.is_some_and(|before| before != losses) {
            self.writer.lost(None);
        }
        self.losses = Some(losses);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Event, Loss, LossCause};

    #[test]
    fn finds_the_program_of_a_port() {
        assert_eq!(program("system:capture_1"), "system");
        assert_eq!(program("a b:c:d"), "a b");
        assert_eq!(program("system"), "system");
    }

    #[test]
    fn follows_the_counter_and_reports_each_loss() {
        let (writer, mut reader) = queue(Layout::F32, 1, 48_000).unwrap();
        let mut stream = Stream::new(writer);
        // The counter starts again after 2^32. Then it jumps by 3 frames, JACK
        // tells a loss, and the counter goes back.
        let calls = [
            (u32::MAX - 3, 5),
            (u32::MAX - 1, 5),
            (0, 5),
            (5, 5),
            (7, 6),
            (1, 6),
        ];
        for (counter, losses) in calls {
            let position = stream.position(counter);
            stream.compare_losses(losses);
            stream.writer.write(&[0; 8], Some(position), None);
        }
        stream.writer.end(End::Removed);
        let lost = |first_frame, frames| {
            Event::Lost(Loss {
                first_frame,
                frames,
                cause: LossCause::Device,
            })
        };
        let expected = [
            Event::Samples,
            Event::Samples,
            Event::Samples,
            lost(6, Some(3)),
            Event::Samples,
            lost(11, None),
            Event::Samples,
            lost(13, None),
            Event::Samples,
            Event::Ended(End::Removed),
        ];
        let mut block = Block::default();
        for event in expected {
            assert_eq!(reader.read(&mut block, Duration::ZERO), event);
        }
    }
}
