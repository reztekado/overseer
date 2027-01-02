// SPDX-License-Identifier: AGPL-3.0-only

//! Texts from a server.

/// Makes a text that is safe to show. Stream servers use UTF-8 or Latin-1, and
/// they do not tell which one.
///
/// Control characters become spaces, because they could send commands to the
/// terminal. The marks that change the direction of the text become spaces too.
pub fn clean_text(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().copied().map(char::from).collect(),
    };
    let text: String = text
        .chars()
        .map(|c| match c {
            '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::clean_text;

    #[test]
    fn reads_the_two_encodings() {
        assert_eq!(clean_text("Canção".as_bytes()), "Canção");
        assert_eq!(clean_text(b"Can\xe7\xe3o "), "Canção");
    }

    #[test]
    fn removes_commands_for_the_terminal() {
        assert_eq!(clean_text(b"\x1b[2Ja\0\r\nb\x9b"), "[2Ja   b");
        assert_eq!(clean_text("a\u{202e}b".as_bytes()), "a b");
    }
}
