// SPDX-License-Identifier: AGPL-3.0-only

//! Sound cards, with one interface for all sound systems.
//!
//! A [`SoundSystem`] lists its devices and opens an [`InputStream`]. The stream
//! gives the samples exactly as the device supplies them, with the position of
//! each block, and it reports each loss. The measurements use only this
//! interface, so they do not know which sound system operates.
//!
//! The path of the samples:
//!
//! 1. The thread of the sound system gives the bytes of the device to a
//!    [`queue::Writer`]. This only copies the samples into reserved memory.
//! 2. The measurement calls [`InputStream::read`] and gets a [`Block`].
//! 3. The block converts one channel to floating point, with no change of the
//!    value.
//!
//! This version has PipeWire, JACK and ALSA on Linux, WASAPI and ASIO on
//! Windows, and the [`simulated`] system, which has no real device and is for
//! tests.
//!
//! PipeWire and WASAPI also have an output, only for listening. Refer to
//! [`SoundOutput`].

mod address;
#[cfg(target_os = "linux")]
pub mod alsa;
#[cfg(windows)]
pub mod asio;
mod block;
mod device;
mod error;
#[cfg(target_os = "linux")]
pub mod jack;
#[cfg(target_os = "linux")]
pub mod pipewire;
mod playback;
pub mod queue;
mod sample;
pub mod simulated;
mod stream;
#[cfg(windows)]
pub mod wasapi;

pub use address::{Address, System};
pub use block::Block;
pub use device::{Device, find_device};
pub use error::Error;
pub use playback::{OutputRequest, OutputStream, SoundOutput};
pub use sample::{BitUse, Encoding, Layout};
pub use stream::{
    Actual, End, Event, InputRequest, InputStream, Loss, LossCause, OpenDevice, PathState,
};

/// A sound system of the computer, for example PipeWire.
pub trait SoundSystem {
    /// The name of this system.
    fn system(&self) -> System;

    /// The input devices that are available now.
    fn devices(&self) -> Result<Vec<Device>, Error>;

    /// Opens a device with exactly the settings of the request.
    ///
    /// If the device does not have these settings, the result is an error. The
    /// system never selects a different rate or a different device.
    fn open_input(&self, request: &InputRequest) -> Result<InputStream, Error>;
}
