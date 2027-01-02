// SPDX-License-Identifier: AGPL-3.0-only

//! The playlists of HLS, which RFC 8216 describes.
//!
//! A master playlist has the addresses of the variants: the same programme with
//! different bit rates. A media playlist has the addresses of the segments, which
//! are files with some seconds of audio. overseer ignores the tags that it does
//! not know, as the standard demands.

use std::ops::Range;

use overseer_net::clean_text;

/// The mark of a playlist of HLS. A usual M3U playlist does not have such tags.
pub const MARK: &str = "#EXT-X-";

/// A longer segment is not usual. It shows an error.
const LONGEST: f64 = 24.0 * 3600.0;

/// The largest target duration, in seconds.
const LARGEST_TARGET: u64 = 3600;

/// The largest number of variants, of separate audio files, and of audio versions
/// in a master playlist. A station has much fewer. The limit protects the memory
/// and the processor.
const ENTRIES: usize = 500;

/// The contents of a playlist.
#[derive(Clone, Debug, PartialEq)]
pub enum Hls {
    Master(Vec<Entry>),
    Media(Media),
}

/// One audio version in a master playlist: a variant, or one of the separate audio
/// files of a variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The address of the media playlist with the audio. It can be relative.
    pub address: String,
    pub bit_rate: u64,
    pub average_bit_rate: Option<u64>,
    pub codecs: Option<String>,
    /// The name of the separate audio, if the variant has one.
    pub audio_name: Option<String>,
    pub language: Option<String>,
    pub channels: Option<String>,
    /// False if the variant has other audio that the station prefers.
    pub preferred: bool,
    /// The address also gives video.
    pub video: bool,
}

/// A media playlist.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub version: u32,
    /// The longest duration of a segment, in seconds.
    pub target: u64,
    /// The number of the first segment.
    pub first: u64,
    /// There will be no more segments.
    pub end: bool,
    pub segments: Vec<Part>,
}

/// One segment in a media playlist.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub address: String,
    pub range: Option<Range<u64>>,
    /// The declared duration.
    pub seconds: f64,
    pub title: Option<String>,
    pub date: Option<String>,
    pub discontinuity: bool,
    /// The data that the decoder needs before the segment.
    pub map: Option<Map>,
    pub encrypted: bool,
}

/// The address of the data that the decoder needs before a segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Map {
    pub address: String,
    pub range: Option<Range<u64>>,
}

impl Media {
    /// The number after the last segment.
    pub fn after(&self) -> u64 {
        self.first.saturating_add(self.segments.len() as u64)
    }

    /// The segment with this number.
    pub fn get(&self, number: u64) -> Option<&Part> {
        let index = number.checked_sub(self.first)?;
        self.segments.get(usize::try_from(index).ok()?)
    }

    /// The number of the segment where a player starts. In a live stream, this
    /// segment starts three target durations before the end, or more.
    pub fn start(&self) -> u64 {
        if self.end {
            return self.first;
        }
        let mut seconds = 0.0;
        let before = self.segments.iter().rposition(|segment| {
            seconds += segment.seconds;
            seconds >= 3.0 * self.target as f64
        });
        self.first.saturating_add(before.unwrap_or(0) as u64)
    }
}

/// Reads a playlist. Gives `None` if it does not obey the standard, and overseer
/// cannot know its meaning.
pub fn read(text: &str) -> Option<Hls> {
    let master = ["#EXT-X-STREAM-INF:", "#EXT-X-MEDIA:"];
    if text
        .lines()
        .any(|line| master.iter().any(|tag| line.trim().starts_with(tag)))
    {
        read_master(text).map(Hls::Master)
    } else {
        read_media(text).map(Hls::Media)
    }
}

