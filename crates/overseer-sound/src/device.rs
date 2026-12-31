// SPDX-License-Identifier: AGPL-3.0-only

//! The description of a device, and the search by name.

use crate::{Address, Encoding, Error, System};

/// An input device of a sound system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// The sound system of the device.
    pub system: System,
    /// The usual name. Two equal sound cards can have the same name.
    pub name: String,
    /// A longer name that only this device has.
    pub full_name: String,
    /// A name for persons.
    pub description: String,
    /// The number of input channels.
    pub channels: u16,
    /// The sample rates in hertz. Empty if the system does not tell them.
    pub rates_hz: Vec<u32>,
    /// The sample formats. Empty if the system does not tell them.
    pub encodings: Vec<Encoding>,
}

impl Device {
    /// The address for the configuration, with the usual name.
    pub fn address(&self) -> Address {
        Address {
            system: self.system,
            device: self.name.clone(),
        }
    }
}

/// Finds the device with this name or this longer name.
///
/// If more than one device has the name, the result is an error, because
/// overseer must not select a measurement input by chance.
pub fn find_device<'a>(devices: &'a [Device], name: &str) -> Result<&'a Device, Error> {
    if let Some(device) = devices.iter().find(|device| device.full_name == name) {
        return Ok(device);
    }
    let mut found = devices.iter().filter(|device| device.name == name);
    match (found.next(), found.next()) {
        (None, _) => Err(Error::DeviceNotFound(name.to_owned())),
        (Some(device), None) => Ok(device),
        (Some(_), Some(_)) => Err(Error::DeviceNotUnique {
            name: name.to_owned(),
            full_names: devices
                .iter()
                .filter(|device| device.name == name)
                .map(|device| device.full_name.clone())
                .collect(),
        }),
    }
}
