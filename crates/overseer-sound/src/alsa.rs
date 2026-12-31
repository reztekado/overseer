// SPDX-License-Identifier: AGPL-3.0-only

//! ALSA, the sound drivers of Linux, for recording only.
//!
//! It is for a computer without a sound server. overseer uses only the direct
//! device `hw:` of a card, so nothing converts the samples. No other program can
//! use the device at the same time.
//!
//! The name of a device is the name of the card and the number of the device,
//! for example `CODEC,0`.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use overseer_alsa_sys::{self as api, Format, Library, Pcm};

use crate::queue::{Writer, queue};
use crate::stream::OpenDevice;
use crate::{
    Actual, Device, Encoding, End, Error, InputRequest, InputStream, Layout, PathState,
    SoundSystem, System, find_device,
};

/// The memory of the driver for the samples. If our thread is late for a longer
/// time, samples are lost.
const BUFFER_US: u32 = 200_000;
/// The time between two looks at this memory.
const LOOK_INTERVAL: Duration = Duration::from_millis(10);
/// Larger blocks become more than one block in the queue.
const BLOCK_FRAMES: usize = 2048;
/// The rates that overseer asks a device for.
const USUAL_RATES_HZ: [u32; 8] = [
    32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 384_000,
];

/// The ALSA sound system.
#[derive(Clone, Copy, Debug)]
pub struct Alsa {
    library: Library,
}

impl Alsa {
    /// Opens the ALSA library of the computer.
    pub fn new() -> Result<Self, Error> {
        let library = Library::load().map_err(not_available)?;
        Ok(Self { library })
    }

    /// The names of the devices. The other properties need an open device.
    fn names(self) -> Result<Vec<Device>, Error> {
        let devices = self.library.devices().map_err(not_available)?;
        let describe = |device: api::Device| {
            let name = format!("{},{}", device.card, device.number);
            Device {
                system: System::Alsa,
                full_name: name.clone(),
                name,
                description: format!("{}, device {}", device.card_name, device.number),
                channels: 0,
                rates_hz: Vec::new(),
                encodings: Vec::new(),
            }
        };
        Ok(devices.into_iter().map(describe).collect())
    }

    /// Opens a device with its ALSA name.
    fn open(self, name: &str, request: &InputRequest) -> Result<InputStream, Error> {
        let error = |error| failed(&request.device, &error);
        let mut pcm = self.library.open(name).map_err(error)?;
        if !pcm.has_rate(request.rate_hz).map_err(error)? {
            return Err(Error::Rate {
                requested: request.rate_hz,
                available: rates(&pcm).map_err(error)?,
            });
        }
        let channels = pcm.channels(Some(request.rate_hz)).map_err(error)?;
        let channels = u16::try_from(channels).unwrap_or(u16::MAX);
        if channels == 0 || request.channels > channels {
            return Err(Error::Channels {
                requested: request.channels,
                available: channels,
            });
        }
        let formats = formats(&pcm).map_err(error)?;
        let selected = formats.iter().find(|format| {
            let encoding = format.layout.encoding();
            request.encoding.is_none_or(|wanted| wanted == encoding)
        });
        let Some(&selected) = selected else {
            return Err(match request.encoding {
                Some(requested) => Error::Encoding {
                    requested,
                    available: encodings(&formats),
                },
                None => not_available("overseer does not know the sample format of the device"),
            });
        };

        let (writer, reader) = queue(selected.layout, channels, request.rate_hz)?;
        let frame_bytes = selected.layout.bytes() * usize::from(channels);
        let stop = Arc::new(AtomicBool::new(false));
        pcm.start(
            selected.format,
            request.rate_hz,
            u32::from(channels),
            BUFFER_US,
        )
        .map_err(error)?;
        let recorder = Recorder {
            card: pcm,
            writer,
            bytes: vec![0; BLOCK_FRAMES * frame_bytes],
            frame_bytes,
            rate_hz: request.rate_hz,
            start: Instant::now(),
        };
        let thread = std::thread::Builder::new()
            .name("overseer-alsa".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                move || recorder.record(&stop)
            })
            .map_err(not_available)?;
        let actual = Actual {
            system: System::Alsa,
            rate_hz: request.rate_hz,
            channels,
            encoding: selected.layout.encoding(),
            device_bits: selected.bits,
            path: PathState::Direct,
        };
        let open = Open {
            stop,
            thread: Some(thread),
        };
        Ok(InputStream::new(actual, reader, Box::new(open)))
    }
}

