// SPDX-License-Identifier: AGPL-3.0-only

//! Dates and times as text.

use jiff::ZonedDateTime;

/// The local time with its UTC offset, for reports and logs (RFC 3339).
pub fn now() -> String {
    text(&ZonedDateTime::now())
}

fn text(time: &ZonedDateTime) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%S%.3f%:z").to_string()
}

/// The local time for the name of a file. It has only signs that all file
/// systems permit, and the names are in the sequence of the time.
pub fn file_name() -> String {
    ZonedDateTime::now()
        .strftime("%Y-%m-%d-%H%M%S-%3f")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_has_its_offset() {
        let time: ZonedDateTime = "2027-01-02T12:05:09.0074-03:00[America/Sao_Paulo]"
            .parse()
            .unwrap();
        assert_eq!(text(&time), "2027-01-02T12:05:09.007-03:00");
    }

    #[test]
    fn a_file_name_has_only_permitted_signs() {
        let name = file_name();
        assert_eq!(name.len(), "2027-01-02-120509-007".len());
        assert!(
            name.bytes().all(|b| b.is_ascii_digit() || b == b'-'),
            "{name}"
        );
    }
}
