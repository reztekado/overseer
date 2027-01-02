// SPDX-License-Identifier: AGPL-3.0-only

//! Reads the segments of an HLS stream, one after the other.

use std::fmt;
use std::ops::Range;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use overseer_net::{Address, Bytes, Client, Error, Response, Times};

use super::hls::{Entry, Map, Media, Part, read};
use super::playlist::media_type;
use super::reader::{End, Event, Fault, Item, START, read_playlist, send};
use super::{hls, id3};
use crate::mp3::tag_size;

/// The waits before the next attempts to load a segment.
const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];

/// The largest tag at the start of a segment. It can contain a picture.
const TAG: usize = 4 << 20;

/// A segment with a higher bit rate shows an error of the server, for example a
/// stream without an end. This is 64 Mbit/s.
const BYTES_PER_SECOND: f64 = 8e6;

/// One audio version of an HLS station. Usually the versions have different bit
/// rates, but they can also have different contents, for example languages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    /// The address of its playlist.
    pub address: Address,
    /// The largest bit rate that the station declares, in bit/s.
    pub bit_rate: u64,
    /// The average bit rate that the station declares, in bit/s.
    pub average_bit_rate: Option<u64>,
    /// The codecs that the station declares, for example `mp4a.40.2`.
    pub codecs: Option<String>,
    /// The name of the audio, if the station has separate audio.
    pub audio_name: Option<String>,
    /// The language of the separate audio, for example `pt-BR`.
    pub language: Option<String>,
    /// The number of channels of the separate audio, for example `2`.
    pub channels: Option<String>,
    /// False if this is separate audio, and the station prefers other audio of
    /// the same variant. Then the reader uses it only if the user selects it.
    pub preferred: bool,
    /// The data also contains video.
    pub video: bool,
}

/// What the playlists of an HLS station tell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Playlists {
    /// All the audio versions. It is empty if the address gives only one stream.
    pub variants: Vec<Variant>,
    /// The index of the variant that the reader uses.
    pub selected: Option<usize>,
    /// The longest duration of a segment that the station permits.
    pub target_duration: Duration,
    /// The version of the HLS protocol.
    pub version: u32,
    /// The stream has an end, and the reader reads it from its start.
    pub recording: bool,
}

/// A segment of an HLS stream: a file with some seconds of audio.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// The number in the playlist.
    pub number: u64,
    /// The address.
    pub address: Address,
    /// The duration that the playlist declares, in seconds.
    pub seconds: f64,
    /// The declared duration is longer than the target duration. This is an
    /// error of the station.
    pub too_long: bool,
    /// The text in the playlist. Some stations put the song title here.
    pub title: Option<String>,
    /// The date and the time that the playlist declares.
    pub date: Option<String>,
    /// The time in the tag at the start of the data, in seconds. Only segments
    /// without a container have it.
    pub time: Option<f64>,
    /// The station declares that this segment does not continue the last one.
    pub discontinuity: bool,
    /// Data is missing before this segment.
    pub interrupted: bool,
    /// The type of the data that the server declares.
    pub declared: Option<String>,
    /// The duration of each step of the request.
    pub times: Times,
}

/// A problem of an HLS stream. The reader continues.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The reader could not load a segment. If `again` is true, it tries again,
    /// and no data is missing until now. If not, the segment is missing.
    Segment {
        /// The number of the segment.
        number: u64,
        /// The reason.
        fault: Fault,
        /// There will be one more attempt.
        again: bool,
    },
    /// This number of segments went away from the playlist before the reader
    /// could load them.
    Missed(u64),
    /// The reader could not load the playlist. It tries again.
    Playlist(Fault),
    /// The station added no segment for this time, which is longer than 1.5
    /// target durations. RFC 8216 does not permit this.
    Late(Duration),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Segment {
                number,
                fault,
                again,
            } => {
                let result = if *again {
                    "overseer tries again"
                } else {
                    "it is missing"
                };
                write!(f, "segment {number}: {fault}, {result}")
            }
            Self::Missed(count) => write!(f, "{count} segments are not available any more"),
            Self::Playlist(fault) => write!(f, "the playlist was not loaded: {fault}"),
            Self::Late(time) => write!(
                f,
                "the station added no segment for {:.1} s",
                time.as_secs_f64()
            ),
        }
    }
}

