// SPDX-License-Identifier: AGPL-3.0-only

//! WASAPI, the sound system of Windows.
//!
//! In [`Mode::Exclusive`], overseer selects the rate and gets the samples of the
//! driver. No other program can use the device at the same time.
//!
//! In [`Mode::Shared`], the samples go through the mixer of Windows. It selects
//! the rate, and it can change the samples. overseer asks for no conversion, and
//! for no effects if the device permits it.
//!
//! overseer never changes the mode or the rate of the request.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use ::wasapi as api;
use api::WasapiError;

use crate::playback::{OpenOutput, Player, playback};
use crate::queue::{Reader, Writer, queue};
use crate::stream::OpenDevice;
use crate::{
    Actual, Device, Encoding, End, Error, InputRequest, InputStream, Layout, OutputRequest,
    OutputStream, PathState, SoundOutput, SoundSystem, System, find_device,
};

/// The memory of Windows for the samples, in units of 100 ns. If our thread is
/// late for a longer time, samples are lost.
const BUFFER_100NS: i64 = 2_000_000;
/// The same for listening.
const OUTPUT_BUFFER_100NS: i64 = 1_000_000;
/// The time between two looks at this memory. Some USB devices have problems if
/// Windows must wake our thread.
const LOOK_INTERVAL: Duration = Duration::from_millis(10);
/// Drivers for Intel HD Audio need a period with a multiple of this size.
const PERIOD_BYTES: u32 = 128;
/// The rates that overseer asks an exclusive device for.
const USUAL_RATES_HZ: [u32; 8] = [
    32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 384_000,
];
/// Windows gives this error if the privacy settings do not permit a recording.
const ACCESS_DENIED: i32 = 0x8007_0005_u32.cast_signed();

/// How overseer shares a device with other programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Only overseer uses the device, without the mixer of Windows.
    Exclusive,
    /// The device operates through the mixer of Windows.
    Shared,
}

/// The WASAPI sound system in one of its two modes.
#[derive(Clone, Copy, Debug)]
pub struct Wasapi {
    mode: Mode,
}

impl Wasapi {
    /// Selects the mode for all the devices that this value opens.
    pub fn new(mode: Mode) -> Self {
        Self { mode }
    }
}

impl SoundSystem for Wasapi {
    fn system(&self) -> System {
        System::Wasapi
    }

    fn devices(&self) -> Result<Vec<Device>, Error> {
        start_com()?;
        list_devices(api::Direction::Capture)?
            .into_iter()
            .map(|device| describe(&device, self.mode))
            .collect()
    }

    fn open_input(&self, request: &InputRequest) -> Result<InputStream, Error> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let mode = self.mode;
        let thread = std::thread::Builder::new()
            .name("overseer-wasapi".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                let request = request.clone();
                move || match Input::open(&request, mode) {
                    Ok((input, writer, actual, reader)) => {
                        if sender.send(Ok((actual, reader))).is_ok() {
                            input.record(writer, &stop);
                        }
                    }
                    Err(error) => {
                        // The other side waits for this message.
                        let _ = sender.send(Err(error));
                    }
                }
            })
            .map_err(not_available)?;
        let open = Open {
            stop,
            thread: Some(thread),
            path: match mode {
                Mode::Exclusive => PathState::Direct,
                Mode::Shared => PathState::SystemMixer,
            },
        };
        let (actual, reader) = receiver
            .recv()
            .map_err(|_| not_available("the thread of the device stopped"))??;
        Ok(InputStream::new(actual, reader, Box::new(open)))
    }
}

/// The output is always in shared mode, because listening must not stop the
/// sound of other programs.
impl SoundOutput for Wasapi {
    fn outputs(&self) -> Result<Vec<Device>, Error> {
        start_com()?;
        list_devices(api::Direction::Render)?
            .into_iter()
            .map(|device| describe(&device, Mode::Shared))
            .collect()
    }

