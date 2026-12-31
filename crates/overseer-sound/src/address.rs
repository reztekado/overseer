// SPDX-License-Identifier: AGPL-3.0-only

//! The address of a device in the configuration.

use std::fmt;
use std::str::FromStr;

use crate::Error;

/// The sound systems that an address can name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum System {
    /// Windows audio, shared or exclusive.
    Wasapi,
    /// ASIO drivers on Windows.
    Asio,
    /// PipeWire on Linux.
    PipeWire,
    /// JACK on Linux.
    Jack,
    /// ALSA on Linux.
    Alsa,
    /// A device in our own code, for tests.
    Simulated,
}

impl System {
    const ALL: [Self; 6] = [
        Self::Wasapi,
        Self::Asio,
        Self::PipeWire,
        Self::Jack,
        Self::Alsa,
        Self::Simulated,
    ];

    /// The name in an address.
    pub fn name(self) -> &'static str {
        match self {
            Self::Wasapi => "wasapi",
            Self::Asio => "asio",
            Self::PipeWire => "pipewire",
            Self::Jack => "jack",
            Self::Alsa => "alsa",
            Self::Simulated => "simulated",
        }
    }
}

impl fmt::Display for System {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The address of a device: `audio:<system>:<device>`.
///
/// The name of the device can contain colons, as in `audio:jack:system:capture_1`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Address {
    /// The sound system.
    pub system: System,
    /// The name of the device in this system.
    pub device: String,
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "audio:{}:{}", self.system, self.device)
    }
}

impl FromStr for Address {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let error = || Error::Address(text.to_owned());
        let rest = text.strip_prefix("audio:").ok_or_else(error)?;
        let (system, device) = rest.split_once(':').ok_or_else(error)?;
        let system = System::ALL
            .into_iter()
            .find(|known| known.name() == system)
            .ok_or_else(error)?;
        if device.is_empty() {
            return Err(error());
        }
        Ok(Self {
            system,
            device: device.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_the_same_address() {
        for text in [
            "audio:wasapi:Line (USB Audio CODEC)",
            "audio:asio:Driver name",
            "audio:pipewire:alsa_input.usb-CODEC.analog-stereo",
            "audio:jack:system:capture_1",
            "audio:alsa:CODEC,0",
            "audio:simulated:one",
        ] {
            let address: Address = text.parse().unwrap();
            assert_eq!(address.to_string(), text);
        }
        let jack: Address = "audio:jack:system:capture_1".parse().unwrap();
        assert_eq!(jack.system, System::Jack);
        assert_eq!(jack.device, "system:capture_1");
    }

    #[test]
    fn refuses_an_incorrect_address() {
        for text in [
            "",
            "audio",
            "audio:jack",
            "audio:jack:",
            "audio:oss:a",
            "x:jack:a",
        ] {
            assert_eq!(
                text.parse::<Address>(),
                Err(Error::Address(text.to_owned()))
            );
        }
    }
}
