// SPDX-License-Identifier: AGPL-3.0-only

//! Finds the audio in a fragmented MP4 stream (ISO/IEC 14496-12).
//!
//! The stream has boxes, and a box can contain other boxes. The box `moov` tells
//! the codec. Then each `moof` has the sizes of the frames in the `mdat` after
//! it. overseer reads the first audio track.

use std::ops::Range;

use super::container::{Coding, Part};

/// The largest box. A segment with video can have some megabytes.
const LARGEST: usize = 64 << 20;

/// The largest number of frames in one fragment.
const FRAMES: usize = 1 << 18;

/// An error in the data. There is no position where the reader can continue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Damaged;

/// What the box `moov` tells about the audio track.
#[derive(Clone, Debug)]
struct Track {
    number: u32,
    time_scale: u32,
    codec: Coding,
    /// The size of a frame, if the fragment does not have it.
    size: u32,
}

/// The frames in the next `mdat`.
#[derive(Clone, Debug, Default)]
struct Fragment {
    time: Option<f64>,
    /// The positions from the start of the `moof`.
    frames: Vec<Range<usize>>,
    /// The size of the `moof`.
    size: usize,
}

/// Reads a fragmented MP4 stream.
#[derive(Debug, Default)]
pub struct Mp4 {
    buffer: Vec<u8>,
    /// The remaining bytes of a box without use.
    skip: usize,
    /// The next box has this size.
    wait: usize,
    /// The data is damaged, and has no use until the next segment.
    damaged: bool,
    track: Option<Track>,
    fragment: Option<Fragment>,
}

impl Mp4 {
    /// A new segment starts. Gives `true` if the last one was not complete.
    pub fn segment(&mut self) -> bool {
        let complete = self.buffer.is_empty() && self.skip == 0 && !self.damaged;
        *self = Self {
            track: self.track.take(),
            ..Self::default()
        };
        !complete
    }

    /// Reads the data, and gives the parts that are complete. After an error,
    /// the data has no use until the next segment.
    pub fn add(&mut self, data: &[u8]) -> Result<Vec<Part>, Damaged> {
        if self.damaged {
            return Ok(Vec::new());
        }
        let result = self.read(data);
        self.damaged = result.is_err();
        result
    }

    fn read(&mut self, data: &[u8]) -> Result<Vec<Part>, Damaged> {
        let skipped = self.skip.min(data.len());
        self.skip -= skipped;
        self.buffer.extend_from_slice(&data[skipped..]);
        // Without this test, a large box needs many copies.
        if self.buffer.len() < self.wait {
            return Ok(Vec::new());
        }
        self.wait = 0;
        let buffer = std::mem::take(&mut self.buffer);
        let mut rest = buffer.as_slice();
        let mut parts = Vec::new();
        while let Some((kind, header, size)) = box_header(rest)? {
            let wanted = match &kind {
                b"moov" | b"moof" | b"emsg" => true,
                // Without its `moof`, this data has no use.
                b"mdat" => self.fragment.is_some(),
                _ => false,
            };
            if !wanted {
                let available = size.min(rest.len());
                self.skip = size - available;
                rest = &rest[available..];
                continue;
            }
            if size > LARGEST {
                return Err(Damaged);
            }
            let Some(data) = rest.get(..size) else {
                self.wait = size;
                break;
            };
            let content = &data[header..];
            match &kind {
                b"moov" => self.start(content, &mut parts)?,
                b"moof" => {
                    self.fragment = self.read_fragment(content).ok_or(Damaged)?;
                    if let Some(fragment) = &mut self.fragment {
                        fragment.size = size;
                    }
                }
                b"emsg" => parts.extend(tag(content)),
                _ => self.frames(data, header, &mut parts)?,
            }
            rest = &rest[size..];
        }
        self.buffer = rest.to_vec();
        Ok(parts)
    }

    fn start(&mut self, moov: &[u8], parts: &mut Vec<Part>) -> Result<(), Damaged> {
        let track = read_track(moov).ok_or(Damaged)?;
        let old = self.track.replace(track.clone());
        // The same data comes again after some interruptions.
        if old.is_none_or(|old| old.codec != track.codec) {
            parts.push(Part::Codec(track.codec));
        }
        self.fragment = None;
        Ok(())
    }

