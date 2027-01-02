// SPDX-License-Identifier: AGPL-3.0-only

//! The JSON report of a measurement.
//!
//! The names contain the unit, and the times have their UTC offset. A value
//! that does not exist is `null`: for example, silence has no loudness.
//!
//! An increase of [`FORMAT`] shows that a program that reads the report must
//! change.

use serde::Serialize;

/// The version of the report format.
pub const FORMAT: u32 = 1;

/// The full report.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    /// The version of the report format. Use [`FORMAT`].
    pub format: u32,
    /// The program that made the report.
    pub program: Program,
    /// The source, as the user typed it.
    pub source: String,
    /// The time of the measurement.
    pub time: Time,
    /// The debug mode was on. It uses the processor and the drive.
    pub debug_mode: bool,
    /// The audio results.
    pub audio: Audio,
}

/// The program that made the report.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Program {
    /// The name of the program.
    pub name: String,
    /// Its version.
    pub version: String,
    /// The operating system and the processor type.
    pub system: String,
    /// The processor instructions that the measurements used.
    pub instructions: String,
}

/// The time of the measurement.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Time {
    /// The start, in the format RFC 3339.
    pub start: String,
    /// The end, in the format RFC 3339.
    pub end: String,
    /// The duration that the user asked for.
    pub requested_s: f64,
    /// The duration of the audio that overseer measured.
    pub measured_s: f64,
    /// The user stopped the measurement before its end.
    pub stopped_by_user: bool,
}

/// The audio results.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Audio {
    /// The sample rate.
    pub sample_rate_hz: u32,
    /// The integrated loudness, with the gates of ITU-R BS.1770-6.
    pub integrated_loudness_lufs: Option<f64>,
    /// The loudness range, as in EBU Tech 3342.
    pub loudness_range_lu: Option<f64>,
    /// The largest momentary loudness.
    pub largest_momentary_loudness_lufs: Option<f64>,
    /// The largest short-term loudness.
    pub largest_short_term_loudness_lufs: Option<f64>,
    /// The results for each channel.
    pub channels: Vec<Channel>,
}

/// The results for one channel.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Channel {
    /// The largest sample.
    pub sample_peak_dbfs: Option<f64>,
    /// The largest level of the signal, also between the samples.
    pub true_peak_dbtp: Option<f64>,
    /// Places with three samples or more at full scale.
    pub clips: u64,
}

/// `None` if the value is not a number or is infinite, because JSON has only
/// finite numbers. The level of silence is an example.
#[must_use]
pub fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

impl Report {
    /// The report as JSON text for a file.
    ///
    /// # Errors
    ///
    /// Gives the error of the JSON library.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_that_does_not_exist_is_null() {
        let report = Report {
            format: FORMAT,
            program: Program {
                name: "overseer".into(),
                version: "0".into(),
                system: "test".into(),
                instructions: "test".into(),
            },
            source: "sim:silence \"1\"".into(),
            time: Time {
                start: "2027-01-02T12:00:00-03:00".into(),
                end: "2027-01-02T12:00:10-03:00".into(),
                requested_s: 10.0,
                measured_s: 10.0,
                stopped_by_user: false,
            },
            debug_mode: false,
            audio: Audio {
                sample_rate_hz: 48_000,
                integrated_loudness_lufs: None,
                loudness_range_lu: None,
                largest_momentary_loudness_lufs: None,
                largest_short_term_loudness_lufs: None,
                channels: vec![Channel {
                    sample_peak_dbfs: finite(f64::NEG_INFINITY),
                    true_peak_dbtp: finite(-1.5),
                    clips: 0,
                }],
            },
        };
        let value: serde_json::Value = serde_json::from_str(&report.to_json().unwrap()).unwrap();
        assert!(value["audio"]["integrated_loudness_lufs"].is_null());
        assert!(value["audio"]["channels"][0]["sample_peak_dbfs"].is_null());
        assert_eq!(value["audio"]["channels"][0]["true_peak_dbtp"], -1.5);
        assert_eq!(value["source"], "sim:silence \"1\"");
    }
}
