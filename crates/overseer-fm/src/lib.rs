// SPDX-License-Identifier: AGPL-3.0-only

//! FM measurements: MPX, pilot, stereo and RDS.
//!
//! [`tuner`] gives the MPX signal of one station. [`modulation`] measures its
//! carrier, deviation, power and pilot. [`rds`] receives the RDS data.
//! [`secondary`] finds other signals above it. [`multipath`] examines the
//! reception. [`stereo`] gives the audio of the left and the right channel.

pub mod demodulator;
pub mod modulation;
pub mod multipath;
mod peak;
pub mod pilot;
pub mod rds;
pub mod secondary;
pub mod stereo;
pub mod tuner;