    /// Gives `Some(None)` if the fragment has no audio.
    fn read_fragment(&self, moof: &[u8]) -> Option<Option<Fragment>> {
        let Some(track) = &self.track else {
            return Some(None);
        };
        for (_, traf) in boxes(moof).filter(|(kind, _)| kind == b"traf") {
            let header = find(traf, b"tfhd")?;
            if number(header, 4)? != track.number {
                continue;
            }
            return read_frames(track, traf, header).map(Some);
        }
        Some(None)
    }

    fn frames(&mut self, mdat: &[u8], header: usize, parts: &mut Vec<Part>) -> Result<(), Damaged> {
        let Some(fragment) = self.fragment.take() else {
            return Ok(());
        };
        parts.extend(fragment.time.map(Part::Time));
        for frame in fragment.frames {
            let position = |value: usize| value.checked_sub(fragment.size);
            let (Some(start), Some(end)) = (position(frame.start), position(frame.end)) else {
                return Err(Damaged);
            };
            if start < header {
                return Err(Damaged);
            }
            let frame = mdat.get(start..end).ok_or(Damaged)?;
            parts.push(Part::Data(frame.to_vec()));
        }
        Ok(())
    }
}

/// The type, the size of the header and the full size of a box. Gives
/// `Ok(None)` if more data is necessary.
fn box_header(data: &[u8]) -> Result<Option<([u8; 4], usize, usize)>, Damaged> {
    let Some(header) = data.first_chunk::<8>() else {
        return Ok(None);
    };
    let [a, b, c, d, kind @ ..] = *header;
    let (header, size) = match u32::from_be_bytes([a, b, c, d]) {
        1 => match data[8..].first_chunk() {
            Some(size) => (16, u64::from_be_bytes(*size)),
            None => return Ok(None),
        },
        size => (8, u64::from(size)),
    };
    let size = usize::try_from(size).map_err(|_| Damaged)?;
    if size < header {
        // The size 0 is a box until the end of a file, which a stream does not
        // have.
        return Err(Damaged);
    }
    Ok(Some((kind, header, size)))
}

/// The complete boxes in this data.
fn boxes(data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let (kind, header, size) = box_header(rest).ok()??;
        let content = rest.get(header..size)?;
        rest = &rest[size..];
        Some((kind, content))
    })
}

fn find<'a>(data: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data)
        .find(|(kind, _)| kind == wanted)
        .map(|(_, content)| content)
}

fn number(data: &[u8], position: usize) -> Option<u32> {
    let bytes = data.get(position..)?.first_chunk()?;
    Some(u32::from_be_bytes(*bytes))
}

fn long_number(data: &[u8], position: usize) -> Option<u64> {
    let bytes = data.get(position..)?.first_chunk()?;
    Some(u64::from_be_bytes(*bytes))
}

/// Finds the first audio track.
fn read_track(moov: &[u8]) -> Option<Track> {
    for (_, trak) in boxes(moov).filter(|(kind, _)| kind == b"trak") {
        let mdia = find(trak, b"mdia")?;
        if find(mdia, b"hdlr")?.get(8..12) != Some(b"soun") {
            continue;
        }
        let tkhd = find(trak, b"tkhd")?;
        let number_position = if *tkhd.first()? == 1 { 20 } else { 12 };
        let track = number(tkhd, number_position)?;
        let mdhd = find(mdia, b"mdhd")?;
        let scale_position = if *mdhd.first()? == 1 { 20 } else { 12 };
        let time_scale = number(mdhd, scale_position).filter(|scale| *scale > 0)?;
        let stsd = find(find(find(mdia, b"minf")?, b"stbl")?, b"stsd")?;
        let (kind, entry) = boxes(stsd.get(8..)?).next()?;
        let Some(mvex) = find(moov, b"mvex") else {
            return Some(Track {
                number: track,
                time_scale,
                codec: Coding::Other("MP4 without fragments".to_owned()),
                size: 0,
            });
        };
        let size = boxes(mvex)
            .filter(|(kind, _)| kind == b"trex")
            .find(|(_, trex)| number(trex, 4) == Some(track))
            .and_then(|(_, trex)| number(trex, 16))
            .unwrap_or(0);
        return Some(Track {
            number: track,
            time_scale,
            codec: read_codec(kind, entry)?,
            size,
        });
    }
    None
}