fn read_master(text: &str) -> Option<Vec<Entry>> {
    /// A separate version of the audio, in a group with a name.
    struct Audio<'a> {
        group: &'a str,
        name: &'a str,
        language: Option<&'a str>,
        channels: Option<&'a str>,
        address: Option<&'a str>,
        default: bool,
    }
    let lines = || text.lines().map(str::trim);
    // The groups can come after the variants.
    let audio: Vec<_> = lines()
        .filter_map(|line| line.strip_prefix("#EXT-X-MEDIA:"))
        .filter(|list| attribute(list, "TYPE") == Some("AUDIO"))
        .filter_map(|list| {
            Some(Audio {
                group: attribute(list, "GROUP-ID")?,
                name: attribute(list, "NAME").unwrap_or_default(),
                language: attribute(list, "LANGUAGE"),
                channels: attribute(list, "CHANNELS"),
                address: attribute(list, "URI"),
                default: attribute(list, "DEFAULT") == Some("YES"),
            })
        })
        .take(ENTRIES)
        .collect();
    let mut entries: Vec<Entry> = Vec::new();
    // Many variants with video can use the same audio. Then the lowest bit rate
    // is the nearest to that of the audio.
    let mut add = |entry: Entry| {
        let same = |known: &Entry| known.address == entry.address;
        match entries.iter().position(same) {
            Some(index) => {
                let known = &mut entries[index];
                let preferred = known.preferred || entry.preferred;
                if entry.bit_rate < known.bit_rate {
                    *known = entry;
                }
                known.preferred = preferred;
            }
            None if entries.len() < ENTRIES => entries.push(entry),
            _ => {}
        }
    };
    let mut variant = None;
    let mut count = 0;
    for line in lines().filter(|line| !line.is_empty()) {
        if let Some(list) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            variant = Some(list);
        } else if !line.starts_with('#')
            && let Some(list) = variant.take()
        {
            count += 1;
            if count > ENTRIES {
                break;
            }
            let codecs = attribute(list, "CODECS");
            let entry = Entry {
                address: line.to_owned(),
                bit_rate: attribute(list, "BANDWIDTH")?.parse().ok()?,
                average_bit_rate: attribute(list, "AVERAGE-BANDWIDTH")
                    .and_then(|value| value.parse().ok()),
                codecs: codecs.map(|codecs| clean_text(codecs.as_bytes())),
                audio_name: None,
                language: None,
                channels: None,
                preferred: true,
                video: attribute(list, "RESOLUTION").is_some() || codecs.is_some_and(has_video),
            };
            let group = attribute(list, "AUDIO");
            let in_group = || audio.iter().filter(|audio| Some(audio.group) == group);
            let preferred = in_group().position(|audio| audio.default).unwrap_or(0);
            for (number, audio) in in_group().enumerate() {
                let text = |text: &str| clean_text(text.as_bytes());
                let mut entry = Entry {
                    audio_name: Some(text(audio.name)),
                    language: audio.language.map(text),
                    channels: audio.channels.map(text),
                    preferred: number == preferred,
                    ..entry.clone()
                };
                // Without an address, the audio is in the variant itself.
                if let Some(address) = audio.address {
                    entry.address = address.to_owned();
                    entry.video = false;
                }
                add(entry);
            }
            if in_group().next().is_none() {
                add(entry);
            }
        }
    }
    (!entries.is_empty()).then_some(entries)
}

fn has_video(codecs: &str) -> bool {
    const VIDEO: [&str; 8] = ["avc", "hvc", "hev", "dvh", "vp09", "vp08", "av01", "mp4v"];
    codecs
        .split(',')
        .any(|codec| VIDEO.iter().any(|video| codec.trim().starts_with(video)))
}

