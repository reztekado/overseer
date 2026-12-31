// SPDX-License-Identifier: AGPL-3.0-only

//! ASIO, the direct drivers of sound cards for music programs on Windows.
//!
//! A device is one driver, and it gives all its inputs. overseer selects the
//! rate, and the driver selects the sample format. A program can use only one
//! ASIO driver at a time.
//!
//! ASIO is a registered trademark of Steinberg Media Technologies GmbH.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use overseer_asio_sys::{self as api, Driver, Format, Request};

use crate::queue::{Reader, Writer, queue};
use crate::stream::OpenDevice;
use crate::{
    Actual, Device, Encoding, End, Error, InputRequest, InputStream, Layout, PathState,
    SoundSystem, System,
};

/// The time between two looks at the requests of the driver. The samples do not
/// wait for it.
const LOOK_INTERVAL: Duration = Duration::from_millis(10);
/// The rates that overseer asks a driver for.
const USUAL_RATES_HZ: [u32; 8] = [
    32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 384_000,
];
/// The error number of ASIO if the driver has no clock.
const NO_CLOCK: i32 = -995;

/// The ASIO sound system.
#[derive(Clone, Copy, Debug, Default)]
pub struct Asio;

impl SoundSystem for Asio {
    fn system(&self) -> System {
        System::Asio
    }

    /// This opens each driver for a short time. A driver that does not open has
    /// zero channels, and its description contains the reason.
    fn devices(&self) -> Result<Vec<Device>, Error> {
        // A driver needs a thread that no other part of the program uses.
        let thread = start_thread(|| api::drivers().iter().map(|name| describe(name)).collect())?;
        thread
            .join()
            .map_err(|_| not_available("the thread of the driver stopped"))
    }

    fn open_input(&self, request: &InputRequest) -> Result<InputStream, Error> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = start_thread({
            let stop = Arc::clone(&stop);
            let request = request.clone();
            move || match open(&request) {
                Ok((stream, actual, reader)) => {
                    if sender.send(Ok((actual, reader))).is_ok() {
                        record(stream, &request, actual, &stop);
                    }
                }
                Err(error) => {
                    // The other side waits for this message.
                    let _ = sender.send(Err(error));
                }
            }
        })?;
        let open = Open {
            stop,
            thread: Some(thread),
        };
        let (actual, reader) = receiver
            .recv()
            .map_err(|_| not_available("the thread of the driver stopped"))??;
        Ok(InputStream::new(actual, reader, Box::new(open)))
    }
}

fn start_thread<T: Send + 'static>(
    function: impl FnOnce() -> T + Send + 'static,
) -> Result<JoinHandle<T>, Error> {
    std::thread::Builder::new()
        .name("overseer-asio".to_owned())
        .spawn(function)
        .map_err(not_available)
}

fn not_available(reason: impl ToString) -> Error {
    Error::SystemNotAvailable {
        system: System::Asio,
        reason: reason.to_string(),
    }
}

fn failed(device: &str, error: api::Error) -> Error {
    match error {
        api::Error::Failed(reason) => not_available(reason),
        api::Error::NoDriver => Error::DeviceNotFound(device.to_owned()),
        api::Error::Busy => not_available("this program already uses an ASIO driver"),
    }
}

fn describe(name: &str) -> Device {
    let mut device = Device {
        system: System::Asio,
        name: name.to_owned(),
        full_name: name.to_owned(),
        description: name.to_owned(),
        channels: 0,
        rates_hz: Vec::new(),
        encodings: Vec::new(),
    };
    match Driver::open(name) {
        Ok(driver) => {
            device.channels = channels(&driver);
            device.rates_hz = rates(&driver);
            device.encodings = driver
                .format()
                .map(|format| layout(format).encoding())
                .into_iter()
                .collect();
        }
        Err(error) => device.description += &format!(" ({})", failed(name, error)),
    }
    device
}

fn channels(driver: &Driver) -> u16 {
    u16::try_from(driver.inputs()).unwrap_or(u16::MAX)
}

fn rates(driver: &Driver) -> Vec<u32> {
    let mut rates = USUAL_RATES_HZ.to_vec();
    rates.retain(|rate_hz| driver.has_rate(*rate_hz));
    rates
}

