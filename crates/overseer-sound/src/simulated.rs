// SPDX-License-Identifier: AGPL-3.0-only

//! A sound system without a real device, for tests.
//!
//! Each device supplies samples with known values, refer to [`sample`]. It can
//! also have the faults of a real device: lost samples, a removal, a change of
//! the rate, or a different program that uses the device.
//!
//! The samples come as fast as the measurement reads them, so a test is short.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::queue::{Writer, queue};
use crate::{
    Actual, Device, Encoding, End, Error, InputRequest, InputStream, Layout, OpenDevice, PathState,
    SoundSystem, System, find_device,
};

/// A fault that occurs one time, immediately before a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The device loses this number of frames.
    Lose(u64),
    /// The user removes the device. It comes back with [`Simulated::connect`].
    Remove,
    /// The device changes to this rate in hertz, and the stream ends.
    ChangeRate(u32),
    /// The device stops with this error number.
    Fail(i32),
}

/// A simulated input device.
#[derive(Clone, Debug)]
pub struct SimulatedDevice {
    /// The usual name.
    pub name: String,
    /// The longer name that only this device has.
    pub full_name: String,
    /// The number of channels.
    pub channels: u16,
    /// The sample rates in hertz.
    pub rates_hz: Vec<u32>,
    /// The sample formats in the memory of the device.
    pub layouts: Vec<Layout>,
    /// The number of frames that the device gives at a time.
    pub block_frames: usize,
    /// The faults and the frames before which they occur, in sequence.
    pub faults: Vec<(u64, Fault)>,
    /// True if a different program uses the device.
    pub busy: bool,
    /// False if the device is not there.
    pub connected: bool,
}

impl SimulatedDevice {
    /// A device for stereo, with the usual rates and formats and no faults.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            full_name: format!("{name} (simulated)"),
            channels: 2,
            rates_hz: vec![44_100, 48_000, 88_200, 96_000, 176_400, 192_000],
            layouts: vec![Layout::I16, Layout::I24],
            block_frames: 256,
            faults: Vec::new(),
            busy: false,
            connected: true,
        }
    }

    fn describe(&self) -> Device {
        Device {
            system: System::Simulated,
            name: self.name.clone(),
            full_name: self.full_name.clone(),
            description: self.full_name.clone(),
            channels: self.channels,
            rates_hz: self.rates_hz.clone(),
            encodings: self
                .layouts
                .iter()
                .map(|layout| layout.encoding())
                .collect(),
        }
    }
}

/// The simulated sound system.
#[derive(Clone, Debug, Default)]
pub struct Simulated {
    devices: Arc<Mutex<Vec<SimulatedDevice>>>,
}

impl Simulated {
    /// A system with these devices.
    pub fn new(devices: Vec<SimulatedDevice>) -> Self {
        Self {
            devices: Arc::new(Mutex::new(devices)),
        }
    }

    /// Connects a device again, with new properties. The longer name shows which
    /// device it is. If it is not known, it is a new device.
    pub fn connect(&self, device: SimulatedDevice) {
        let mut devices = lock(&self.devices);
        match find(&mut devices, &device.full_name) {
            Some(old) => *old = device,
            None => devices.push(device),
        }
    }
}

impl SoundSystem for Simulated {
    fn system(&self) -> System {
        System::Simulated
    }

    fn devices(&self) -> Result<Vec<Device>, Error> {
        Ok(lock(&self.devices)
            .iter()
            .filter(|device| device.connected)
            .map(SimulatedDevice::describe)
            .collect())
    }

    fn open_input(&self, request: &InputRequest) -> Result<InputStream, Error> {
        let full_name = find_device(&self.devices()?, &request.device)?
            .full_name
            .clone();
        let device = find(&mut lock(&self.devices), &full_name)
            .ok_or_else(|| Error::DeviceNotFound(request.device.clone()))?
            .clone();
        if device.busy {
            return Err(Error::DeviceBusy(device.name));
        }
        if !device.rates_hz.contains(&request.rate_hz) {
            return Err(Error::Rate {
                requested: request.rate_hz,
                available: device.rates_hz,
            });
        }
        if request.channels > device.channels {
            return Err(Error::Channels {
                requested: request.channels,
                available: device.channels,
            });
        }
        let layout = select_layout(&device.layouts, request.encoding)?;

        let (writer, reader) = queue(layout, device.channels, request.rate_hz)?;
        let actual = Actual {
            system: System::Simulated,
            rate_hz: request.rate_hz,
            channels: device.channels,
            encoding: layout.encoding(),
            device_bits: Some(layout.encoding().resolution_bits()),
            path: PathState::Direct,
        };
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::spawn({
            let stop = Arc::clone(&stop);
            let devices = Arc::clone(&self.devices);
            move || supply(&device, layout, writer, &stop, &devices)
        });
        let guard = Running {
            stop,
            thread: Some(thread),
        };
        Ok(InputStream::new(actual, reader, Box::new(guard)))
    }
}

