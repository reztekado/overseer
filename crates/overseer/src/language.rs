// SPDX-License-Identifier: AGPL-3.0-only

//! The language of the messages and the reports.
//!
//! English is the default. The log files, the commands and the names of the
//! settings are always in English. Each text has its two versions side by side
//! in the code, so that a change of one shows the other.

/// The language that the user selected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    English,
    Portuguese,
}

impl Language {
    /// The values for the command line and the configuration file.
    pub const CODES: &[&str] = &["en", "pt"];

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "en" => Some(Self::English),
            "pt" => Some(Self::Portuguese),
            _ => None,
        }
    }

    /// Selects one of two versions.
    pub fn pick<T>(self, english: T, portuguese: T) -> T {
        match self {
            Self::English => english,
            Self::Portuguese => portuguese,
        }
    }
}