/// Selects the variants that the reader tries, in their sequence. They have the
/// same bit rate: a station can have more than one server.
pub fn select(entries: &[Entry], limit: Option<u64>) -> Vec<usize> {
    // These codecs of films are not supported. Video only needs more data, and
    // its audio is not better.
    let cinema = |entry: &Entry| {
        let codecs = entry.codecs.as_deref().unwrap_or_default();
        ["ac-3", "ec-3", "ac-4"]
            .iter()
            .any(|codec| codecs.contains(codec))
    };
    let class = |entry: &Entry| (cinema(entry), entry.video);
    let preferred = || {
        let entries = entries.iter().enumerate();
        entries.filter(|(_, entry)| entry.preferred)
    };
    let best_class = preferred().map(|(_, entry)| class(entry)).min();
    let usable = || {
        let entries = preferred();
        entries.filter(|(_, entry)| Some(class(entry)) == best_class)
    };
    let permitted = usable()
        .filter(|(_, entry)| limit.is_none_or(|limit| entry.bit_rate <= limit))
        .max_by_key(|(_, entry)| entry.bit_rate);
    // All are above the limit, so the lowest one is the nearest.
    let best = permitted.or_else(|| usable().min_by_key(|(_, entry)| entry.bit_rate));
    let Some((_, best)) = best else {
        return Vec::new();
    };
    usable()
        .filter(|(_, entry)| (entry.bit_rate, &entry.codecs) == (best.bit_rate, &best.codecs))
        .map(|(index, _)| index)
        .collect()
}

/// Finds the variant that the user selected, in a playlist that can be newer. The
/// result has all the addresses to try, in their sequence.
pub fn find_again(variants: &[Variant], wanted: &Variant) -> Vec<usize> {
    fn path(variant: &Variant) -> &str {
        let address = variant.address.path();
        address.split('?').next().unwrap_or_default()
    }
    // The address can change, because it can contain a time or a key.
    let same = |variant: &Variant| {
        let Variant {
            address: _,
            bit_rate,
            average_bit_rate: _,
            codecs,
            audio_name,
            language,
            channels,
            preferred: _,
            video,
        } = variant;
        (bit_rate, codecs, audio_name, language, channels, video)
            == (
                &wanted.bit_rate,
                &wanted.codecs,
                &wanted.audio_name,
                &wanted.language,
                &wanted.channels,
                &wanted.video,
            )
    };
    let all = |condition: &dyn Fn(&Variant) -> bool| -> Vec<usize> {
        let variants = variants.iter().enumerate();
        let found = variants.filter(|(_, variant)| condition(variant));
        found.map(|(index, _)| index).collect()
    };
    let mut found = all(&same);
    found.sort_by_key(|index| {
        let variant = &variants[*index];
        (
            variant.address != wanted.address,
            path(variant) != path(wanted),
        )
    });
    if found.is_empty() {
        // The station can declare a different bit rate for the same address.
        found = all(&|variant| variant.address == wanted.address);
    }
    if found.is_empty() {
        found = all(&|variant| path(variant) == path(wanted));
        // All the versions can have the same path, and a different text after it.
        if found.len() > 1 {
            found.clear();
        }
    }
    found
}

/// An open HLS stream.
pub struct Live<'a> {
    pub client: &'a Client,
    /// The address of the media playlist.
    pub address: Address,
    pub media: Media,
    /// The time when the reader asked for the playlist.
    pub asked: Instant,
}

/// The state of the download.
struct Download<'a> {
    client: &'a Client,
    queue: &'a SyncSender<Item>,
    last_data: &'a mut Option<Instant>,
    /// The address of the playlist, for the relative addresses.
    base: Address,
    target: u64,
    /// The decoder has this initial data.
    map: Option<Map>,
    /// Data is missing before the next segment.
    interrupted: bool,
}

/// The reason why a segment has no more data.
enum Failure {
    End,
    Fault(Fault),
}

impl From<End> for Failure {
    fn from(_: End) -> Self {
        Self::End
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Fault(Fault::Network(error))
    }
}

