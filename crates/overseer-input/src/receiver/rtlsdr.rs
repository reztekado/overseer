// SPDX-License-Identifier: AGPL-3.0-only

//! The RTL-SDR dongles.

use std::mem;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rtlsdr_sys::{Device, Stop};

use super::clock::SampleClock;
use super::{BlockWriter, Description, End, Error, Gap, Receiver, Settings, Wanted};

/// The buffers of the USB transfers. Together they contain 0.8 s at 2.4 MS/s,
/// so a short pause of the computer causes no loss.
const BUFFERS: u32 = 30;

/// The receiver discards this time after each start, because the tuner and the
/// demodulator are not stable at first.
const WARM_UP: Duration = Duration::from_millis(500);

/// The frequencies that the tuners can receive, in Hz.
const RANGE: std::ops::RangeInclusive<f64> = 30e6..=1.7e9;

/// A dongle that is connected to the computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dongle {
    /// The name of this type of dongle.
    pub name: String,
    /// The serial number, or the reason why overseer cannot use the dongle.
    /// New dongles often have the same serial number.
    pub serial: Result<String, Error>,
    /// The USB port. Use it to select one of two dongles with the same serial
    /// number.
    pub connector: String,
}

/// An RTL-SDR dongle with an R820T, R820T2, R860 or R828D tuner, for example
/// the RTL-SDR Blog V3.
#[derive(Debug)]
pub struct RtlSdrReceiver {
    description: Description,
    /// The gain values in steps of 0.1 dB.
    gains: Vec<i32>,
    settings: Option<Settings>,
    log: Vec<String>,
    state: State,
}

#[derive(Debug)]
enum State {
    Idle(Device),
    Running {
        stop: Arc<AtomicBool>,
        thread: JoinHandle<Device>,
    },
    /// The thread of the receiver stopped with a panic.
    Failed,
}

impl RtlSdrReceiver {
    /// The queue must accept blocks of this size.
    pub const BLOCK_BYTES: usize = 131_072;

    /// The dongles that are connected now.
    #[must_use]
    pub fn list() -> Vec<Dongle> {
        rtlsdr_sys::list()
            .into_iter()
            .map(|dongle| Dongle {
                name: dongle.name,
                serial: dongle.serial.map_err(Error::from),
                connector: dongle.connector,
            })
            .collect()
    }

    /// The amplitude of the filter in the dongle, compared with the centre of the
    /// received range. `offset_hz` is the distance from the centre. The first
    /// stage of the FM receiver uses this to correct the slope of the filter.
    ///
    /// It is a function of all RTL-SDR dongles, so you can also use it for a
    /// recording. It does not include the filter in the tuner.
    #[must_use]
    pub fn filter_response(offset_hz: f64) -> f64 {
        rtlsdr_sys::filter_response(offset_hz)
    }

    /// Opens the dongle at a USB port from [`list`](Self::list).
    ///
    /// # Errors
    ///
    /// If there is no dongle at this port, or if overseer cannot use it.
    pub fn open(connector: &str) -> Result<Self, Error> {
        let dongle = rtlsdr_sys::list()
            .into_iter()
            .find(|dongle| dongle.connector == connector)
            .ok_or(rtlsdr_sys::Error::NotFound)?;
        let mut device = Device::open(dongle.index)?;
        // A person can connect a dongle between the two calls. The numbers of
        // the other dongles then change.
        if device.connector() != connector {
            return Err(rtlsdr_sys::Error::NotFound.into());
        }
        let [maker, product, serial] = device.names();
        let gains = device.gains();
        Ok(Self {
            description: Description {
                name: format!("{maker} {product}").trim().to_owned(),
                serial,
                connector: Some(connector.to_owned()),
                bits: 8,
                crystal_tolerance_ppm: crystal_tolerance(&maker, &product),
                gains_db: gains.iter().map(|&gain| f64::from(gain) / 10.0).collect(),
            },
            gains,
            settings: None,
            log: device.log().to_vec(),
            state: State::Idle(device),
        })
    }

