// SPDX-License-Identifier: AGPL-3.0-only

//! The reasons why a measurement cannot start.

use std::fmt;

/// The reason why a measurement cannot start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The sample rate in Hz is not in the range from 8000 to 384 000.
    SampleRate(u32),
    /// There is no channel.
    NoChannels,
    /// The number of lines of a spectrum is not a power of two from 8 to 2^20.
    Lines(usize),
    /// The speech meter cannot use this sample rate in Hz.
    SpeechSampleRate(u32),
    /// The punch meter cannot use this sample rate in Hz.
    PunchSampleRate(u32),
    /// The contents of the file with the speech networks are not correct.
    SpeechNetworks,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SampleRate(rate) => write!(
                f,
                "the sample rate {rate} Hz is not in the range from 8000 Hz to 384000 Hz"
            ),
            Self::NoChannels => write!(f, "the audio has no channels"),
            Self::Lines(lines) => write!(
                f,
                "a spectrum with {lines} lines is not possible: use a power of two from 8 to 1048576"
            ),
            Self::SpeechSampleRate(rate) => {
                write!(f, "the speech meter cannot use the sample rate {rate} Hz")
            }
            Self::PunchSampleRate(rate) => {
                write!(f, "the punch meter cannot use the sample rate {rate} Hz")
            }
            Self::SpeechNetworks => {
                write!(f, "the file with the speech networks is not correct")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Makes sure that the measurements can use this sample rate.
pub(crate) fn check_sample_rate(rate: u32) -> Result<(), Error> {
    if (8000..=384_000).contains(&rate) {
        Ok(())
    } else {
        Err(Error::SampleRate(rate))
    }
}