/// Copies the segments to the queue, until the stream ends.
pub fn copy(
    queue: &SyncSender<Item>,
    last_data: &mut Option<Instant>,
    live: Live<'_>,
) -> Result<Fault, End> {
    let Live {
        client,
        address,
        mut media,
        mut asked,
    } = live;
    let mut download = Download {
        client,
        queue,
        last_data,
        base: address.clone(),
        target: media.target,
        map: None,
        interrupted: false,
    };
    let mut next = media.start();
    // The moment when the playlist had new segments, and its problems after it.
    let mut changed = Instant::now();
    let mut late = false;
    loop {
        while let Some(part) = media.get(next) {
            if part.encrypted {
                return Ok(Fault::Encrypted);
            }
            download.segment(next, part)?;
            next += 1;
        }
        if media.end {
            return Ok(Fault::Ended);
        }

        // RFC 8216, 6.3.4. The limit protects a server with a target of 0.
        let target = Duration::from_secs(media.target.max(1));
        let wait = if changed >= asked { target } else { target / 2 };
        pause(client, wait.saturating_sub(asked.elapsed()))?;
        asked = Instant::now();
        let fault = match load(client, &address) {
            Ok(new) => {
                if is_different(&media, &new, next) {
                    return Ok(Fault::Restarted);
                }
                if new.after() > next {
                    if new.first > next {
                        send(queue, Event::Problem(Problem::Missed(new.first - next)))?;
                        download.interrupted = true;
                        next = new.first;
                    }
                    changed = Instant::now();
                    late = false;
                }
                // A server can give an old copy. It has no use.
                if new.after() >= media.after() {
                    download.target = new.target;
                    media = new;
                }
                None
            }
            Err(Fault::Network(Error::Stopped)) => return Err(End),
            Err(new) => {
                send(queue, Event::Problem(Problem::Playlist(new.clone())))?;
                Some(new)
            }
        };
        // The playlist was without new segments at the moment of the request.
        let silence = asked.saturating_duration_since(changed);
        if !late && fault.is_none() && !media.end && silence > target * 3 / 2 {
            send(queue, Event::Problem(Problem::Late(silence)))?;
            late = true;
        }
        if !media.end && silence > (target * 3).max(Duration::from_secs(10)) {
            return Ok(fault.unwrap_or(Fault::NoSegments));
        }
    }
}

/// True if the new playlist does not continue the old one, for example because
/// the server started again.
fn is_different(old: &Media, new: &Media, next: u64) -> bool {
    // The numbers went back by more than the length of the playlist.
    let length = new.segments.len().max(3) as u64;
    if new.after().saturating_add(length) < next {
        return true;
    }
    // The part after `?` can change, because it can contain a time.
    let path = |part: &Part| {
        let path = part.address.split('?').next().unwrap_or_default();
        (path.to_owned(), part.range.clone())
    };
    next.checked_sub(1)
        .and_then(|last| Some((old.get(last)?, new.get(last)?)))
        .is_some_and(|(old, new)| path(old) != path(new))
}

/// Loads the playlist again.
fn load(client: &Client, address: &Address) -> Result<Media, Fault> {
    let mut response = client.get(address, &[]).map_err(Fault::Network)?;
    let data = read_playlist(&mut response, &[])?;
    match read(&String::from_utf8_lossy(&data)) {
        Some(hls::Hls::Media(media)) => Ok(media),
        _ => Err(Fault::Playlist),
    }
}

fn pause(client: &Client, time: Duration) -> Result<(), End> {
    client.sleep(time).map_err(|_| End)
}

