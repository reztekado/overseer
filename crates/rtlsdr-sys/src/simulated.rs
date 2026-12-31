// SPDX-License-Identifier: AGPL-3.0-only

//! A simulated USB bus with dongles, only for tests.
//!
//! The driver operates as usual, but `adapter/simulated.c` replaces libusb. The
//! samples are the counter of the test mode: 0, 1, 2 and so on, up to 255.

use std::ptr;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The behaviour of the simulated dongles. All the errors are numbers of libusb.
///
/// `struct ov_simulation` in `adapter/simulated.h` has the same fields.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Simulation {
    /// The number of dongles, 4 or less.
    pub dongles: u32,
    /// The result when the driver opens a dongle.
    pub open_result: i32,
    /// The result when the driver reserves a dongle.
    pub claim_result: i32,
    /// The result when the driver writes to the tuner.
    pub tuner_write_result: i32,
    /// How many times the oscillator of the tuner is not stable when the driver
    /// looks. The driver looks two times for each tuning.
    pub unlocked_reads: u32,
    /// The number of the data transfer that fails, or 0.
    pub error_at: u32,
    /// The number of the data transfer with only one half of the data, or 0.
    pub short_at: u32,
    /// The number of the data transfer where a person removes the dongle, or 0.
    pub removed_at: u32,
    /// The number of data transfers before the dongle becomes silent, or 0.
    pub silent_after: u32,
}

unsafe extern "C" {
    fn ov_simulate(simulation: *const Simulation);
}

/// The simulation operates until you drop this value.
#[derive(Debug)]
pub struct Running(#[expect(dead_code)] MutexGuard<'static, ()>);

/// Starts a simulation. If a different test has one, this waits for its end.
///
/// Close all the dongles before you drop the result.
#[must_use]
pub fn start(simulation: Simulation) -> Running {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    assert!(simulation.dongles <= 4, "too many dongles");
    let guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: the C function copies the structure, which has the same fields.
    // The lock makes sure that no other simulation operates.
    unsafe { ov_simulate(&raw const simulation) };
    Running(guard)
}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: a null pointer stops the simulation.
        unsafe { ov_simulate(ptr::null()) };
    }
}
