// SPDX-License-Identifier: AGPL-3.0-only

//! An open input device.

use std::fmt;
use std::time::Duration;

use crate::queue::Reader;
use crate::{Block, Encoding, System};

/// The settings for a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRequest {
    /// The name or the longer name of the device.
    pub device: String,
    /// The sample rate in hertz.
    pub rate_hz: u32,
    /// The smallest number of channels that the measurement needs.
    pub channels: u16,
    /// The sample format, or `None` for the best format of the device.
    pub encoding: Option<Encoding>,
}

/// How much overseer knows about the path from the device to this library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathState {
    /// No other software is in the path.
    Direct,
    /// Other software is in the path. overseer made sure that it does not
    /// change the samples.
    Checked,
    /// The mixer of the computer can change the samples. A comparison with a
    /// limit must give "Not sure".
    SystemMixer,
}

/// The settings that the device really uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Actual {
    /// The sound system.
    pub system: System,
    /// The sample rate in hertz.
    pub rate_hz: u32,
    /// The number of channels in each block.
    pub channels: u16,
    /// The sample format.
    pub encoding: Encoding,
    /// The number of bits of the device itself, if the system tells it.
    pub device_bits: Option<u32>,
    /// The state of the path now.
    pub path: PathState,
}

/// Why samples are not there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossCause {
    /// The device or the sound system lost them.
    Device,
    /// The measurement was too slow, and the queue was full.
    QueueFull,
}

/// A gap in the samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loss {
    /// The position of the first lost frame.
    pub first_frame: u64,
    /// The number of lost frames, or `None` if the number is not known.
    pub frames: Option<u64>,
    /// The cause. If one gap has the two causes, this is
    /// [`LossCause::QueueFull`].
    pub cause: LossCause,
}

/// Why a stream has no more samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The sound system stopped and gave no reason.
    Stopped,
    /// The device is not there any more.
    Removed,
    /// The device now has a different sample rate, in hertz.
    RateChanged(u32),
    /// The sound system gave this error number.
    Failed(i32),
}

/// The result of [`InputStream::read`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// The block contains new samples.
    Samples,
    /// Samples are lost. The next block starts after the gap.
    Lost(Loss),
    /// The path has a different state from now on. The position is approximate.
    PathChanged(PathState),
    /// There were no samples during the time limit.
    Timeout,
    /// The stream has no more samples. All later calls give the same result.
    Ended(End),
}

/// The part of a sound system that keeps a device open. The device must close in
/// `Drop`.
pub trait OpenDevice: Send {
    /// The state of the path now.
    fn path(&self) -> PathState;

    /// The reason of the end, if the thread of the sound system cannot tell it,
    /// because it does not operate any more.
    fn end(&self) -> Option<End> {
        None
    }
}

/// An open input device. The device closes when this value goes out of scope.
pub struct InputStream {
    actual: Actual,
    reader: Reader,
    device: Box<dyn OpenDevice>,
}

impl InputStream {
    /// Puts together a stream from the parts of a sound system.
    ///
    /// The sound system keeps the [`crate::queue::Writer`] of the same queue.
    pub fn new(actual: Actual, reader: Reader, device: Box<dyn OpenDevice>) -> Self {
        Self {
            actual,
            reader,
            device,
        }
    }

    /// The settings that the device really uses.
    pub fn actual(&self) -> Actual {
        self.actual
    }

    /// Waits for the next event, but not longer than `timeout`.
    ///
    /// Only [`Event::Samples`] changes the block.
    pub fn read(&mut self, block: &mut Block, timeout: Duration) -> Event {
        let path = self.device.path();
        if path != self.actual.path {
            self.actual.path = path;
            return Event::PathChanged(path);
        }
        // Look at the end before the queue, so that no block is missed.
        match self.device.end() {
            Some(end) => match self.reader.read(block, Duration::ZERO) {
                Event::Timeout => Event::Ended(end),
                event => event,
            },
            None => self.reader.read(block, timeout),
        }
    }
}

impl fmt::Debug for InputStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InputStream")
            .field("actual", &self.actual)
            .finish_non_exhaustive()
    }
}
