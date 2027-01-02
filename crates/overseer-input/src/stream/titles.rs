// SPDX-License-Identifier: AGPL-3.0-only

//! The song titles between the audio data.
//!
//! The server puts a block of text after each constant number of audio bytes.
//! The first byte of the block gives its length, as a multiple of 16 bytes.
//! These blocks are not a part of the audio, and would damage it.

use overseer_net::{Bytes, clean_text};

/// A larger distance between two blocks is not usual. It shows an error.
const LARGEST_INTERVAL: usize = 1 << 24;

/// The largest entry of the tags that is a text, in bytes, and the largest number
/// of entries.
const LARGEST_TAG: usize = 4096;
const MOST_TAGS: usize = 100;

/// The data that the station sends about the current song.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Title {
    /// The title of the song, frequently with the artist. It is empty if the
    /// station sends an empty title, and `None` if the title is missing.
    pub title: Option<String>,
    /// An address that belongs to the song.
    pub url: Option<String>,
    /// All the values, also those that the station adds itself.
    pub text: String,
}

impl Title {
    fn read(block: &[u8]) -> Self {
        let end = block.iter().rposition(|byte| *byte != 0);
        let block = &block[..end.map_or(0, |end| end + 1)];
        Self {
            title: value(block, b"StreamTitle='"),
            url: value(block, b"StreamUrl='"),
            text: clean_text(block),
        }
    }

    /// Reads the tags of an Ogg or FLAC stream (Vorbis comments). Gives `None`
    /// if they are damaged.
    pub(super) fn from_tags(data: &[u8]) -> Option<Self> {
        // The name of the encoder program comes first.
        let (_, data) = entry(data)?;
        let (count, mut data) = data.split_first_chunk()?;
        let count = u32::from_le_bytes(*count);
        let (mut artists, mut titles, mut all) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..count {
            let (entry, rest) = entry(data)?;
            data = rest;
            // Larger entries are usually pictures.
            if entry.len() > LARGEST_TAG || all.len() == MOST_TAGS {
                continue;
            }
            let text = clean_text(entry);
            if let Some((name, value)) = text.split_once('=') {
                if name.eq_ignore_ascii_case("ARTIST") {
                    artists.push(value.to_owned());
                } else if name.eq_ignore_ascii_case("TITLE") {
                    titles.push(value.to_owned());
                }
            }
            all.push(text);
        }
        artists.retain(|artist| !artist.is_empty());
        let title = (!titles.is_empty()).then(|| {
            let title = titles.join(", ");
            if artists.is_empty() {
                title
            } else {
                format!("{} - {title}", artists.join(", "))
            }
        });
        Some(Self {
            title,
            url: None,
            text: all.join("; "),
        })
    }
}

/// Divides the data into the first entry, which starts with its size, and the
/// remaining data.
fn entry(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (size, data) = data.split_first_chunk()?;
    data.split_at_checked(u32::from_le_bytes(*size) as usize)
}

/// The value after this name. The value can contain the character `'`, and the
/// station does not mark it. Thus the value ends only where the text ends, or
/// where a different name starts.
fn value(block: &[u8], name: &[u8]) -> Option<String> {
    let start = find(block, name)? + name.len();
    let data = &block[start..];
    let mut end = data.len();
    let mut position = 0;
    while let Some(found) = find(&data[position..], b"';") {
        let next = position + found + 2;
        let rest = data[next..].trim_ascii_start();
        let letters = rest
            .iter()
            .take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_')
            .count();
        if rest.is_empty() || (letters > 0 && rest[letters..].starts_with(b"='")) {
            end = next - 2;
            break;
        }
        position = next;
    }
    Some(clean_text(&data[..end]))
}

fn find(data: &[u8], text: &[u8]) -> Option<usize> {
    data.windows(text.len()).position(|part| part == text)
}

/// A part of the stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Audio data without the blocks.
    Audio(Bytes),
    /// A block with a text.
    Title(Title),
    /// A block that does not contain the usual text. The position of the blocks
    /// is possibly incorrect, and the audio is then damaged.
    Unknown,
}

/// Divides the data of a server into audio and titles.
#[derive(Clone, Debug)]
pub struct Splitter {
    /// The number of audio bytes between two blocks, or `None` if there are no
    /// blocks.
    interval: Option<usize>,
    /// The number of audio bytes until the next block.
    audio: usize,
    /// The remaining bytes of the current block.
    missing: usize,
    block: Vec<u8>,
}

impl Splitter {
    /// `interval` is the header `icy-metaint` of the server. Gives `None` if its
    /// value is not correct.
    pub fn new(interval: Option<&str>) -> Option<Self> {
        let interval = match interval {
            None => None,
            Some(text) => match text.trim().parse().ok()? {
                0 => None,
                interval if interval <= LARGEST_INTERVAL => Some(interval),
                _ => return None,
            },
        };
        Some(Self {
            interval,
            audio: interval.unwrap_or(0),
            missing: 0,
            block: Vec::new(),
        })
    }

    /// The number of audio bytes between two blocks.
    pub fn interval(&self) -> Option<usize> {
        self.interval
    }