fn layout(format: Format) -> Layout {
    match format {
        Format::Int16 => Layout::I16,
        Format::Int24 => Layout::I24,
        Format::Int32 => Layout::I32,
        Format::Float32 => Layout::F32,
        Format::Int24In32 => Layout::I24Low,
    }
}

fn open(request: &InputRequest) -> Result<(api::Stream<Stream>, Actual, Reader), Error> {
    let driver = Driver::open(&request.device).map_err(|error| failed(&request.device, error))?;
    let channels = channels(&driver);
    if channels == 0 || request.channels > channels {
        return Err(Error::Channels {
            requested: request.channels,
            available: channels,
        });
    }
    let layout = driver
        .format()
        .map(layout)
        .ok_or_else(|| not_available("overseer cannot read the sample format of the driver"))?;
    if let Some(requested) = request.encoding
        && requested != layout.encoding()
    {
        return Err(Error::Encoding {
            requested,
            available: vec![layout.encoding()],
        });
    }
    if !driver.has_rate(request.rate_hz) {
        return Err(Error::Rate {
            requested: request.rate_hz,
            available: rates(&driver),
        });
    }
    let (writer, reader) = queue(layout, channels, request.rate_hz)?;
    let actual = Actual {
        system: System::Asio,
        rate_hz: request.rate_hz,
        channels,
        encoding: layout.encoding(),
        // Many drivers put 24 bits in 32 bits, and ASIO does not tell it.
        device_bits: match layout.encoding() {
            Encoding::I32 => None,
            encoding => encoding.integer_bits(),
        },
        path: PathState::Direct,
    };
    let stream = driver
        .start(request.rate_hz, Stream { writer, next: None })
        .map_err(|(error, _)| failed(&request.device, error))?;
    Ok((stream, actual, reader))
}

/// Does the requests of the driver, until the driver or overseer stops.
fn record(
    mut stream: api::Stream<Stream>,
    request: &InputRequest,
    actual: Actual,
    stop: &AtomicBool,
) {
    while !stop.load(Relaxed) {
        match stream.poll() {
            None => std::thread::sleep(LOOK_INTERVAL),
            Some(Request::Rate(rate_hz)) => {
                stream.stop().writer.end(if rate_hz > 0.0 {
                    // The number is positive and small, so nothing is lost.
                    End::RateChanged(rate_hz.round() as u32)
                } else {
                    End::Failed(NO_CLOCK)
                });
                return;
            }
            Some(Request::Reset) => match restart(stream.stop(), request, actual) {
                Some(started) => stream = started,
                None => return,
            },
        }
    }
}

/// Opens the driver again with the same settings, and records a gap.
fn restart(
    mut stream: Stream,
    request: &InputRequest,
    actual: Actual,
) -> Option<api::Stream<Stream>> {
    stream.writer.lost(None);
    stream.next = None;
    let driver = Driver::open(&request.device).ok().filter(|driver| {
        channels(driver) == actual.channels
            && driver.format().map(layout) == Some(stream.writer.layout())
    });
    let Some(driver) = driver else {
        stream.writer.end(End::Removed);
        return None;
    };
    match driver.start(request.rate_hz, stream) {
        Ok(stream) => Some(stream),
        Err((_, stream)) => {
            stream.writer.end(End::Removed);
            None
        }
    }
}

/// Keeps the thread of the driver, and stops it at the end.
struct Open {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl OpenDevice for Open {
    fn path(&self) -> PathState {
        PathState::Direct
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            // After a panic of the thread, the queue already gave the end.
            let _ = thread.join();
        }
    }
}

/// The writer of the queue, and the position that the next block must have.
struct Stream {
    writer: Writer,
    next: Option<u64>,
}

impl api::Handler for Stream {
    fn process(&mut self, block: &api::Block, bytes: &[u8]) {
        let position = block.position();
        // If the position jumps, the queue finds the number of lost frames.
        if block.lost() && (position.is_none() || position == self.next) {
            self.writer.lost(None);
        }
        let frames = bytes.len() / self.writer.frame_bytes();
        self.next = position.map(|position| position + frames as u64);
        self.writer.write(bytes, position, block.time_ns());
    }
}
