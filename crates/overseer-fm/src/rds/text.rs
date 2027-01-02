// SPDX-License-Identifier: AGPL-3.0-only

//! The texts of RDS: the characters, and the segments that make a text.

/// The characters from 0x80 to 0xFE, from the standard IEC 62106-4.
const HIGH: &str = concat!(
    "áàéèíìóòúùÑÇŞß¡Ĳ",
    "âäêëîïôöûüñçşğıĳ",
    "ªα©‰Ğěňőπ€£$←↑→↓",
    "º¹²³±İńűµ¿÷°¼½¾§",
    "ÁÀÉÈÍÌÓÒÚÙŘČŠŽĐĿ",
    "ÂÄÊËÎÏÔÖÛÜřčšžđŀ",
    "ÃÅÆŒŷÝÕØÞŊŔĆŚŹŦð",
    "ãåæœŵýõøþŋŕćśźŧ",
);

/// The end of a text that does not use all its segments.
const END: u8 = 0x0D;

/// Changes a byte of the basic RDS character set. A character that does not exist
/// becomes a space, as the standard asks for.
fn character(byte: u8) -> char {
    match byte {
        0x0A => '\n',
        0x24 => '¤',
        0x5E => '―',
        0x60 => '‖',
        0x7E => '¯',
        0x20..=0x7D => char::from(byte),
        0x80..=0xFF => HIGH.chars().nth(usize::from(byte - 0x80)).unwrap_or(' '),
        _ => ' ',
    }
}

/// How the bytes of a text become characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    Basic,
    Utf8,
    /// Two bytes for each character, the high byte first.
    Ucs2,
}

impl Coding {
    /// All the characters, without a change at the end.
    fn characters(self, bytes: &[u8]) -> String {
        match self {
            Self::Basic => bytes.iter().copied().map(character).collect(),
            Self::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Self::Ucs2 => {
                let units = bytes.as_chunks::<2>().0;
                let units = units.iter().map(|&unit| u16::from_be_bytes(unit));
                char::decode_utf16(units)
                    .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect()
            }
        }
    }
}

/// Collects the segments of a text. It gives a text only when it is complete, and
/// never a mix of two texts.
#[derive(Clone, Debug)]
pub struct Segments {
    bytes: Vec<u8>,
    /// The bytes of one segment.
    size: usize,
    /// One bit for each segment that it has.
    present: u32,
    /// If the text can be shorter than all the segments.
    can_end: bool,
    /// How frequently the first segment came again, while the text was the same.
    repeats: u32,
}

impl Segments {
    /// For a text with this number of segments (32 maximum) and bytes in each one.
    pub fn new(count: usize, size: usize, can_end: bool) -> Self {
        Self {
            bytes: vec![0; count * size],
            size,
            present: 0,
            can_end,
            repeats: 0,
        }
    }

    /// Discards all the segments, because a new text starts.
    pub fn clear(&mut self) {
        self.present = 0;
        self.repeats = 0;
    }

    /// Adds a segment. If the text is complete, the result is the full text.
    pub fn add(&mut self, number: usize, bytes: &[u8], coding: Coding) -> Option<String> {
        let place = &mut self.bytes[number * self.size..][..self.size];
        let is_present = self.present >> number & 1 == 1;
        if is_present && *place != *bytes {
            // This is a different text.
            self.present = 0;
            self.repeats = 0;
        } else if is_present && number == 0 {
            self.repeats += 1;
        }
        place.copy_from_slice(bytes);
        self.present |= 1 << number;

        let count = self.present.trailing_ones() as usize;
        let text = &self.bytes[..count * self.size];
        if self.can_end {
            let end = match coding {
                Coding::Ucs2 => text
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .position(|unit| *unit == [0, END])
                    .map(|n| 2 * n),
                _ => text.iter().position(|&byte| byte == END),
            };
            if let Some(end) = end {
                return Some(coding.characters(&text[..end]));
            }
            // Some encoders do not send the end. Then the text is complete after the
            // same segments came three times.
            if self.repeats >= 2 && u64::from(self.present) == (1 << count) - 1 {
                return Some(coding.characters(text));
            }
        }
        (text.len() == self.bytes.len()).then(|| coding.characters(text))
    }
}

#[cfg(test)]
mod tests {
    use super::{Coding, HIGH, Segments, character};

    #[test]
    fn has_all_the_characters() {
        assert_eq!(HIGH.chars().count(), 127);
        for (byte, expected) in [
            (0x41, 'A'),
            (0x24, '¤'),
            (0xAB, '$'),
            (0x8F, 'Ĳ'),
            (0x9B, 'ç'),
            (0xB0, 'º'),
            (0xC0, 'Á'),
            (0xD0, 'Â'),
            (0xE0, 'Ã'),
            (0xE6, 'Õ'),
            (0xF0, 'ã'),
            (0xF6, 'õ'),
            (0xFE, 'ŧ'),
            (0xFF, ' '),
            (0x7F, ' '),
            (0x01, ' '),
        ] {
            assert_eq!(character(byte), expected, "{byte:#x}");
        }
    }

    fn add(segments: &mut Segments, number: usize, text: &[u8; 4]) -> Option<String> {
        segments.add(number, text, Coding::Basic)
    }

    #[test]
    fn a_text_is_complete_after_all_its_segments() {
        let mut segments = Segments::new(16, 4, true);
        assert_eq!(add(&mut segments, 1, b"D\rxx"), None);
        assert_eq!(add(&mut segments, 0, b"A BC").unwrap(), "A BCD");
        // A different text does not use the old segments.
        assert_eq!(add(&mut segments, 0, b"EFGH"), None);
        assert_eq!(add(&mut segments, 1, b"I\r  ").unwrap(), "EFGHI");
        // An empty text removes the text.
        assert_eq!(add(&mut segments, 0, b"\r   ").unwrap(), "");
    }

    #[test]
    fn a_text_without_an_end_needs_repetitions() {
        let mut segments = Segments::new(16, 4, true);
        for _ in 0..2 {
            assert_eq!(add(&mut segments, 0, b"ABCD"), None);
            assert_eq!(add(&mut segments, 1, b"EFGH"), None);
        }
        assert_eq!(add(&mut segments, 0, b"ABCD").unwrap(), "ABCDEFGH");
        // A missing segment.
        segments.clear();
        for _ in 0..5 {
            assert_eq!(add(&mut segments, 0, b"ABCD"), None);
            assert_eq!(add(&mut segments, 2, b"EFGH"), None);
        }
    }

    #[test]
    fn the_other_codings_are_correct() {
        let mut segments = Segments::new(8, 4, true);
        let utf8 = "São\r".as_bytes();
        assert_eq!(segments.add(0, &utf8[..4], Coding::Utf8), None);
        let text = segments.add(1, b"\r\r\r\r", Coding::Utf8);
        assert_eq!(text.unwrap(), "São");
        segments.clear();
        let text = segments.add(0, &[0, 0xE3, 0, 0x0D], Coding::Ucs2);
        assert_eq!(text.unwrap(), "ã");
    }
}