impl SoundSystem for Alsa {
    fn system(&self) -> System {
        System::Alsa
    }

    /// A device that a different program uses has zero channels and no rates.
    fn devices(&self) -> Result<Vec<Device>, Error> {
        let mut devices = self.names()?;
        for device in &mut devices {
            let Ok(pcm) = self.library.open(&hardware(&device.name)) else {
                device.description += " (not available now)";
                continue;
            };
            let channels = pcm.channels(None).unwrap_or(0);
            device.channels = u16::try_from(channels).unwrap_or(u16::MAX);
            device.rates_hz = rates(&pcm).unwrap_or_default();
            device.encodings = encodings(&formats(&pcm).unwrap_or_default());
        }
        Ok(devices)
    }

    fn open_input(&self, request: &InputRequest) -> Result<InputStream, Error> {
        // For a name that it does not know, ALSA writes messages to the
        // terminal. Thus overseer looks for the name first.
        let devices = self.names()?;
        let device = find_device(&devices, &request.device)?;
        self.open(&hardware(&device.name), request)
    }
}

/// The ALSA name without conversions.
fn hardware(name: &str) -> String {
    format!("hw:{name}")
}

fn not_available(reason: impl ToString) -> Error {
    Error::SystemNotAvailable {
        system: System::Alsa,
        reason: reason.to_string(),
    }
}

/// Gives the errors of ALSA a text that helps the user.
fn failed(device: &str, error: &api::Error) -> Error {
    match error.code {
        api::Error::BUSY => Error::DeviceBusy(device.to_owned()),
        api::Error::NOT_FOUND | api::Error::NO_DEVICE => Error::DeviceNotFound(device.to_owned()),
        api::Error::NO_PERMISSION => not_available(
            "this user does not have the permission to use the sound card. Without a desktop, \
             add the user to the group \"audio\"",
        ),
        _ => not_available(error),
    }
}

fn rates(pcm: &Pcm) -> Result<Vec<u32>, api::Error> {
    let mut rates = Vec::new();
    for rate_hz in USUAL_RATES_HZ {
        if pcm.has_rate(rate_hz)? {
            rates.push(rate_hz);
        }
    }
    Ok(rates)
}

/// A format of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DeviceFormat {
    format: Format,
    layout: Layout,
    /// The bits of the converter, if the driver tells them.
    bits: Option<u32>,
}

impl DeviceFormat {
    fn new(format: Format, bits: u32) -> Self {
        let layout = match (format, bits) {
            // Many cards have 24 bits, and the driver puts them in the high part.
            (Format::S32, 1..=24) => Layout::I24High,
            (Format::S32, _) => Layout::I32,
            (Format::S24In3, _) => Layout::I24,
            (Format::S24, _) => Layout::I24Low,
            (Format::Float, _) => Layout::F32,
            (Format::S16, _) => Layout::I16,
        };
        Self {
            format,
            layout,
            bits: (bits != 0 && format != Format::Float).then_some(bits),
        }
    }
}

/// The formats of the device, with the best one first.
fn formats(pcm: &Pcm) -> Result<Vec<DeviceFormat>, api::Error> {
    let mut formats = Vec::new();
    for format in [
        Format::S32,
        Format::S24In3,
        Format::S24,
        Format::Float,
        Format::S16,
    ] {
        if let Some(bits) = pcm.bits(format)? {
            formats.push(DeviceFormat::new(format, bits));
        }
    }
    Ok(formats)
}

fn encodings(formats: &[DeviceFormat]) -> Vec<Encoding> {
    let mut encodings = Vec::new();
    for format in formats {
        if !encodings.contains(&format.layout.encoding()) {
            encodings.push(format.layout.encoding());
        }
    }
    encodings
}