    fn open_output(&self, request: &OutputRequest) -> Result<OutputStream, Error> {
        let (sender, player) = playback(request)?;
        let (result, receiver) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("overseer-output".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                let request = request.clone();
                move || match Output::open(&request) {
                    Ok(output) => {
                        if result.send(Ok(())).is_ok() {
                            output.play(player, &stop);
                        }
                    }
                    Err(error) => {
                        // The other side waits for this message.
                        let _ = result.send(Err(error));
                    }
                }
            })
            .map_err(not_available)?;
        let open = Open {
            stop,
            thread: Some(thread),
            path: PathState::SystemMixer,
        };
        receiver
            .recv()
            .map_err(|_| not_available("the thread of the device stopped"))??;
        Ok(OutputStream::new(System::Wasapi, sender, Box::new(open)))
    }
}

impl OpenOutput for Open {}

/// An open output in its own thread.
struct Output {
    client: api::AudioClient,
    render: api::AudioRenderClient,
    /// Reserved memory for one block.
    bytes: Vec<u8>,
    frame_bytes: usize,
}

impl Output {
    fn open(request: &OutputRequest) -> Result<Self, Error> {
        start_com()?;
        let name = request.device.as_deref().unwrap_or("");
        let error = |error| failed(name, error);
        let device = if request.device.is_some() {
            find(api::Direction::Render, name)?.0
        } else {
            api::DeviceEnumerator::new()
                .and_then(|list| list.get_default_device(api::Direction::Render))
                .map_err(error)?
        };
        let format = api::WaveFormat::new(
            32,
            32,
            api::SampleType::Float,
            request.rate_hz as usize,
            usize::from(request.channels),
            None,
        );
        let mode = api::StreamMode::PollingShared {
            // Windows converts the rate and the number of channels.
            autoconvert: true,
            buffer_duration_hns: OUTPUT_BUFFER_100NS,
        };
        let mut client = device.get_iaudioclient().map_err(error)?;
        client
            .initialize_client(&format, api::Direction::Render, mode, None)
            .map_err(error)?;
        let render = client.get_audiorenderclient().map_err(error)?;
        let frames = client.get_buffer_size().map_err(error)?;
        let frame_bytes = format.get_blockalign() as usize;
        Ok(Self {
            client,
            render,
            bytes: vec![0; frames as usize * frame_bytes],
            frame_bytes,
        })
    }

    /// Plays until overseer stops, or until the device has an error. The end of
    /// `player` tells it to the other side.
    fn play(mut self, mut player: Player, stop: &AtomicBool) {
        let mut started = false;
        while !stop.load(Relaxed) {
            if self.fill(&mut player).is_err() {
                return;
            }
            if !started && self.client.start_stream().is_err() {
                return;
            }
            started = true;
            std::thread::sleep(LOOK_INTERVAL);
        }
        // The device closes, so an error has no effect.
        let _ = self.client.stop_stream();
    }

    fn fill(&mut self, player: &mut Player) -> Result<(), WasapiError> {
        let frames = self.client.get_available_space_in_frames()? as usize;
        let size = (frames * self.frame_bytes).min(self.bytes.len());
        let bytes = &mut self.bytes[..size];
        player.fill(bytes);
        self.render.write_to_device(bytes, None)
    }
}

/// Starts the Windows functions for this thread. More than one call is correct.
fn start_com() -> Result<(), Error> {
    windows_core::init_mta().map_err(not_available)
}

fn list_devices(direction: api::Direction) -> Result<Vec<api::Device>, Error> {
    let devices = api::DeviceEnumerator::new()
        .and_then(|list| list.get_device_collection(direction))
        .map_err(|error| failed("", error))?;
    let devices: Result<Vec<_>, _> = devices.into_iter().collect();
    devices.map_err(|error| failed("", error))
}

