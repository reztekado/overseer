// SPDX-License-Identifier: AGPL-3.0-only

//! Radio receivers.
//!
//! The measurements see only the [`Receiver`] trait and the [`Block`]s that
//! come from the queue, and never the driver of a receiver.
//!
//! Three rules keep the measurements accurate:
//!
//! - **Actual values.** [`Receiver::configure`] returns the values that the
//!   receiver really uses, and not those that the program asked for.
//! - **No fixed sample format.** Each block contains the original samples of
//!   the converter. See [`Samples`].
//! - **No hidden loss.** If samples are missing, the next block tells how many.
//!   See [`Gap`].

mod clock;
mod queue;
mod recorded;
mod rtlsdr;

use std::fmt;

pub use queue::{Block, BlockReader, BlockWriter, End, Finish, Gap, Samples, queue};
pub use recorded::RecordedReceiver;
pub use rtlsdr::{Dongle, RtlSdrReceiver};

/// A radio receiver that gives samples with an I and a Q part.
pub trait Receiver: Send {
    /// The properties of this receiver. They do not change.
    fn describe(&self) -> &Description;

    /// Changes the settings, and returns the values that the receiver really uses.
    ///
    /// The receiver must not operate at that time. Thus a queue never contains
    /// samples with different settings.
    fn configure(&mut self, wanted: &Wanted) -> Result<Settings, Error>;

    /// Starts to fill the queue. The receiver uses a thread of its own.
    fn start(&mut self, queue: BlockWriter) -> Result<(), Error>;

    /// Stops the receiver, and waits until its thread is complete.
    ///
    /// This has no effect if the receiver does not operate.
    fn stop(&mut self);
}

/// The properties of a receiver.
#[derive(Clone, Debug, PartialEq)]
pub struct Description {
    /// The name of the product.
    pub name: String,
    /// The serial number. Two receivers can have the same one.
    pub serial: String,
    /// The connector of the computer, if it is known.
    pub connector: Option<String>,
    /// The number of bits of the converter.
    pub bits: u32,
    /// The largest error of the crystal in ppm, from the data sheet and with
    /// the effect of the temperature.
    pub crystal_tolerance_ppm: f64,
    /// The gain values that the receiver has, in dB. They are not calibrated.
    pub gains_db: Vec<f64>,
}

/// The settings that the program asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wanted {
    /// The centre of the received range, in Hz.
    pub centre_hz: f64,
    /// The number of samples in one second.
    pub sample_rate: f64,
    /// The gain in dB. The receiver selects its nearest value.
    pub gain_db: f64,
}

/// The settings that the receiver really uses, for a crystal without an error.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The centre of the received range, in Hz. It includes the steps of the tuner.
    pub centre_hz: f64,
    /// The number of samples in one second.
    pub sample_rate: f64,
    /// The gain in dB, or `None` if it is not known. It is not calibrated.
    pub gain_db: Option<f64>,
}

impl Settings {
    /// The real centre and sample rate for a crystal with a known error.
    ///
    /// One crystal controls the tuner and the sample rate, so the error has the
    /// same effect on the two values.
    #[must_use]
    pub fn corrected(self, crystal: CrystalError) -> Self {
        let factor = 1.0 + crystal.ppm * 1e-6;
        Self {
            centre_hz: self.centre_hz * factor,
            sample_rate: self.sample_rate * factor,
            ..self
        }
    }
}

/// The error of the crystal in a receiver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrystalError {
    /// The error in ppm. It is negative if the crystal is too slow. A station
    /// then seems to be at a frequency that is too high. The program
    /// kalibrate-rtl uses the same sign.
    pub ppm: f64,
    /// The uncertainty of this value in ppm. The real error is not more than
    /// this distance from `ppm`.
    pub uncertainty_ppm: f64,
}

impl CrystalError {
    /// The largest error in ppm that [`measured`](Self::measured) accepts. At
    /// 108 MHz it is 16 kHz, and the FM tuner can operate up to 20 kHz.
    pub const LARGEST_PPM: f64 = 150.0;

    /// A value that the user measured, for example with kalibrate-rtl.
    ///
    /// # Errors
    ///
    /// [`Error::NotPossible`] if the error is larger than
    /// [`LARGEST_PPM`](Self::LARGEST_PPM), or if the uncertainty is not larger
    /// than zero. No measurement is perfect.
    pub fn measured(ppm: f64, uncertainty_ppm: f64) -> Result<Self, Error> {
        if !(-Self::LARGEST_PPM..=Self::LARGEST_PPM).contains(&ppm) {
            return Err(Error::NotPossible(format!(
                "the crystal error must be from -{0} to {0} ppm, but it is {ppm}",
                Self::LARGEST_PPM
            )));
        }
        if !(uncertainty_ppm > 0.0 && uncertainty_ppm.is_finite()) {
            return Err(Error::NotPossible(format!(
                "the uncertainty of the crystal error must be larger than 0 ppm, but it is {uncertainty_ppm}"
            )));
        }
        Ok(Self {
            ppm,
            uncertainty_ppm,
        })
    }

    /// The value for a receiver without a measured error: zero, with the
    /// tolerance of the crystal as the uncertainty.
    #[must_use]
    pub fn unknown(description: &Description) -> Self {
        Self {
            ppm: 0.0,
            uncertainty_ppm: description.crystal_tolerance_ppm,
        }
    }

    /// The uncertainty of a frequency in Hz, because of the crystal.
    #[must_use]
    pub fn uncertainty_hz(self, frequency_hz: f64) -> f64 {
        frequency_hz * self.uncertainty_ppm * 1e-6
    }
}

/// A problem with a receiver.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The receiver has no settings yet. Call [`Receiver::configure`] first.
    NotConfigured,
    /// The receiver operates, so this function is not possible now.
    Running,
    /// The receiver cannot use this value.
    NotPossible(String),
    /// The driver or the operating system reported an error.
    System(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotConfigured => f.write_str("the receiver has no settings yet"),
            Self::Running => f.write_str("stop the receiver first"),
            Self::NotPossible(text) | Self::System(text) => f.write_str(text),
        }
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::{CrystalError, Settings};

    #[test]
    fn a_slow_crystal_moves_the_centre_down() {
        let nominal = Settings {
            centre_hz: 105.1e6,
            sample_rate: 2.4e6,
            gain_db: Some(20.7),
        };
        let slow = CrystalError {
            ppm: -2.66,
            uncertainty_ppm: 0.26,
        };
        let real = nominal.corrected(slow);
        assert!((real.centre_hz - (105.1e6 - 279.566)).abs() < 1e-6);
        assert!((real.sample_rate - (2.4e6 - 6.384)).abs() < 1e-6);
        assert_eq!(real.gain_db, Some(20.7));
        assert!((slow.uncertainty_hz(100e6) - 26.0).abs() < 1e-9);
    }

    #[test]
    fn a_measured_error_must_be_possible() {
        let slow = CrystalError::measured(-2.66, 0.26).unwrap();
        assert_eq!((slow.ppm, slow.uncertainty_ppm), (-2.66, 0.26));
        for (ppm, uncertainty_ppm) in [
            (-151.0, 1.0),
            (151.0, 1.0),
            (f64::NAN, 1.0),
            (1.0, 0.0),
            (1.0, -0.1),
            (1.0, f64::NAN),
            (1.0, f64::INFINITY),
        ] {
            let result = CrystalError::measured(ppm, uncertainty_ppm);
            assert!(result.is_err(), "{ppm} {uncertainty_ppm}");
        }
    }
}