/// Reads the description of the codec.
fn read_codec(kind: [u8; 4], entry: &[u8]) -> Option<Coding> {
    /// The size of the description of the audio, before the other boxes.
    const ENTRY: usize = 28;
    let other = |name: &str| Some(Coding::Other(name.to_owned()));
    match &kind {
        b"mp4a" => read_esds(find(entry.get(ENTRY..)?, b"esds")?.get(4..)?),
        b".mp3" => Some(Coding::Framed),
        b"Opus" => read_opus(find(entry.get(ENTRY..)?, b"dOps")?),
        // The version, and then the header of the block STREAMINFO.
        b"fLaC" => {
            let data = find(entry.get(ENTRY..)?, b"dfLa")?.get(8..)?;
            data.first_chunk().map(|data| Coding::Flac(*data))
        }
        b"ac-3" => other("AC-3"),
        b"ec-3" => other("E-AC-3"),
        b"enca" => other("encrypted audio"),
        kind => Some(Coding::Other(overseer_net::clean_text(kind))),
    }
}

/// Makes the header that Opus has in Ogg. There, the numbers have their bytes in
/// the opposite sequence.
fn read_opus(data: &[u8]) -> Option<Coding> {
    let (head, rest) = data.split_first_chunk::<11>()?;
    let [0, channels, _, _, a, b, c, d, e, f, family] = *head else {
        return None;
    };
    // The samples to ignore at the start of a file have no meaning in a stream.
    let head = [1, channels, 0, 0, d, c, b, a, f, e, family];
    Some(Coding::Opus([b"OpusHead", head.as_slice(), rest].concat()))
}

/// Reads the descriptors of MPEG-4. Each one has a type, a size and its data.
fn read_esds(data: &[u8]) -> Option<Coding> {
    let data = descriptor(data, 3)?;
    let flags = *data.get(2)?;
    let mut position = 3;
    if flags & 0x80 != 0 {
        position += 2;
    }
    if flags & 0x40 != 0 {
        position += 1 + usize::from(*data.get(position)?);
    }
    if flags & 0x20 != 0 {
        position += 2;
    }
    let data = descriptor(data.get(position..)?, 4)?;
    match data.first()? {
        0x40 | 0x66..=0x68 => Some(Coding::Aac(descriptor(data.get(13..)?, 5)?.to_vec())),
        0x69 | 0x6b => Some(Coding::Framed),
        kind => Some(Coding::Other(format!(
            "MPEG-4 audio with the type {kind:#x}"
        ))),
    }
}

fn descriptor(data: &[u8], wanted: u8) -> Option<&[u8]> {
    let mut rest = data;
    loop {
        let (kind, after) = rest.split_first()?;
        let mut size = 0;
        let mut count = 0;
        loop {
            let byte = *after.get(count)?;
            count += 1;
            size = size << 7 | usize::from(byte & 127);
            if byte & 128 == 0 {
                break;
            }
            if count == 4 {
                return None;
            }
        }
        let content = after.get(count..count + size)?;
        if *kind == wanted {
            return Some(content);
        }
        rest = &after[count + size..];
    }
}