impl Download<'_> {
    /// Copies one segment to the queue. If there is an error, it tries again.
    fn segment(&mut self, number: u64, part: &Part) -> Result<(), End> {
        // The bytes that are in the queue, and the event for the segment.
        let mut copied = 0;
        let mut started = false;
        let mut waits = AGAIN.iter();
        loop {
            let fault = match self.attempt(number, part, &mut copied, &mut started) {
                Ok(()) => return Ok(()),
                Err(Failure::End | Failure::Fault(Fault::Network(Error::Stopped))) => {
                    return Err(End);
                }
                Err(Failure::Fault(fault)) => fault,
            };
            let wait = waits.next();
            let again = wait.is_some();
            let problem = Problem::Segment {
                number,
                fault,
                again,
            };
            send(self.queue, Event::Problem(problem))?;
            match wait {
                Some(wait) => pause(self.client, *wait)?,
                None => {
                    self.interrupted = true;
                    return Ok(());
                }
            }
        }
    }

    fn attempt(
        &mut self,
        number: u64,
        part: &Part,
        copied: &mut u64,
        started: &mut bool,
    ) -> Result<(), Failure> {
        // First the initial data, so that an error of it comes before the event.
        let reset = self.interrupted || part.discontinuity;
        let mut map = None;
        if !*started
            && (reset || part.map != self.map)
            && let Some(wanted) = &part.map
        {
            map = Some(self.load_map(wanted)?);
        }

        let address = self.join(&part.address)?;
        let mut body = Body::open(self.client, &address, part.range.clone(), *copied)?;
        let limit = (part.seconds + 1.0) * BYTES_PER_SECOND;
        if !*started {
            // Only at its start, a segment can have tags.
            let (first, tags) = body.start()?;
            let text = body
                .declared
                .as_deref()
                .is_some_and(|declared| media_type(declared) == "text/html");
            if text || first.trim_ascii_start().starts_with(b"<") {
                let kind = body.declared.unwrap_or_else(|| "a page".to_owned());
                return Err(Failure::Fault(Fault::NotAudio(kind)));
            }
            let segment = Segment {
                number,
                address,
                seconds: part.seconds,
                // RFC 8216, 4.3.3.1.
                too_long: part.seconds.round() > self.target as f64,
                title: part.title.clone(),
                date: part.date.clone(),
                time: tags.iter().find_map(|tag| id3::time(tag)),
                discontinuity: part.discontinuity,
                interrupted: self.interrupted,
                declared: body.declared.clone(),
                times: body.response.times(),
            };
            send(self.queue, Event::Segment(Box::new(segment)))?;
            *started = true;
            self.interrupted = false;
            self.map.clone_from(&part.map);
            for title in tags.iter().filter_map(|tag| id3::title(tag)) {
                send(self.queue, Event::Title(title))?;
            }
            if let Some(map) = map {
                self.data(map)?;
            }
            *copied += tags.iter().map(|tag| tag.len() as u64).sum::<u64>();
            self.copy(first, copied)?;
        }
        while let Some(data) = body.read()? {
            self.copy(data, copied)?;
            if *copied as f64 > limit {
                return Err(Failure::Fault(Fault::TooLarge));
            }
        }
        Ok(())
    }

    fn copy(&mut self, data: Bytes, copied: &mut u64) -> Result<(), End> {
        *copied += data.len() as u64;
        self.data(data)
    }

    fn data(&mut self, data: Bytes) -> Result<(), End> {
        *self.last_data = Some(Instant::now());
        if data.is_empty() {
            return Ok(());
        }
        send(self.queue, Event::Data(data))
    }

    fn load_map(&self, map: &Map) -> Result<Bytes, Failure> {
        let address = self.join(&map.address)?;
        let mut body = Body::open(self.client, &address, map.range.clone(), 0)?;
        let mut data = Vec::new();
        while let Some(more) = body.read()? {
            data.extend_from_slice(&more);
            if data.len() > TAG {
                return Err(Failure::Fault(Fault::TooLarge));
            }
        }
        Ok(data.into())
    }

    fn join(&self, address: &str) -> Result<Address, Failure> {
        let address = self.base.join(address);
        address.map_err(|error| Failure::Fault(Fault::Address(error)))
    }
}

/// The data of a segment, or of a part of a file.
struct Body<'a> {
    response: Response<'a>,
    declared: Option<String>,
    /// The bytes before the wanted data.
    skip: u64,
    /// The remaining wanted bytes, if the quantity is known.
    missing: Option<u64>,
}

impl<'a> Body<'a> {
    /// Asks for the data, without its first bytes.
    fn open(
        client: &'a Client,
        address: &Address,
        range: Option<Range<u64>>,
        without: u64,
    ) -> Result<Self, Error> {
        let (header, mut skip, missing) = match &range {
            Some(range) => (
                Some(format!("bytes={}-{}", range.start, range.end - 1)),
                range.start,
                Some(range.end - range.start),
            ),
            None => (None, 0, None),
        };
        let headers: Vec<_> = header
            .iter()
            .map(|range| ("range", range.as_str()))
            .collect();
        let response = client.get(address, &headers)?;
        if response.status() == 206 {
            skip = 0;
        }
        Ok(Self {
            declared: response.header("content-type"),
            response,
            skip: skip + without,
            missing: missing.map(|missing| missing.saturating_sub(without)),
        })
    }

