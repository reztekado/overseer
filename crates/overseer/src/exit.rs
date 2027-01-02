// SPDX-License-Identifier: AGPL-3.0-only

//! The codes that the program returns.

use std::process::ExitCode;

/// The result of the program. The codes 1 and 4 are for the comparison with
/// limits, which this version does not have: 1 = a limit failed, 4 = a result
/// is not sure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// All is correct.
    Success = 0,
    /// The command or the configuration is wrong, or overseer cannot write its
    /// files. Nothing was measured.
    Usage = 2,
    /// There is no measurement.
    NotMeasured = 3,
    /// An error in overseer, or it cannot write the report.
    Internal = 5,
}

impl Exit {
    pub fn code(self) -> u8 {
        self as u8
    }
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit.code())
    }
}