fn read_media(text: &str) -> Option<Media> {
    let mut media = Media {
        version: 1,
        ..Media::default()
    };
    let mut target = None;
    let (mut seconds, mut title, mut date) = (None, None, None);
    let (mut range, mut discontinuity) = (None, false);
    let (mut map, mut encrypted) = (None, false);
    for line in text.lines().map(str::trim) {
        let (tag, value) = line.split_once(':').unwrap_or((line, ""));
        match tag {
            "#EXT-X-VERSION" => media.version = value.parse().ok()?,
            "#EXT-X-TARGETDURATION" => {
                // Some servers write a decimal number, which is not correct.
                let value: f64 = value.parse().ok()?;
                target = Some(value.ceil() as u64).filter(|value| *value <= LARGEST_TARGET);
            }
            "#EXT-X-MEDIA-SEQUENCE" => media.first = value.parse().ok()?,
            "#EXT-X-ENDLIST" => media.end = true,
            "#EXT-X-DISCONTINUITY" => discontinuity = true,
            "#EXT-X-PROGRAM-DATE-TIME" => date = Some(clean_text(value.as_bytes())),
            "#EXT-X-KEY" => encrypted = attribute(value, "METHOD") != Some("NONE"),
            "#EXT-X-MAP" => {
                map = Some(Map {
                    address: attribute(value, "URI")?.to_owned(),
                    range: match attribute(value, "BYTERANGE") {
                        Some(range) => Some(read_range(range, Some(0))?),
                        None => None,
                    },
                });
            }
            "#EXT-X-BYTERANGE" => range = Some(value.to_owned()),
            "#EXTINF" => {
                let (duration, text) = value.split_once(',').unwrap_or((value, ""));
                let duration: f64 = duration.trim().parse().ok()?;
                seconds = Some(duration).filter(|seconds| (0.0..=LONGEST).contains(seconds));
                title = Some(clean_text(text.as_bytes())).filter(|text| !text.is_empty());
            }
            _ if line.is_empty() || line.starts_with('#') => {}
            _ => {
                let range = match range.take() {
                    Some(range) => {
                        // Without a start, it comes directly after the last one.
                        let before = media.segments.last();
                        let start = before
                            .filter(|before| before.address == line)
                            .and_then(|before| before.range.as_ref())
                            .map(|range| range.end);
                        Some(read_range(&range, start)?)
                    }
                    None => None,
                };
                media.segments.push(Part {
                    address: line.to_owned(),
                    range,
                    seconds: seconds.take()?,
                    title: title.take(),
                    date: date.take(),
                    discontinuity: std::mem::take(&mut discontinuity),
                    map: map.clone(),
                    encrypted,
                });
            }
        }
    }
    media.target = target?;
    // This also makes sure that the numbers have no overflow.
    media.first.checked_add(media.segments.len() as u64)?;
    Some(media)
}

/// Reads `length@start`.
fn read_range(text: &str, start: Option<u64>) -> Option<Range<u64>> {
    let (length, start) = match text.split_once('@') {
        Some((length, start)) => (length, start.parse().ok()?),
        None => (text, start?),
    };
    let length: u64 = length.parse().ok()?;
    (length > 0).then_some(start..start.checked_add(length)?)
}

/// The value of an attribute, without its quotation marks.
fn attribute<'a>(list: &'a str, wanted: &str) -> Option<&'a str> {
    let mut rest = list;
    loop {
        let (name, value) = rest.split_once('=')?;
        let end;
        let result = if let Some(text) = value.strip_prefix('"') {
            let (text, after) = text.split_once('"')?;
            end = after.split_once(',').map(|(_, after)| after);
            text
        } else {
            let (text, after) = match value.split_once(',') {
                Some((text, after)) => (text, Some(after)),
                None => (value, None),
            };
            end = after;
            text.trim()
        };
        if name.trim() == wanted {
            return Some(result);
        }
        rest = end?;
    }
}

#[cfg(test)]
mod tests {
    use super::{Hls, Map, Media, attribute, read};