/// Finds a device by its name or its longer name.
fn find(direction: api::Direction, name: &str) -> Result<(api::Device, Device), Error> {
    let list = list_devices(direction)?;
    let known: Vec<_> = list
        .iter()
        .map(without_formats)
        .collect::<Result<_, _>>()
        .map_err(|error| failed("", error))?;
    let found = find_device(&known, name)?;
    list.into_iter()
        .zip(&known)
        .find(|(_, known)| known.full_name == found.full_name)
        .map(|(device, known)| (device, known.clone()))
        .ok_or_else(|| Error::DeviceNotFound(name.to_owned()))
}

fn describe(device: &api::Device, mode: Mode) -> Result<Device, Error> {
    let error = |error| failed("", error);
    let mut result = without_formats(device).map_err(error)?;
    match mode {
        Mode::Shared => {
            if let Ok(mix) = mixer_format(device) {
                result.rates_hz.push(mix.get_samplespersec());
                result.encodings.extend(layout(&mix).map(Layout::encoding));
            }
        }
        Mode::Exclusive => {
            let Ok(mut probe) = api::CapabilityProbe::new(device) else {
                return Ok(result);
            };
            for rate_hz in USUAL_RATES_HZ {
                let formats = exclusive_formats(&mut probe, rate_hz, result.channels);
                if !formats.is_empty() {
                    result.rates_hz.push(rate_hz);
                }
                for (layout, _) in formats {
                    if !result.encodings.contains(&layout.encoding()) {
                        result.encodings.push(layout.encoding());
                    }
                }
            }
        }
    }
    Ok(result)
}

/// The names and the channels. The formats need much more time.
///
/// A defective device must not hide the others, so it has zero channels.
fn without_formats(device: &api::Device) -> Result<Device, WasapiError> {
    let name = device.get_friendlyname()?;
    Ok(Device {
        system: System::Wasapi,
        full_name: device.get_id()?,
        description: name.clone(),
        name,
        channels: mixer_format(device).map_or(0, |format| format.get_nchannels()),
        rates_hz: Vec::new(),
        encodings: Vec::new(),
    })
}

fn mixer_format(device: &api::Device) -> Result<api::WaveFormat, WasapiError> {
    device.get_iaudioclient()?.get_mixformat()
}

/// The formats that the driver has at this rate, with the best one first.
fn exclusive_formats(
    probe: &mut api::CapabilityProbe,
    rate_hz: u32,
    channels: u16,
) -> Vec<(Layout, api::WaveFormat)> {
    let mut formats: Vec<_> = probe
        .supported_formats(rate_hz as usize, usize::from(channels))
        .into_iter()
        .filter_map(|format| Some((layout(&format)?, format)))
        .collect();
    formats.sort_by_key(|(layout, _)| match layout.encoding() {
        Encoding::I32 => 0,
        Encoding::I24 => 1,
        Encoding::F32 => 2,
        Encoding::I16 => 3,
    });
    formats
}

fn layout(format: &api::WaveFormat) -> Option<Layout> {
    let sample_type = format.get_subformat().ok()?;
    let bits = (format.get_bitspersample(), format.get_validbitspersample());
    match (sample_type, bits) {
        (api::SampleType::Int, (16, 16)) => Some(Layout::I16),
        (api::SampleType::Int, (24, 24)) => Some(Layout::I24),
        // Windows puts the 24 bits in the high part.
        (api::SampleType::Int, (32, 24)) => Some(Layout::I24High),
        (api::SampleType::Int, (32, 32)) => Some(Layout::I32),
        (api::SampleType::Float, (32, 32)) => Some(Layout::F32),
        _ => None,
    }
}

fn not_available(reason: impl ToString) -> Error {
    Error::SystemNotAvailable {
        system: System::Wasapi,
        reason: reason.to_string(),
    }
}

fn code(error: &WasapiError) -> Option<api::HRESULT> {
    match error {
        WasapiError::Windows(error) => Some(error.code()),
        _ => None,
    }
}

