// SPDX-License-Identifier: AGPL-3.0-only

//! The errors when overseer looks for a device, opens it or converts samples.

use std::fmt;

use crate::{Encoding, System};

/// The reason why a function of this library has no result.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The text is not a correct device address.
    Address(String),
    /// The sound system is not on this computer, or it does not operate.
    SystemNotAvailable {
        /// The sound system.
        system: System,
        /// What the system or the computer said.
        reason: String,
    },
    /// No device has this name.
    DeviceNotFound(String),
    /// More than one device has this name.
    DeviceNotUnique {
        /// The name in the request.
        name: String,
        /// The longer names, one for each device.
        full_names: Vec<String>,
    },
    /// A different program uses the device.
    DeviceBusy(String),
    /// The device does not have this sample rate.
    Rate {
        /// The rate in the request, in hertz.
        requested: u32,
        /// The rates of the device, in hertz.
        available: Vec<u32>,
    },
    /// The device does not have this sample format.
    Encoding {
        /// The format in the request.
        requested: Encoding,
        /// The formats of the device.
        available: Vec<Encoding>,
    },
    /// The device or the block does not have so many channels.
    Channels {
        /// The number of channels that are necessary.
        requested: u16,
        /// The number of channels that are available.
        available: u16,
    },
    /// 32-bit floating point cannot contain all the values of this format.
    NotExact(Encoding),
    /// The settings need more memory than the computer can address.
    TooLarge,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(text) => write!(
                f,
                "\"{text}\" is not a device address. Use audio:<system>:<device>, \
                 for example audio:pipewire:name"
            ),
            Self::SystemNotAvailable { system, reason } => {
                write!(f, "The sound system {system} is not available: {reason}")
            }
            Self::DeviceNotFound(name) => write!(f, "There is no sound device \"{name}\""),
            Self::DeviceNotUnique { name, full_names } => write!(
                f,
                "More than one sound device has the name \"{name}\". Use one of these names: {}",
                list(full_names)
            ),
            Self::DeviceBusy(name) => {
                write!(f, "A different program uses the sound device \"{name}\"")
            }
            Self::Rate {
                requested,
                available,
            } => write!(
                f,
                "The sound device does not have the sample rate {requested} Hz. It has: {} Hz",
                list(available)
            ),
            Self::Encoding {
                requested,
                available,
            } => write!(
                f,
                "The sound device does not have the format {requested}. It has: {}",
                list(available)
            ),
            Self::Channels {
                requested,
                available,
            } => write!(
                f,
                "{requested} channels are necessary, but only {available} are available"
            ),
            Self::NotExact(encoding) => write!(
                f,
                "32-bit floating point cannot contain all the values of {encoding}"
            ),
            Self::TooLarge => f.write_str("The rate and the number of channels are too large"),
        }
    }
}

impl std::error::Error for Error {}

fn list<T: ToString>(values: &[T]) -> String {
    if values.is_empty() {
        return "not known".to_owned();
    }
    let values: Vec<String> = values.iter().map(T::to_string).collect();
    values.join(", ")
}