    fn media(text: &str) -> Media {
        match read(text) {
            Some(Hls::Media(media)) => media,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_attributes() {
        let list = r#"BANDWIDTH=64000,CODECS="mp4a.40.5,avc1",NAME="a=b", AUDIO="x",LAST=1"#;
        for (name, value) in [
            ("BANDWIDTH", Some("64000")),
            ("CODECS", Some("mp4a.40.5,avc1")),
            ("NAME", Some("a=b")),
            ("AUDIO", Some("x")),
            ("LAST", Some("1")),
            ("WIDTH", None),
        ] {
            assert_eq!(attribute(list, name), value, "{name}");
        }
        assert_eq!(attribute("A=\"open", "A"), None);
    }

    #[test]
    fn reads_a_master_playlist() {
        let text = "#EXTM3U\r\n\
            #EXT-X-STREAM-INF:BANDWIDTH=64000,AVERAGE-BANDWIDTH=60000,CODECS=\"mp4a.40.5\"\r\n\
            low/list.m3u8\r\n\
            #EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"avc1.4d,mp4a.40.2\"\r\n\
            video.m3u8\r\n\
            #EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=640x360,AUDIO=\"a\"\r\n\
            video.m3u8\r\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"One\",URI=\"one.m3u8\"\r\n\
            #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Two\",LANGUAGE=\"pt\",CHANNELS=\"2\",\
            DEFAULT=YES,URI=\"two.m3u8\"\r\n\
            #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=320x180,AUDIO=\"a\"\r\n\
            small.m3u8\r\n";
        let Some(Hls::Master(entries)) = read(text) else {
            panic!();
        };
        assert_eq!(entries[0].address, "low/list.m3u8");
        assert_eq!(entries[0].bit_rate, 64_000);
        assert_eq!(entries[0].average_bit_rate, Some(60_000));
        assert_eq!(entries[0].codecs.as_deref(), Some("mp4a.40.5"));
        assert!(!entries[0].video && entries[1].video && !entries[2].video);
        assert_eq!(entries[2].address, "one.m3u8");
        assert_eq!(entries[3].address, "two.m3u8");
        assert_eq!(entries[3].audio_name.as_deref(), Some("Two"));
        assert_eq!(entries[3].language.as_deref(), Some("pt"));
        assert_eq!(entries[3].channels.as_deref(), Some("2"));
        assert!(!entries[2].preferred && entries[3].preferred);
        // Two variants use the same audio.
        assert_eq!(entries[3].bit_rate, 800_000);
        assert_eq!(entries.len(), 4);
    }

    #[test]
    fn limits_the_size_of_a_master_playlist() {
        let audio = (0..1000)
            .map(|n| format!("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"{n}\",URI=\"{n}\"\n"));
        let variants =
            (0..1000).map(|n| format!("#EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\nv{n}\n"));
        let Some(Hls::Master(entries)) = read(&audio.chain(variants).collect::<String>()) else {
            panic!();
        };
        assert_eq!(entries.len(), super::ENTRIES);
    }

    #[test]
    fn reads_a_media_playlist() {
        let list = media(
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:41\n\
             #EXT-X-UNKNOWN:1\n#EXT-X-MAP:URI=\"init.mp4\",BYTERANGE=\"100@5\"\n\
             #EXTINF:5.9,Song, with a comma\n#EXT-X-BYTERANGE:1000@100\na.mp4\n\
             #EXTINF:6\n#EXT-X-BYTERANGE:500\na.mp4\n\
             #EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n\
             #EXT-X-PROGRAM-DATE-TIME:2027-01-02T12:00:00Z\n#EXTINF:6,\nb.mp4\n\
             #EXT-X-KEY:METHOD=NONE\n#EXTINF:6,\nc.mp4\n",
        );
        assert_eq!((list.version, list.target, list.first), (7, 6, 41));
        assert_eq!((list.after(), list.end), (45, false));
        let [a, b, c, d] = list.segments.as_slice() else {
            panic!();
        };
        assert_eq!(a.title.as_deref(), Some("Song, with a comma"));
        assert_eq!((a.range.clone(), a.seconds), (Some(100..1100), 5.9));
        assert_eq!((b.range.clone(), b.title.clone()), (Some(1100..1600), None));
        let map = Map {
            address: "init.mp4".to_owned(),
            range: Some(5..105),
        };
        assert_eq!(d.map, Some(map));
        assert!(!b.discontinuity && c.discontinuity && !d.discontinuity);
        assert!(!b.encrypted && c.encrypted && !d.encrypted);
        assert_eq!(c.date.as_deref(), Some("2027-01-02T12:00:00Z"));
        assert_eq!(list.get(43), Some(c));
        assert_eq!((list.get(40), list.get(45)), (None, None));
    }

    #[test]
    fn starts_near_the_end_of_a_live_stream() {
        let head = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:10\n";
        let part = "#EXTINF:6,\na\n";
        let start = |count, end| media(&format!("{head}{}{end}", part.repeat(count))).start();
        assert_eq!(start(10, ""), 17);
        assert_eq!(start(2, ""), 10);
        assert_eq!(start(0, ""), 10);
        assert_eq!(start(10, "#EXT-X-ENDLIST"), 10);
    }

    #[test]
    fn refuses_incorrect_playlists() {
        for text in [
            "#EXT-X-VERSION:3\n#EXTINF:6,\na\n",
            "#EXT-X-TARGETDURATION:6\na\n",
            "#EXT-X-TARGETDURATION:6\n#EXTINF:x,\na\n",
            "#EXT-X-TARGETDURATION:6\n#EXTINF:-1,\na\n",
            "#EXT-X-TARGETDURATION:6\n#EXTINF:NaN,\na\n",
            "#EXT-X-TARGETDURATION:99999999\n#EXTINF:6,\na\n",
            "#EXT-X-TARGETDURATION:6\n#EXTINF:6,\n#EXT-X-BYTERANGE:10\na\n",
            "#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:18446744073709551615\n#EXTINF:6,\na\n",
            "#EXT-X-STREAM-INF:CODECS=\"a\"\na\n",
            "#EXT-X-STREAM-INF:BANDWIDTH=1\n",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