/// Finds the positions of the frames of a fragment.
fn read_frames(track: &Track, traf: &[u8], header: &[u8]) -> Option<Fragment> {
    let flags = number(header, 0)?;
    // The positions from the start of a file have no meaning in a stream.
    if flags & 1 != 0 {
        return None;
    }
    let mut position = 8;
    for (flag, size) in [(0x02, 4), (0x08, 4)] {
        if flags & flag != 0 {
            position += size;
        }
    }
    let size = if flags & 0x10 != 0 {
        number(header, position)?
    } else {
        track.size
    };
    let time = find(traf, b"tfdt").and_then(|tfdt| {
        if *tfdt.first()? == 1 {
            long_number(tfdt, 4)
        } else {
            number(tfdt, 4).map(u64::from)
        }
    });
    let mut frames = Vec::new();
    let mut next = None;
    for (_, trun) in boxes(traf).filter(|(kind, _)| kind == b"trun") {
        let flags = number(trun, 0)?;
        let count = number(trun, 4)? as usize;
        if count > FRAMES - frames.len() {
            return None;
        }
        let mut position = 8;
        let mut start = if flags & 1 != 0 {
            position += 4;
            number(trun, 8)? as usize
        } else {
            next?
        };
        if flags & 4 != 0 {
            position += 4;
        }
        // The duration, the size, the flags and the time of each frame.
        let fields = [0x100, 0x200, 0x400, 0x800].map(|flag| flags & flag != 0);
        let length = 4 * fields.iter().filter(|field| **field).count();
        for _ in 0..count {
            let size = if fields[1] {
                number(trun, position + if fields[0] { 4 } else { 0 })?
            } else {
                size
            };
            position += length;
            let end = start.checked_add(size as usize)?;
            frames.push(start..end);
            start = end;
        }
        next = Some(start);
    }
    Some(Fragment {
        time: time.map(|time| time as f64 / f64::from(track.time_scale)),
        frames,
        size: 0,
    })
}

/// Reads a message that contains an ID3 tag.
fn tag(emsg: &[u8]) -> Option<Part> {
    /// The mark of such a message, which the AOM and Apple use.
    const SCHEME: &[u8] = b"https://aomedia.org/emsg/ID3";
    let texts = |data: &'_ [u8]| -> Option<(bool, usize)> {
        let first = data.iter().position(|byte| *byte == 0)?;
        let second = data[first + 1..].iter().position(|byte| *byte == 0)?;
        Some((&data[..first] == SCHEME, first + second + 2))
    };
    let (correct, data) = match emsg.first()? {
        0 => {
            let data = emsg.get(4..)?;
            let (correct, size) = texts(data)?;
            (correct, data.get(size + 16..)?)
        }
        1 => {
            let data = emsg.get(24..)?;
            let (correct, size) = texts(data)?;
            (correct, data.get(size..)?)
        }
        _ => return None,
    };
    correct.then(|| Part::Tag(data.to_vec()))
}

#[cfg(test)]
pub mod tests {
    use super::{Coding, Damaged, Mp4, Part};

    fn make(kind: &[u8; 4], content: &[&[u8]]) -> Vec<u8> {
        let content = content.concat();
        let size = (content.len() + 8) as u32;
        [&size.to_be_bytes(), kind.as_slice(), &content].concat()
    }