    fn read(&mut self) -> Result<Option<Bytes>, Error> {
        loop {
            if self.missing == Some(0) {
                return Ok(None);
            }
            let Some(mut data) = self.response.read()? else {
                return match self.missing {
                    Some(_) => Err(Error::Interrupted("the file is too short".to_owned())),
                    None => Ok(None),
                };
            };
            let skipped = self.skip.min(data.len() as u64);
            self.skip -= skipped;
            let mut data = data.split_off(skipped as usize);
            if let Some(missing) = &mut self.missing {
                data.truncate(usize::try_from(*missing).unwrap_or(usize::MAX));
                *missing -= data.len() as u64;
            }
            if !data.is_empty() {
                return Ok(Some(data));
            }
        }
    }

    /// Reads the first data, and removes the ID3 tags from its start.
    fn start(&mut self) -> Result<(Bytes, Vec<Bytes>), Error> {
        let mut data = Bytes::new();
        let mut tags = Vec::new();
        let mut wanted = START;
        loop {
            while data.len() < wanted {
                match self.read()? {
                    Some(more) if data.is_empty() => data = more,
                    Some(more) => data = [data, more].concat().into(),
                    None => break,
                }
            }
            let size = tag_size(&data).filter(|size| data.starts_with(b"ID3") && *size <= TAG);
            match size {
                Some(size) if size <= data.len() => {
                    tags.push(data.split_to(size));
                    wanted = START;
                }
                Some(size) if wanted < size => wanted = size,
                _ => return Ok((data, tags)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hls::{Hls, Media, read};
    use super::{Variant, find_again, is_different, select};

    #[test]
    fn selects_a_variant() {
        let Some(Hls::Master(entries)) = read(
            "#EXT-X-STREAM-INF:BANDWIDTH=64000\na\n\
             #EXT-X-STREAM-INF:BANDWIDTH=128000\nb\n\
             #EXT-X-STREAM-INF:BANDWIDTH=900000,RESOLUTION=1x1\nc\n\
             #EXT-X-STREAM-INF:BANDWIDTH=128000\nd\n\
             #EXT-X-STREAM-INF:BANDWIDTH=300000,CODECS=\"ec-3\"\ne\n",
        ) else {
            panic!();
        };
        assert_eq!(select(&entries, None), [1, 3]);
        assert_eq!(select(&entries, Some(127_999)), [0]);
        assert_eq!(select(&entries, Some(1)), [0]);
        assert_eq!(select(&entries[2..3], None), [0]);
        assert_eq!(select(&entries[4..], None), [0]);
        assert_eq!(select(&[], None), [0; 0]);
        let mut entries = entries;
        entries[1].preferred = false;
        assert_eq!(select(&entries, None), [3]);
    }

    #[test]
    fn finds_the_selected_variant_again() {
        let variant = |address: &str, bit_rate| Variant {
            address: format!("http://a.example/{address}").parse().unwrap(),
            bit_rate,
            average_bit_rate: None,
            codecs: None,
            audio_name: None,
            language: None,
            channels: None,
            preferred: true,
            video: false,
        };
        let list = [
            variant("a?t=1", 64),
            variant("b?t=1", 128),
            variant("c?t=1", 128),
            variant("d?q=1", 32),
            variant("d?q=2", 48),
        ];
        for (wanted, result) in [
            (variant("c?t=1", 128), vec![2, 1]),
            (variant("c?t=0", 128), vec![2, 1]),
            (variant("x", 64), vec![0]),
            (variant("a?t=0", 65), vec![0]),
            (variant("d?q=2", 50), vec![4]),
            (variant("d?q=3", 50), vec![]),
            (variant("x", 1), vec![]),
        ] {
            assert_eq!(find_again(&list, &wanted), result, "{wanted:?}");
        }
    }

    #[test]
    fn finds_a_new_start_of_the_server() {
        let media = |first: u64, names: &str| -> Media {
            let parts = names
                .chars()
                .map(|name| format!("#EXTINF:6,\n{name}?t={first}\n"));
            let head = format!("#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:{first}\n");
            match read(&(head + &parts.collect::<String>())) {
                Some(Hls::Media(media)) => media,
                other => panic!("{other:?}"),
            }
        };
        let old = media(10, "abc");
        for (new, different) in [
            (media(11, "bcd"), false),
            (media(13, "xyz"), false),
            // An old copy from a different server.
            (media(9, "-ab"), false),
            (media(11, "bxy"), true),
            (media(0, "xyz"), true),
        ] {
            assert_eq!(is_different(&old, &new, 13), different, "{new:?}");
        }
    }
}