/// Gives the errors of Windows a text that helps the user.
fn failed(device: &str, error: WasapiError) -> Error {
    match code(&error) {
        Some(api::AUDCLNT_E_DEVICE_IN_USE) => Error::DeviceBusy(device.to_owned()),
        Some(api::AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED) => not_available(
            "the settings of the device do not permit exclusive mode. In the sound settings \
             of Windows, open the properties of the device, then \"Advanced\", and select \
             \"Allow applications to take exclusive control of this device\"",
        ),
        Some(code) if code.0 == ACCESS_DENIED => not_available(
            "Windows does not permit the recording. In the privacy settings of Windows, \
             open \"Microphone\", and let desktop apps access it",
        ),
        _ => not_available(error),
    }
}

/// An open device in its own thread.
struct Input {
    client: api::AudioClient,
    capture: api::AudioCaptureClient,
    /// Finds the device again, to know why it stopped.
    id: String,
    mode: Mode,
    rate_hz: u32,
    /// Reserved memory for one block of Windows.
    bytes: Vec<u8>,
    frame_bytes: usize,
}

impl Input {
    fn open(request: &InputRequest, mode: Mode) -> Result<(Self, Writer, Actual, Reader), Error> {
        start_com()?;
        let (device, found) = &find(api::Direction::Capture, &request.device)?;
        if found.channels == 0 || request.channels > found.channels {
            return Err(Error::Channels {
                requested: request.channels,
                available: found.channels,
            });
        }
        let error = |error| failed(&request.device, error);
        let (layout, format) = match mode {
            Mode::Exclusive => exclusive_format(device, request, found.channels)?,
            Mode::Shared => shared_format(device, request)?,
        };
        let client = match mode {
            Mode::Exclusive => start_exclusive(device, &format),
            Mode::Shared => start_shared(device, &format),
        }
        .map_err(error)?;
        let capture = client.get_audiocaptureclient().map_err(error)?;
        let frames = client.get_buffer_size().map_err(error)?;
        let frame_bytes = format.get_blockalign() as usize;
        let (writer, reader) = queue(layout, found.channels, request.rate_hz)?;
        client.start_stream().map_err(error)?;
        let actual = Actual {
            system: System::Wasapi,
            rate_hz: request.rate_hz,
            channels: found.channels,
            encoding: layout.encoding(),
            device_bits: match mode {
                Mode::Exclusive => layout.encoding().integer_bits(),
                Mode::Shared => None,
            },
            path: match mode {
                Mode::Exclusive => PathState::Direct,
                Mode::Shared => PathState::SystemMixer,
            },
        };
        let input = Self {
            client,
            capture,
            id: found.full_name.clone(),
            mode,
            rate_hz: request.rate_hz,
            bytes: vec![0; frames as usize * frame_bytes],
            frame_bytes,
        };
        Ok((input, writer, actual, reader))
    }

    /// Gives all the samples to the queue, until the device or overseer stops.
    fn record(mut self, writer: Writer, stop: &AtomicBool) {
        let mut stream = Stream { writer, next: None };
        while !stop.load(Relaxed) {
            match self.capture.read_from_device(&mut self.bytes) {
                Ok((0, _)) => std::thread::sleep(LOOK_INTERVAL),
                Ok((frames, info)) => {
                    let bytes = &self.bytes[..frames as usize * self.frame_bytes];
                    stream.write(bytes, frames, &info);
                }
                // Windows has a larger block than it promised.
                Err(WasapiError::DataLengthTooShort { expected, .. }) => {
                    self.bytes.resize(expected * self.frame_bytes, 0);
                }
                Err(error) => {
                    stream.writer.end(self.reason(&error));
                    return;
                }
            }
        }
        // The device closes, so an error has no effect.
        let _ = self.client.stop_stream();
    }

