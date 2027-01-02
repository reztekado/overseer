// SPDX-License-Identifier: AGPL-3.0-only

//! Loudness, true peak and audio quality measurements.
//!
//! - [`Meter`] measures the loudness, the peaks, the levels and the stereo
//!   signal. It gives a [`Step`] each 10 ms, and a [`Summary`] for the full
//!   measurement.
//! - [`Spectrum`] measures the spectrum of a stereo signal.
//! - [`SpeechMeter`] measures how clear speech is, and its loudness. It needs
//!   two trained networks from a file.
//! - [`PunchMeter`] measures how strong the beats of the music feel.
//!
//! The functions get samples as `f64`, where 1.0 is full scale (0 dBFS). The
//! source of the samples is not important. The results have no limits and no
//! Pass or Fail: that is the task of `overseer-rules`.
//!
//! A level of minus infinity is digital silence. `None` shows that there is no
//! result, for example because the measurement is too short.
//!
//! [`Meter::process`] and [`Spectrum::process`] do not reserve memory and do
//! not wait, so a sound card callback can call them.

mod biquad;
mod error;
mod k_weighting;
mod last;
mod loudness;
mod meter;
mod punch;
mod spectrum;
mod speech;
mod stereo;

pub use error::Error;
pub use meter::{Channel, ChannelStep, ChannelSummary, Meter, Step, Summary};
pub use punch::{Punch, PunchMeter};
pub use spectrum::{Lines, Spectrum, Window};
pub use speech::{Speech, SpeechMeter, SpeechNetworks, SpeechZone};
pub use stereo::Stereo;

/// The largest magnitude of a sample that the measurements accept (+120 dBFS).
/// A larger value, infinity or "not a number" shows an error in the source. It
/// would stay in the filters and destroy all the results after it.
const LARGEST_SAMPLE: f64 = 1e6;

/// The sample, or `None` if it is not valid.
#[inline(always)]
fn valid(sample: f64) -> Option<f64> {
    (sample.abs() <= LARGEST_SAMPLE).then_some(sample)
}

/// The level of a power in dB.
fn decibels(power: f64) -> f64 {
    10.0 * power.log10()
}

/// The level of an amplitude in dB.
fn amplitude_decibels(amplitude: f64) -> f64 {
    20.0 * amplitude.log10()
}
