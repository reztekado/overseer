// SPDX-License-Identifier: AGPL-3.0-only

//! A simulated ASIO driver with three inputs and known samples, for tests.

use std::ffi::c_int;

use crate::Format;

/// What occurs after 20 blocks of 480 frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Event {
    /// Nothing.
    #[default]
    None = 0,
    /// The position jumps by 100 frames, and the driver tells a loss.
    Jump = 1,
    /// The driver tells a loss, but the position does not jump.
    Overload = 2,
    /// The driver asks for a reset.
    Reset = 3,
    /// The driver asks for a reset, but then it does not start again.
    Removal = 4,
    /// The rate is now 44,100 Hz.
    Rate = 5,
}

/// The behaviour of the driver.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// The sample format.
    pub format: Format,
    /// The event.
    pub event: Event,
    /// The driver gives the position and the time.
    pub has_position: bool,
    /// The driver uses the function of ASIO 1 for the blocks.
    pub old_function: bool,
    /// The driver does not start.
    pub refuse: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            format: Format::Int32,
            event: Event::None,
            has_position: true,
            old_function: false,
            refuse: false,
        }
    }
}

/// The C declarations. Refer to `csrc/simulated.h`.
mod c {
    use super::c_int;

    #[repr(C)]
    pub struct Simulation {
        pub format: i32,
        pub event: i32,
        pub no_position: u32,
        pub old_function: u32,
        pub refuse: u32,
    }

    unsafe extern "C" {
        pub fn ovas_simulated_start() -> c_int;
        pub fn ovas_simulated_set(simulation: *const Simulation);
        pub fn ovas_simulated_open_drivers() -> c_int;
        pub fn ovas_simulated_stop();
    }
}

/// While this value exists, this program finds only the simulated driver.
#[derive(Debug)]
pub struct Simulation(());

impl Simulation {
    /// The name of the driver.
    pub const NAME: &str = "Simulated ç";

    /// Makes the simulated driver. Use only one at a time.
    pub fn start() -> Self {
        // SAFETY: the function has no conditions.
        let started = unsafe { c::ovas_simulated_start() };
        assert_eq!(started, 1, "Windows did not accept the simulated driver");
        Self(())
    }

    /// Changes the behaviour. The driver must be closed.
    pub fn set(&self, settings: Settings) {
        assert_eq!(self.open_drivers(), 0, "the driver is open");
        let simulation = c::Simulation {
            format: settings.format as i32,
            event: settings.event as i32,
            no_position: u32::from(!settings.has_position),
            old_function: u32::from(settings.old_function),
            refuse: u32::from(settings.refuse),
        };
        // SAFETY: the pointer is correct, and no thread of the driver operates.
        unsafe { c::ovas_simulated_set(&raw const simulation) };
    }

    /// The number of open drivers. It must be 0 after each use.
    pub fn open_drivers(&self) -> i32 {
        // SAFETY: the function has no conditions.
        unsafe { c::ovas_simulated_open_drivers() }
    }
}

impl Drop for Simulation {
    fn drop(&mut self) {
        // SAFETY: the function has no conditions.
        unsafe { c::ovas_simulated_stop() };
    }
}