    fn reason(&self, error: &WasapiError) -> End {
        let Some(code) = code(error) else {
            return End::Stopped;
        };
        if code != api::AUDCLNT_E_DEVICE_INVALIDATED {
            return End::Failed(code.0);
        }
        // Windows gives the same error for a removal and for a different rate.
        let rate_hz = api::DeviceEnumerator::new()
            .and_then(|list| list.get_device(&self.id))
            .and_then(|device| mixer_format(&device))
            .map(|format| format.get_samplespersec());
        match rate_hz {
            Ok(rate_hz) if self.mode == Mode::Shared && rate_hz != self.rate_hz => {
                End::RateChanged(rate_hz)
            }
            _ => End::Removed,
        }
    }
}

fn exclusive_format(
    device: &api::Device,
    request: &InputRequest,
    channels: u16,
) -> Result<(Layout, api::WaveFormat), Error> {
    let mut probe =
        api::CapabilityProbe::new(device).map_err(|error| failed(&request.device, error))?;
    let formats = exclusive_formats(&mut probe, request.rate_hz, channels);
    if formats.is_empty() {
        let mut available = USUAL_RATES_HZ.to_vec();
        available.retain(|rate| !exclusive_formats(&mut probe, *rate, channels).is_empty());
        return Err(Error::Rate {
            requested: request.rate_hz,
            available,
        });
    }
    let available: Vec<Encoding> = formats
        .iter()
        .map(|(layout, _)| layout.encoding())
        .collect();
    formats
        .into_iter()
        .find(|(layout, _)| {
            request
                .encoding
                .is_none_or(|wanted| wanted == layout.encoding())
        })
        .ok_or_else(|| Error::Encoding {
            requested: request.encoding.unwrap_or(Encoding::I24),
            available,
        })
}

/// The format of the Windows mixer. A different one needs a conversion.
fn shared_format(
    device: &api::Device,
    request: &InputRequest,
) -> Result<(Layout, api::WaveFormat), Error> {
    let format = mixer_format(device).map_err(|error| failed(&request.device, error))?;
    let rate_hz = format.get_samplespersec();
    if rate_hz != request.rate_hz {
        return Err(Error::Rate {
            requested: request.rate_hz,
            available: vec![rate_hz],
        });
    }
    let layout =
        layout(&format).ok_or_else(|| not_available("the format of the mixer is not known"))?;
    match request.encoding {
        Some(requested) if requested != layout.encoding() => Err(Error::Encoding {
            requested,
            available: vec![layout.encoding()],
        }),
        _ => Ok((layout, format)),
    }
}

fn start_exclusive(
    device: &api::Device,
    format: &api::WaveFormat,
) -> Result<api::AudioClient, WasapiError> {
    // After an error, Windows needs a new client.
    let start = |periods: Option<i64>| {
        let mut client = device.get_iaudioclient()?;
        let (usual, _) = client.get_device_period()?;
        let period_hns = client.calculate_aligned_period_near(usual, Some(PERIOD_BYTES), format)?;
        let mode = api::StreamMode::PollingExclusive {
            buffer_duration_hns: period_hns
                * periods.unwrap_or_else(|| (BUFFER_100NS / period_hns).max(4)),
            period_hns,
        };
        client.initialize_client(format, api::Direction::Capture, mode, None)?;
        Ok(client)
    };
    start(None).or_else(|error: WasapiError| match code(&error) {
        // The driver does not have so much memory.
        Some(
            api::AUDCLNT_E_BUFFER_SIZE_ERROR
            | api::AUDCLNT_E_BUFFER_TOO_LARGE
            | api::AUDCLNT_E_INVALID_SIZE
            | api::E_INVALIDARG,
        ) => start(Some(4)),
        _ => Err(error),
    })
}