    /// Makes the start of a stream with one audio track.
    pub fn start(time_scale: u32, kind: &[u8; 4], codec: &[u8]) -> Vec<u8> {
        let scale = time_scale.to_be_bytes();
        let entry = make(kind, &[&[0; 28], codec]);
        let stsd = make(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &entry]);
        let minf = make(b"minf", &[&make(b"stbl", &[&stsd])]);
        let mdia = |handler: &[u8; 4], minf: &[u8]| {
            let hdlr = make(b"hdlr", &[&[0; 8], handler, &[0; 13]]);
            let mdhd = make(b"mdhd", &[&[0; 12], &scale, &[0; 8]]);
            make(b"mdia", &[&mdhd, &hdlr, minf])
        };
        let trak = |number: u8, mdia: &[u8]| {
            let tkhd = make(b"tkhd", &[&[0; 12], &[0, 0, 0, number], &[0; 68]]);
            make(b"trak", &[&tkhd, mdia])
        };
        let trex = |number: u8| make(b"trex", &[&[0; 4], &[0, 0, 0, number], &[0; 16]]);
        let moov = make(
            b"moov",
            &[
                &make(b"mvhd", &[&[0; 100]]),
                &trak(1, &mdia(b"vide", &[])),
                &trak(2, &mdia(b"soun", &minf)),
                &make(b"mvex", &[&trex(1), &trex(2)]),
            ],
        );
        [make(b"ftyp", &[b"iso6\0\0\0\0"]), moov].concat()
    }

    /// The description of AAC.
    pub fn aac(config: &[u8]) -> Vec<u8> {
        let describe = |kind: u8, content: &[u8]| {
            let size = content.len() as u8;
            [&[kind, 0x80, 0x80, 0x80, size], content].concat()
        };
        let mut decoder = vec![0x40, 0x15];
        decoder.extend([0; 11]);
        decoder.extend(describe(5, config));
        let mut stream = vec![0, 0, 0];
        stream.extend(describe(4, &decoder));
        make(b"esds", &[&[0; 4], &describe(3, &stream)])
    }

    /// Makes one fragment.
    pub fn fragment(time: u64, frames: &[&[u8]]) -> Vec<u8> {
        let moof = |offset: u32| {
            let mut trun = vec![0, 0, 2, 1];
            trun.extend((frames.len() as u32).to_be_bytes());
            trun.extend(offset.to_be_bytes());
            for frame in frames {
                trun.extend((frame.len() as u32).to_be_bytes());
            }
            let video = make(b"tfhd", &[&[0, 2, 0, 0, 0, 0, 0, 1]]);
            let tfhd = make(b"tfhd", &[&[0, 2, 0, 0, 0, 0, 0, 2]]);
            let tfdt = make(b"tfdt", &[&[1, 0, 0, 0], &time.to_be_bytes()]);
            let audio = make(b"traf", &[&tfhd, &tfdt, &make(b"trun", &[&trun])]);
            make(b"moof", &[&make(b"traf", &[&video]), &audio])
        };
        let video = b"video";
        let offset = moof(0).len() + 8 + video.len();
        let mut mdat = vec![video.as_slice()];
        mdat.extend(frames);
        [
            make(b"styp", &[b"msdh\0\0\0\0"]),
            moof(offset as u32),
            make(b"mdat", &mdat),
        ]
        .concat()
    }

    fn read(data: &[u8], block: usize) -> Result<Vec<Part>, Damaged> {
        let mut mp4 = Mp4::default();
        let mut parts = Vec::new();
        for data in data.chunks(block) {
            parts.extend(mp4.add(data)?);
        }
        Ok(parts)
    }

    fn stream() -> Vec<u8> {
        let message = make(
            b"emsg",
            &[
                &[1, 0, 0, 0],
                &[0; 20],
                b"https://aomedia.org/emsg/ID3\0\0ID3",
            ],
        );
        let start = start(48_000, b"mp4a", &aac(&[0x11, 0x90]));
        [
            start.clone(),
            fragment(24_000, &[b"one", b"second"]),
            message,
            start,
            fragment(26_048, &[b"three"]),
        ]
        .concat()
    }

    #[test]
    fn finds_the_frames() {
        let data = stream();
        for block in [1, 50, data.len()] {
            assert_eq!(
                read(&data, block).unwrap(),
                [
                    Part::Codec(Coding::Aac(vec![0x11, 0x90])),
                    Part::Time(0.5),
                    Part::Data(b"one".to_vec()),
                    Part::Data(b"second".to_vec()),
                    Part::Tag(b"ID3".to_vec()),
                    Part::Time(26_048.0 / 48_000.0),
                    Part::Data(b"three".to_vec()),
                ]
            );
        }
    }

    #[test]
    fn tells_the_codec_that_it_cannot_read() {
        let parts = read(&start(48_000, b"ec-3", &[]), 1000).unwrap();
        assert_eq!(parts, [Part::Codec(Coding::Other("E-AC-3".to_owned()))]);
    }

    #[test]
    fn damaged_data_has_no_effect() {
        let data = stream();
        for position in 0..data.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut data = data.clone();
                data[position] = value;
                let _ = read(&data, 1000);
            }
        }
        assert_eq!(read(&[0; 100], 100), Err(Damaged));
    }
}