/// The functions of an open card. The tests have a card that loses samples.
trait Card {
    fn available(&mut self) -> Result<usize, api::Error>;
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, api::Error>;
    fn restart(&mut self) -> Result<(), api::Error>;
}

impl Card for Pcm {
    fn available(&mut self) -> Result<usize, api::Error> {
        self.available()
    }

    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, api::Error> {
        self.read(bytes)
    }

    fn restart(&mut self) -> Result<(), api::Error> {
        self.restart()
    }
}

/// Gives the samples of a card to the queue, in a thread of its own.
struct Recorder<C> {
    card: C,
    writer: Writer,
    /// Reserved memory for one block.
    bytes: Vec<u8>,
    frame_bytes: usize,
    rate_hz: u32,
    /// The zero of our times.
    start: Instant,
}

impl<C: Card> Recorder<C> {
    /// Continues until the device or overseer stops.
    fn record(mut self, stop: &AtomicBool) {
        while !stop.load(Relaxed) {
            if let Err(error) = self.copy().or_else(|error| self.repair(error)) {
                self.writer.end(match error.code {
                    api::Error::NO_DEVICE => End::Removed,
                    code => End::Failed(code),
                });
                return;
            }
            std::thread::sleep(LOOK_INTERVAL);
        }
    }

    /// Copies the samples that the driver has now.
    fn copy(&mut self) -> Result<(), api::Error> {
        let mut available = self.card.available()?;
        // The driver gives no time. The newest sample is from this moment.
        let age_ns = available as u64 * 1_000_000_000 / u64::from(self.rate_hz);
        let now_ns = u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        let mut time_ns = now_ns.checked_sub(age_ns);
        while available > 0 {
            let size = available.min(BLOCK_FRAMES) * self.frame_bytes;
            let frames = self.card.read(&mut self.bytes[..size])?;
            if frames == 0 {
                break;
            }
            let bytes = &self.bytes[..frames * self.frame_bytes];
            self.writer.write(bytes, None, time_ns.take());
            available -= frames.min(available);
        }
        Ok(())
    }

    /// Starts again after a loss. ALSA does not tell the number of lost samples.
    fn repair(&mut self, error: api::Error) -> Result<(), api::Error> {
        match error.code {
            api::Error::OVERRUN | api::Error::SUSPENDED => {
                self.writer.lost(None);
                self.card.restart()
            }
            _ => Err(error),
        }
    }
}