    /// The steps that opened the dongle or changed its settings, with the
    /// messages of the driver. This helps to find the cause of a problem.
    #[must_use]
    pub fn log(&self) -> &[String] {
        &self.log
    }

    /// Sets the largest error of the crystal in ppm. Use this if you know more
    /// than the dongle tells, for example the model or a measured error. An
    /// RTL-SDR Blog V3 can have the names of a dongle without a good crystal.
    pub fn set_crystal_tolerance(&mut self, ppm: f64) {
        self.description.crystal_tolerance_ppm = ppm;
    }
}

/// The largest error of the crystal in ppm, with the effect of the temperature.
fn crystal_tolerance(maker: &str, product: &str) -> f64 {
    if maker == "RTLSDRBlog" && product.starts_with("Blog V") {
        // These have an oscillator with a temperature correction of 1 ppm. The
        // other 2 ppm are for its first error and its age.
        3.0
    } else {
        // A usual crystal without a temperature correction. An RTL-SDR Blog V3
        // can also have the names of such a dongle.
        100.0
    }
}

impl From<rtlsdr_sys::Error> for Error {
    fn from(error: rtlsdr_sys::Error) -> Self {
        Self::System(error.to_string())
    }
}

impl Receiver for RtlSdrReceiver {
    fn describe(&self) -> &Description {
        &self.description
    }

    fn configure(&mut self, wanted: &Wanted) -> Result<Settings, Error> {
        let device = match &mut self.state {
            State::Idle(device) => device,
            State::Running { .. } => return Err(Error::Running),
            State::Failed => return Err(failed()),
        };
        if !RANGE.contains(&wanted.centre_hz) {
            return Err(Error::NotPossible(format!(
                "the dongle cannot receive {} Hz",
                wanted.centre_hz
            )));
        }
        let distance = |gain: i32| (f64::from(gain) / 10.0 - wanted.gain_db).abs();
        let gain = self
            .gains
            .iter()
            .copied()
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
            .ok_or_else(|| Error::System("the dongle has no gain values".to_owned()))?;
        // If this fails, the dongle can have a part of the new settings.
        self.settings = None;
        let result = device.configure(
            wanted.centre_hz.round() as u32,
            wanted.sample_rate.round() as u32,
            gain,
        );
        self.log = device.log().to_vec();
        let actual = result?;
        let settings = Settings {
            centre_hz: actual.centre_hz,
            sample_rate: actual.sample_rate,
            gain_db: Some(f64::from(actual.gain) / 10.0),
        };
        self.settings = Some(settings);
        Ok(settings)
    }