fn start_shared(
    device: &api::Device,
    format: &api::WaveFormat,
) -> Result<api::AudioClient, WasapiError> {
    let start = |without_effects: bool| {
        let mut client = device.get_iaudioclient()?;
        if without_effects {
            let properties = api::AudioClientProperties::new().set_option(api::StreamOption::Raw);
            client.set_properties(properties)?;
        }
        let mode = api::StreamMode::PollingShared {
            autoconvert: false,
            buffer_duration_hns: BUFFER_100NS,
        };
        client.initialize_client(format, api::Direction::Capture, mode, None)?;
        Ok(client)
    };
    // Not each device permits a stream without effects. The path is "system
    // mixer" in the two cases.
    start(true).or_else(|_: WasapiError| start(false))
}

/// Keeps the thread of the device, and stops it at the end.
struct Open {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    path: PathState,
}

impl OpenDevice for Open {
    fn path(&self) -> PathState {
        self.path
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

impl Stream {
    fn write(&mut self, bytes: &[u8], frames: u32, info: &api::BufferInfo) {
        // Some drivers have no counter, and the position is then always zero.
        let position = (info.index != 0).then_some(info.index);
        let first = self.next.is_none();
        // At the start, Windows also reports a gap. It is not a loss.
        if info.flags.data_discontinuity && !first && (position.is_none() || position == self.next)
        {
            self.writer.lost(None);
        }
        self.next = Some(position.unwrap_or(0) + u64::from(frames));
        let time_ns = (!info.flags.timestamp_error).then(|| info.timestamp * 100);
        self.writer.write(bytes, position, time_ns);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Event, Loss, LossCause};

    #[test]
    fn knows_each_format() {
        let format = |stored, valid, sample_type| {
            layout(&api::WaveFormat::new(
                stored,
                valid,
                sample_type,
                48_000,
                2,
                None,
            ))
        };
        let int = api::SampleType::Int;
        assert_eq!(format(16, 16, int), Some(Layout::I16));
        assert_eq!(format(24, 24, int), Some(Layout::I24));
        assert_eq!(format(32, 24, int), Some(Layout::I24High));
        assert_eq!(format(32, 32, int), Some(Layout::I32));
        assert_eq!(format(32, 20, int), None);
        assert_eq!(format(32, 32, api::SampleType::Float), Some(Layout::F32));
    }

    fn events(blocks: &[(u64, bool)]) -> Vec<Event> {
        let (writer, mut reader) = queue(Layout::F32, 1, 48_000).unwrap();
        let mut stream = Stream { writer, next: None };
        for (index, gap) in blocks {
            let info = api::BufferInfo::new(u32::from(*gap), *index, 1);
            stream.write(&[0; 8], 2, &info);
        }
        stream.writer.end(End::Removed);
        let mut block = Block::default();
        let mut events = Vec::new();
        loop {
            match reader.read(&mut block, Duration::ZERO) {
                Event::Ended(_) => return events,
                event => events.push(event),
            }
        }
    }

    fn lost(first_frame: u64, frames: Option<u64>) -> Event {
        Event::Lost(Loss {
            first_frame,
            frames,
            cause: LossCause::Device,
        })
    }

    #[test]
    fn uses_the_position_and_the_flag() {
        // The first flag is usual. Then there is a jump with a flag, a flag with
        // no jump, and a jump with no flag.
        let blocks = [(10, true), (12, false), (19, true), (21, true), (24, false)];
        let expected = [
            Event::Samples,
            Event::Samples,
            lost(4, Some(5)),
            Event::Samples,
            lost(11, None),
            Event::Samples,
            lost(13, Some(1)),
            Event::Samples,
        ];
        assert_eq!(events(&blocks), expected);
    }

    #[test]
    fn a_driver_without_a_counter_has_only_the_flag() {
        let blocks = [(0, true), (0, false), (0, true)];
        let expected = [
            Event::Samples,
            Event::Samples,
            lost(4, None),
            Event::Samples,
        ];
        assert_eq!(events(&blocks), expected);
    }
}