/// Keeps the thread of the device, and stops it at the end.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Event, Loss, LossCause};

    #[test]
    fn puts_the_bits_of_the_card_in_the_correct_layout() {
        let layout = |format, bits| {
            let format = DeviceFormat::new(format, bits);
            (format.layout, format.bits)
        };
        assert_eq!(layout(Format::S32, 32), (Layout::I32, Some(32)));
        assert_eq!(layout(Format::S32, 24), (Layout::I24High, Some(24)));
        assert_eq!(layout(Format::S32, 0), (Layout::I32, None));
        assert_eq!(layout(Format::S24, 24), (Layout::I24Low, Some(24)));
        assert_eq!(layout(Format::S24In3, 24), (Layout::I24, Some(24)));
        assert_eq!(layout(Format::S16, 16), (Layout::I16, Some(16)));
        assert_eq!(layout(Format::Float, 32), (Layout::F32, None));
    }

    /// Each step is the result of one look: a number of frames, or an error.
    struct Steps(std::vec::IntoIter<Result<usize, i32>>);

    impl Card for Steps {
        fn available(&mut self) -> Result<usize, api::Error> {
            let step = self.0.next().unwrap_or(Err(api::Error::NO_DEVICE));
            step.map_err(|code| api::Error {
                code,
                text: String::new(),
            })
        }

        fn read(&mut self, bytes: &mut [u8]) -> Result<usize, api::Error> {
            Ok(bytes.len() / 2)
        }

        fn restart(&mut self) -> Result<(), api::Error> {
            Ok(())
        }
    }

    fn events(steps: Vec<Result<usize, i32>>) -> Vec<Event> {
        let (writer, mut reader) = queue(Layout::I16, 1, 48_000).unwrap();
        let recorder = Recorder {
            card: Steps(steps.into_iter()),
            writer,
            bytes: vec![0; BLOCK_FRAMES * 2],
            frame_bytes: 2,
            rate_hz: 48_000,
            start: Instant::now(),
        };
        recorder.record(&AtomicBool::new(false));
        let mut block = Block::default();
        let mut events = Vec::new();
        loop {
            events.push(reader.read(&mut block, Duration::ZERO));
            if let Some(Event::Ended(_)) = events.last() {
                return events;
            }
        }
    }

    #[test]
    fn continues_after_a_loss_and_stops_after_a_removal() {
        let lost = |first_frame| {
            Event::Lost(Loss {
                first_frame,
                frames: None,
                cause: LossCause::Device,
            })
        };
        let steps = vec![
            Ok(5),
            Err(api::Error::OVERRUN),
            Ok(0),
            // This is more than one block.
            Ok(BLOCK_FRAMES + 1),
            Err(api::Error::SUSPENDED),
            Ok(1),
        ];
        let expected = [
            Event::Samples,
            lost(5),
            Event::Samples,
            Event::Samples,
            lost(5 + BLOCK_FRAMES as u64 + 1),
            Event::Samples,
            Event::Ended(End::Removed),
        ];
        assert_eq!(events(steps), expected);
        assert_eq!(events(vec![Err(-5)]), [Event::Ended(End::Failed(-5))]);
    }

    /// ALSA itself reads a file with known samples. `cargo xtask test-alsa`
    /// starts this test with the necessary settings.
    #[test]
    #[ignore = "needs the settings of cargo xtask test-alsa"]
    fn all_samples_are_identical() {
        const FRAMES: usize = 400_000;
        let folder = std::env::var("OVERSEER_TEST_ALSA").expect("use cargo xtask test-alsa");
        let alsa = Alsa::new().unwrap();
        println!("Devices: {:?}", alsa.devices());
        for layout in [Layout::I16, Layout::I24, Layout::I32, Layout::F32] {
            // The bytes are a random sequence. One bit is always zero, so that
            // each floating point sample is a number.
            let encoding = layout.encoding();
            let size = layout.bytes();
            let mut state = 1_u32;
            let bytes: Vec<u8> = (0..FRAMES * 2 * size)
                .map(|index| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let byte = (state >> 24) as u8;
                    if index % size == size - 1 {
                        byte & 0xBF
                    } else {
                        byte
                    }
                })
                .collect();
            std::fs::write(format!("{folder}/samples"), &bytes).unwrap();
            let mut expected = Vec::new();
            layout.decode(&bytes, |word| expected.push(word));

            for rate_hz in [48_000, 192_000] {
                let request = InputRequest {
                    device: "test".to_owned(),
                    rate_hz,
                    channels: 2,
                    encoding: Some(encoding),
                };
                let mut stream = alsa.open("overseer_test", &request).unwrap();
                assert_eq!(stream.actual().channels, 2);
                assert_eq!(stream.actual().encoding, encoding);
                let mut block = Block::default();
                let mut compared = 0;
                // This device is faster than real time, so gaps are possible.
                while (block.first_frame() as usize) < FRAMES / 2 {
                    match stream.read(&mut block, Duration::from_secs(5)) {
                        Event::Samples => {
                            let first = block.first_frame() as usize * 2;
                            let words = block.words();
                            assert_eq!(words, &expected[first..first + words.len()]);
                            compared += block.frames();
                        }
                        Event::Lost(loss) if loss.cause == LossCause::QueueFull => {}
                        event => panic!("{event:?}"),
                    }
                }
                println!("{encoding}, {rate_hz} Hz: {compared} frames are identical");
                assert!(compared > FRAMES / 4);
            }
        }
    }

    #[test]
    fn a_name_that_is_not_there_is_an_error() {
        // The library is not on each computer.
        let Ok(alsa) = Alsa::new() else { return };
        let request = InputRequest {
            device: "not there,0".to_owned(),
            rate_hz: 48_000,
            channels: 1,
            encoding: None,
        };
        let error = alsa.open_input(&request).unwrap_err();
        assert_eq!(error, Error::DeviceNotFound(request.device));
    }
}