/// The word of the sample at this position. It looks random, and it is different
/// for each frame and channel, so that a test finds each incorrect sample.
pub fn sample(encoding: Encoding, frame: u64, channel: u16) -> u32 {
    // The mixing function of SplitMix64.
    let mut value = (frame << 16 | u64::from(channel)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let random = ((value ^ (value >> 31)) as u32).cast_signed();
    match encoding {
        Encoding::I16 => (random >> 16).cast_unsigned(),
        Encoding::I24 => (random >> 8).cast_unsigned(),
        Encoding::I32 => random.cast_unsigned(),
        Encoding::F32 => ((random >> 8) as f32 / 8_388_608.0).to_bits(),
    }
}

fn select_layout(layouts: &[Layout], encoding: Option<Encoding>) -> Result<Layout, Error> {
    let layout = match encoding {
        Some(encoding) => layouts.iter().find(|layout| layout.encoding() == encoding),
        None => layouts
            .iter()
            .max_by_key(|layout| layout.encoding().resolution_bits()),
    };
    layout.copied().ok_or_else(|| Error::Encoding {
        requested: encoding.unwrap_or(Encoding::I24),
        available: layouts.iter().map(|layout| layout.encoding()).collect(),
    })
}

/// The opposite of the conversion in the library. The byte without a meaning
/// is not zero, because a real driver can also put a value there.
fn put(layout: Layout, word: u32, bytes: &mut Vec<u8>) {
    let [a, b, c, d] = word.to_le_bytes();
    match layout {
        Layout::I16 => bytes.extend([a, b]),
        Layout::I24 => bytes.extend([a, b, c]),
        Layout::I24Low => bytes.extend([a, b, c, 0x5a]),
        Layout::I24High => bytes.extend([0x5a, a, b, c]),
        Layout::I32 | Layout::F32 => bytes.extend([a, b, c, d]),
    }
}

/// The work of the simulated device, in its own thread.
fn supply(
    device: &SimulatedDevice,
    layout: Layout,
    mut writer: Writer,
    stop: &AtomicBool,
    devices: &Mutex<Vec<SimulatedDevice>>,
) {
    let mut faults = device.faults.iter().copied().peekable();
    let mut bytes = Vec::new();
    let mut position = 0;
    loop {
        while let Some((_, fault)) = faults.next_if(|(frame, _)| *frame <= position) {
            match fault {
                Fault::Lose(frames) => position += frames,
                Fault::Remove => {
                    if let Some(device) = find(&mut lock(devices), &device.full_name) {
                        device.connected = false;
                    }
                    return writer.end(End::Removed);
                }
                Fault::ChangeRate(rate_hz) => return writer.end(End::RateChanged(rate_hz)),
                Fault::Fail(number) => return writer.end(End::Failed(number)),
            }
        }
        let mut end = position + device.block_frames.max(1) as u64;
        if let Some((frame, _)) = faults.peek() {
            end = end.min(*frame);
        }
        bytes.clear();
        for frame in position..end {
            for channel in 0..device.channels {
                put(
                    layout,
                    sample(layout.encoding(), frame, channel),
                    &mut bytes,
                );
            }
        }
        while !writer.has_room((end - position) as usize) {
            if stop.load(Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if stop.load(Relaxed) {
            return;
        }
        writer.write(&bytes, Some(position), None);
        position = end;
    }
}

/// Stops the thread of the device when the stream closes.
struct Running {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl OpenDevice for Running {
    fn path(&self) -> PathState {
        PathState::Direct
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            // An error here is a panic in the thread, which already gave its
            // message. The reader sees it as the end of the stream.
            let _ = thread.join();
        }
    }
}

fn find<'a>(
    devices: &'a mut [SimulatedDevice],
    full_name: &str,
) -> Option<&'a mut SimulatedDevice> {
    devices
        .iter_mut()
        .find(|device| device.full_name == full_name)
}

fn lock(devices: &Mutex<Vec<SimulatedDevice>>) -> MutexGuard<'_, Vec<SimulatedDevice>> {
    devices.lock().unwrap_or_else(PoisonError::into_inner)
}
