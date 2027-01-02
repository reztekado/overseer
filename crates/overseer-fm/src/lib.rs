// SPDX-License-Identifier: AGPL-3.0-only

//! FM measurements: MPX, pilot, stereo and RDS.
//!
//! [`tuner`] gives the MPX signal of one station. [`modulation`] measures its
//! carrier, deviation, power and pilot. The stereo and RDS decoders do not exist
//! yet.

pub mod demodulator;
pub mod modulation;
mod peak;
pub mod pilot;
pub mod tuner;