    /// Takes the next part from the start of the data. Gives `None` if there is
    /// no complete part.
    pub fn next(&mut self, data: &mut Bytes) -> Option<Part> {
        let Some(interval) = self.interval else {
            return (!data.is_empty()).then(|| Part::Audio(std::mem::take(data)));
        };
        loop {
            if data.is_empty() {
                return None;
            }
            if self.missing > 0 {
                let part = data.split_to(self.missing.min(data.len()));
                self.block.extend_from_slice(&part);
                self.missing -= part.len();
                if self.missing > 0 {
                    return None;
                }
                let block = std::mem::take(&mut self.block);
                let title = Title::read(&block);
                // An empty block is not usual, but it is no error.
                let known = title.text.is_empty() || title.text.contains("='");
                return Some(if known {
                    Part::Title(title)
                } else {
                    Part::Unknown
                });
            }
            if self.audio > 0 {
                let part = data.split_to(self.audio.min(data.len()));
                self.audio -= part.len();
                return Some(Part::Audio(part));
            }
            self.missing = usize::from(data.split_to(1)[0]) * 16;
            self.audio = interval;
        }
    }
}

#[cfg(test)]
mod tests {
    use overseer_net::Bytes;

    use super::{Part, Splitter, Title};

    fn block(text: &[u8]) -> Vec<u8> {
        let size = text.len().div_ceil(16);
        let mut block = vec![size as u8];
        block.extend_from_slice(text);
        block.resize(1 + 16 * size, 0);
        block
    }

    fn title(text: &[u8]) -> Title {
        Title::read(&block(text)[1..])
    }

    #[test]
    fn reads_titles() {
        let result = title(b"StreamTitle='It's; a 'song'; (live)';StreamUrl='http://a/';");
        assert_eq!(result.title.unwrap(), "It's; a 'song'; (live)");
        assert_eq!(result.url.unwrap(), "http://a/");
        let result = title(b"StreamTitle='Can\xe7\xe3o\x1b[2J';");
        assert_eq!(result.title.unwrap(), "Canção [2J");
        assert_eq!(result.url, None);
        assert_eq!(title(b"StreamTitle='';").title.unwrap(), "");
        // The server cut the text at its maximum length.
        assert_eq!(title(b"StreamTitle='Long").title.unwrap(), "Long");
        let result = title(b"StreamTitle='a';adw_ad='true';StreamUrl='';");
        assert_eq!(result.title.unwrap(), "a");
        assert!(result.text.contains("adw_ad='true'"));
    }

    #[test]
    fn divides_the_data_at_each_position() {
        let audio: Vec<u8> = (0..1000_u32).map(|n| (n % 251) as u8).collect();
        let long = [b"StreamTitle='".as_slice(), &[b'x'; 4000], b"';"].concat();
        let blocks: [&[u8]; 4] = [b"StreamTitle='One';", b"", &long, b"no usual text"];
        let mut stream = Vec::new();
        for (number, part) in audio.chunks(100).enumerate() {
            stream.extend_from_slice(part);
            stream.extend(block(blocks.get(number).copied().unwrap_or_default()));
        }
        for size in [1, 7, 100, 101, 1460, stream.len()] {
            let mut splitter = Splitter::new(Some("100")).unwrap();
            let (mut result, mut others) = (Vec::new(), Vec::new());
            for data in stream.chunks(size) {
                let mut data = Bytes::copy_from_slice(data);
                while let Some(part) = splitter.next(&mut data) {
                    match part {
                        Part::Audio(part) => result.extend_from_slice(&part),
                        Part::Title(title) => others.push(title.title.unwrap().len()),
                        Part::Unknown => others.push(0),
                    }
                }
                assert!(data.is_empty());
            }
            assert!(result == audio, "blocks of {size} bytes");
            assert_eq!(others, [3, 4000, 0]);
        }
    }

    #[test]
    fn examines_the_interval() {
        for (text, interval) in [
            (None, None),
            (Some("0"), None),
            (Some(" 8192 "), Some(8192)),
        ] {
            assert_eq!(Splitter::new(text).unwrap().interval(), interval);
        }
        for text in ["", "a", "-1", "16777217"] {
            assert!(Splitter::new(Some(text)).is_none(), "{text}");
        }
        let mut data = Bytes::from_static(b"abc");
        let part = Splitter::new(None).unwrap().next(&mut data);
        assert_eq!(part, Some(Part::Audio(Bytes::from_static(b"abc"))));
    }

    #[test]
    fn reads_tags() {
        let tags = |entries: &[&[u8]]| {
            let mut data = vec![4, 0, 0, 0];
            data.extend_from_slice(b"test");
            data.extend((entries.len() as u32).to_le_bytes());
            for entry in entries {
                data.extend((entry.len() as u32).to_le_bytes());
                data.extend_from_slice(entry);
            }
            data
        };
        let picture = [b"METADATA_BLOCK_PICTURE=".as_slice(), &[b'A'; 10_000]].concat();
        let data = tags(&[
            b"title=A = B",
            &picture,
            b"ARTIST=One",
            b"artist=Two",
            b"none",
        ]);
        let title = Title::from_tags(&data).unwrap();
        assert_eq!(title.title.as_deref(), Some("One, Two - A = B"));
        assert_eq!(title.text, "title=A = B; ARTIST=One; artist=Two; none");
        for size in 0..data.len() {
            assert_eq!(Title::from_tags(&data[..size]), None);
        }
        let empty = Title::from_tags(&tags(&[])).unwrap();
        assert_eq!(empty, Title::default());
        // A count that is not correct must not use much memory.
        assert_eq!(Title::from_tags(&[0, 0, 0, 0, 255, 255, 255, 255]), None);
    }
}