    fn start(&mut self, queue: BlockWriter) -> Result<(), Error> {
        let settings = self.settings.ok_or(Error::NotConfigured)?;
        if queue.block_bytes() < Self::BLOCK_BYTES {
            return Err(Error::NotPossible(format!(
                "the blocks of the queue must have {} bytes",
                Self::BLOCK_BYTES
            )));
        }
        let device = match mem::replace(&mut self.state, State::Failed) {
            State::Idle(device) => device,
            other => {
                let error = match other {
                    State::Running { .. } => Error::Running,
                    _ => failed(),
                };
                self.state = other;
                return Err(error);
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("RTL-SDR receiver".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                move || receive(device, queue, settings.sample_rate, &stop)
            })
            // The dongle closes, and the caller must open it again.
            .map_err(|error| Error::System(error.to_string()))?;
        self.state = State::Running { stop, thread };
        Ok(())
    }

    fn stop(&mut self) {
        self.state = match mem::replace(&mut self.state, State::Failed) {
            State::Running { stop, thread } => {
                stop.store(true, Ordering::Relaxed);
                thread.join().map_or(State::Failed, State::Idle)
            }
            other => other,
        };
    }
}

impl Drop for RtlSdrReceiver {
    fn drop(&mut self) {
        self.stop();
    }
}

fn failed() -> Error {
    Error::System("the thread of the receiver stopped. Open the dongle again".to_owned())
}

/// Copies the samples into the queue until the end. Returns the dongle, so that
/// the receiver can start again.
fn receive(
    mut device: Device,
    mut queue: BlockWriter,
    sample_rate: f64,
    stop: &AtomicBool,
) -> Device {
    let mut checks = LossChecks::new(sample_rate);
    let no_reader = AtomicBool::new(false);
    let end = device.receive(
        BUFFERS,
        RtlSdrReceiver::BLOCK_BYTES as u32,
        |bytes, usb_errors| {
            let time = Instant::now();
            match checks.check(bytes.len(), usb_errors, time) {
                Check::WarmUp => {}
                Check::Lost => queue.lose(Gap::Unknown),
                Check::LostBefore => {
                    queue.lose(Gap::Unknown);
                    no_reader.store(!queue.write(bytes, time), Ordering::Relaxed);
                }
                Check::Good => no_reader.store(!queue.write(bytes, time), Ordering::Relaxed),
            }
        },
        || stop.load(Ordering::Relaxed) || no_reader.load(Ordering::Relaxed),
    );
    queue.finish(match end {
        Stop::Asked => End::Stopped,
        Stop::Lost => End::Removed,
        Stop::Failed(text) => End::Failed(text),
    });
    device
}

/// Finds losses that the dongle and the driver do not report.
struct LossChecks {
    /// The bytes that the receiver must still discard after the start.
    warm_up: usize,
    usb_errors: u32,
    last: Option<Instant>,
    /// The time that all the buffers together contain.
    longest_pause: Duration,
    clock: SampleClock,
}

#[derive(Debug, PartialEq, Eq)]
enum Check {
    /// Discard the bytes. This is not a loss.
    WarmUp,
    /// Samples are missing before and after some of these bytes. Discard them.
    Lost,
    /// Samples are missing before these bytes.
    LostBefore,
    Good,
}

impl LossChecks {
    fn new(sample_rate: f64) -> Self {
        let bytes_per_second = 2.0 * sample_rate;
        let buffers = f64::from(BUFFERS) * RtlSdrReceiver::BLOCK_BYTES as f64;
        Self {
            warm_up: (WARM_UP.as_secs_f64() * bytes_per_second) as usize,
            usb_errors: 0,
            last: None,
            longest_pause: Duration::from_secs_f64(buffers / bytes_per_second),
            clock: SampleClock::new(sample_rate),
        }
    }

    fn check(&mut self, bytes: usize, usb_errors: u32, now: Instant) -> Check {
        let pause = self.last.replace(now).map(|last| now - last);
        let new_errors = usb_errors != mem::replace(&mut self.usb_errors, usb_errors);
        if self.warm_up > 0 {
            self.warm_up = self.warm_up.saturating_sub(bytes);
            return Check::WarmUp;
        }
        if new_errors || !bytes.is_multiple_of(2) {
            self.clock.restart();
            Check::Lost
        } else if pause.is_some_and(|pause| pause > self.longest_pause) {
            // All the buffers were full, so the dongle discarded samples.
            self.clock.restart();
            Check::LostBefore
        } else if self.clock.finds_loss(bytes / 2, now) {
            Check::LostBefore
        } else {
            Check::Good
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Check, LossChecks};
    use std::time::{Duration, Instant};

    #[test]
    fn finds_errors_and_long_pauses() {
        let mut checks = LossChecks::new(2.4e6);
        let mut now = Instant::now();
        let mut check = |errors, milliseconds| {
            now += Duration::from_millis(milliseconds);
            checks.check(131_072, errors, now)
        };
        // 0.5 s are 18.3 blocks. An error in this time has no effect later.
        for block in 0..19 {
            assert_eq!(check(u32::from(block > 5), 27), Check::WarmUp);
        }
        assert_eq!(check(1, 27), Check::Good);
        assert_eq!(check(1, 800), Check::Good);
        assert_eq!(check(1, 820), Check::LostBefore);
        assert_eq!(check(1, 27), Check::Good);
        assert_eq!(check(3, 27), Check::Lost);
        assert_eq!(check(3, 27), Check::Good);
    }
}
