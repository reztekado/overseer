// SPDX-License-Identifier: AGPL-3.0-only

//! The ID3 tags of HLS. They have the song titles, and the time of a segment.

use overseer_net::clean_text;

use super::Title;
use crate::mp3::tag_size;

/// The owner of the frame that has the time of a segment. RFC 8216 gives it.
const TIME: &[u8] = b"com.apple.streaming.transportStreamTimestamp\0";

/// A frame of a tag: its name and its data.
type Frame<'a> = (&'a [u8], &'a [u8]);

/// The frames of a tag of the version 2.3 or 2.4. Older tags are not permitted.
fn frames(tag: &[u8]) -> Vec<Frame<'_>> {
    let mut frames = Vec::new();
    let (Some(header), Some(size)) = (tag.first_chunk::<10>(), tag_size(tag)) else {
        return frames;
    };
    let version = header[3];
    if !header.starts_with(b"ID3") || !(3..=4).contains(&version) {
        return frames;
    }
    let number = |data: &[u8], bits: u32| {
        let bytes = data.iter().take(4);
        bytes.fold(0_usize, |sum, byte| sum << bits | usize::from(*byte))
    };
    let mut data = &tag[10..size.min(tag.len())];
    // An additional header has no use here.
    if tag[5] & 0x40 != 0 && data.len() >= 4 {
        let skip = if version == 4 {
            number(data, 7)
        } else {
            number(data, 8).saturating_add(4)
        };
        data = data.get(skip..).unwrap_or_default();
    }
    while let Some((header, rest)) = data.split_first_chunk::<10>() {
        let size = number(&header[4..8], if version == 4 { 7 } else { 8 });
        // Zeros fill the end of the tag.
        if header[0] == 0 || size > rest.len() {
            break;
        }
        frames.push((&data[..4], &rest[..size]));
        data = &rest[size..];
    }
    frames
}

/// The time of the segment, in seconds.
pub fn time(tag: &[u8]) -> Option<f64> {
    frames(tag).iter().find_map(|(name, data)| {
        let data = data
            .strip_prefix(TIME)
            .filter(|_| *name == b"PRIV".as_slice())?;
        let time = u64::from_be_bytes(*data.first_chunk::<8>()?);
        Some((time & 0x1_ffff_ffff) as f64 / super::ts::CLOCK)
    })
}

/// The title and the artist. Gives `None` if the tag has no text.
pub fn title(tag: &[u8]) -> Option<Title> {
    let (mut song, mut artist) = (None, None);
    let mut all = Vec::new();
    for (name, data) in frames(tag) {
        if name[0] != b'T' {
            continue;
        }
        let text = text(data);
        if text.is_empty() {
            continue;
        }
        match name {
            b"TIT2" => song = Some(text.clone()),
            b"TPE1" => artist = Some(text.clone()),
            _ => {}
        }
        all.push(format!("{}='{text}';", clean_text(name)));
    }
    // The same sequence as in the titles of Icecast.
    let title = match (artist, song) {
        (Some(artist), Some(song)) => Some(format!("{artist} - {song}")),
        (artist, song) => song.or(artist),
    };
    (!all.is_empty()).then(|| Title {
        title,
        url: None,
        text: all.concat(),
    })
}

/// Reads a text. Its first byte is the type of the characters.
fn text(data: &[u8]) -> String {
    let Some((kind, data)) = data.split_first() else {
        return String::new();
    };
    let text = match (kind, data) {
        (1, [0xff, 0xfe, data @ ..]) => wide(data, u16::from_le_bytes),
        (1, [0xfe, 0xff, data @ ..]) | (1 | 2, data) => wide(data, u16::from_be_bytes),
        _ => return clean_text(until_zero(data)),
    };
    clean_text(until_zero(text.as_bytes()))
}

fn wide(data: &[u8], number: fn([u8; 2]) -> u16) -> String {
    let (pairs, _) = data.as_chunks::<2>();
    let numbers = pairs.iter().map(|pair| number(*pair));
    char::decode_utf16(numbers)
        .map(|character| character.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// A text can have more than one value, with a zero between them.
fn until_zero(data: &[u8]) -> &[u8] {
    data.split(|byte| *byte == 0).next().unwrap_or_default()
}

#[cfg(test)]
pub mod tests {
    use super::{TIME, time, title};

    /// Makes a tag of the version 2.4.
    pub fn tag(frames: &[(&str, &[u8])]) -> Vec<u8> {
        let size = |size: usize| [0, 0, (size >> 7) as u8, (size & 127) as u8];
        let mut data = Vec::new();
        for (name, value) in frames {
            data.extend_from_slice(name.as_bytes());
            data.extend(size(value.len()));
            data.extend([0, 0]);
            data.extend_from_slice(value);
        }
        [b"ID3\x04\0\0".as_slice(), &size(data.len()), &data].concat()
    }

    #[test]
    fn reads_the_time() {
        let value = [TIME, &900_000_u64.to_be_bytes()].concat();
        let data = tag(&[("TIT2", b"\x03Song"), ("PRIV", &value)]);
        assert_eq!(time(&data), Some(10.0));
        assert_eq!(time(&tag(&[("PRIV", b"other\0\0\0\0\0\0\0\0\x01")])), None);
    }

    #[test]
    fn reads_titles() {
        let data = tag(&[
            ("TIT2", b"\x01\xff\xfeC\0\xe3\0o\0"),
            ("TPE1", b"\x03Artist\0Other\x1b"),
            ("TALB", b"\0Album \xe7"),
        ]);
        let result = title(&data).unwrap();
        assert_eq!(result.title.as_deref(), Some("Artist - Cão"));
        assert_eq!(result.text, "TIT2='Cão';TPE1='Artist';TALB='Album ç';");
        let result = title(&tag(&[("TIT2", b"\x02\0A"), ("TPE1", b"\0")])).unwrap();
        assert_eq!(result.title.as_deref(), Some("A"));
        assert_eq!(title(&tag(&[("PRIV", b"a\0b")])), None);
    }

    #[test]
    fn a_damaged_tag_has_no_effect() {
        let data = tag(&[("TIT2", b"\x03Song"), ("TPE1", b"\x03Artist")]);
        for position in 0..data.len() {
            for value in [0, 0x40, 0x7f, 0xff] {
                let mut data = data.clone();
                data[position] = value;
                title(&data);
                time(&data[..position]);
            }
        }
    }
}
