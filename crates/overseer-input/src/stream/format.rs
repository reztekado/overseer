// SPDX-License-Identifier: AGPL-3.0-only

//! Finds the format of a stream in its data.
//!
//! The type that the server declares is frequently incorrect, so the data is
//! more important.

use std::fmt;

use super::flac;
use super::playlist::media_type;
use super::ts::is_ts;
use crate::mp3;

/// The number of frames, one after the other, that show the format.
const FRAMES: usize = 3;

/// This number of bytes is sufficient for each type of header.
const HEADER: usize = 7;

/// The format of the audio data of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// MPEG layer III.
    Mp3,
    /// MPEG layer II.
    Mp2,
    /// AAC with ADTS headers. This includes HE-AAC.
    Adts,
    /// AAC with LOAS headers. This includes xHE-AAC.
    Loas,
    /// FLAC without Ogg.
    Flac,
    /// Opus in Ogg.
    OggOpus,
    /// FLAC in Ogg.
    OggFlac,
    /// Vorbis in Ogg.
    OggVorbis,
    /// Ogg with a different format.
    Ogg,
    /// A video container (WebM or Matroska).
    WebM,
    /// An MP4 file, or the parts of one in HLS.
    Mp4,
    /// An MPEG transport stream.
    Ts,
    /// Data that overseer does not know.
    Unknown,
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mp3 => "MP3",
            Self::Mp2 => "MPEG layer II",
            Self::Adts => "AAC (ADTS)",
            Self::Loas => "AAC (LOAS)",
            Self::Flac => "FLAC",
            Self::OggOpus => "Opus (Ogg)",
            Self::OggFlac => "FLAC (Ogg)",
            Self::OggVorbis => "Vorbis (Ogg)",
            Self::Ogg => "Ogg",
            Self::WebM => "WebM",
            Self::Mp4 => "MP4",
            Self::Ts => "MPEG-TS",
            Self::Unknown => "unknown",
        })
    }
}

impl Format {
    /// Finds the format in the data. Gives `None` if more data is necessary.
    /// The data of a live stream can start at any position.
    pub(super) fn find(data: &[u8]) -> Option<Self> {
        if let Some(format) = Self::find_container(data) {
            return Some(format);
        }
        match is_ts(data) {
            Some(true) => return Some(Self::Ts),
            Some(false) => {}
            None => return None,
        }
        (0..data.len().saturating_sub(4)).find_map(|start| {
            let data = &data[start..];
            // A fast first test, because most of the bytes are no header.
            match data[0] {
                0xff if chain(data, adts) == Some(true) => Some(Self::Adts),
                0xff if chain(data, layer_3) == Some(true) => Some(Self::Mp3),
                0xff if chain(data, layer_2) == Some(true) => Some(Self::Mp2),
                0x56 if chain(data, loas) == Some(true) => Some(Self::Loas),
                0xff if flac::is_frame(data) == Some(true) => Some(Self::Flac),
                // The start of a FLAC stream can come after a tag.
                b'f' if data.starts_with(b"fLaC") => Some(Self::Flac),
                b'O' => Self::find_ogg(data),
                _ => None,
            }
        })
    }

    fn find_container(data: &[u8]) -> Option<Self> {
        if data.starts_with(b"fLaC") {
            Some(Self::Flac)
        } else if data.starts_with(b"\x1a\x45\xdf\xa3") {
            Some(Self::WebM)
        } else if data.get(4..8) == Some(b"ftyp") {
            Some(Self::Mp4)
        } else {
            None
        }
    }

    /// Examines an Ogg page. The format is only in the first page, and a server
    /// sends this page to each new listener.
    fn find_ogg(data: &[u8]) -> Option<Self> {
        let segments = usize::from(*data.get(26)?);
        if !data.starts_with(b"OggS\0") {
            return None;
        }
        let packet = data.get(27 + segments..)?;
        let first = data[5] & 2 != 0;
        if first && packet.len() < 8 {
            return None;
        }
        Some(Self::ogg_codec(packet))
    }

    /// The format of an Ogg stream with this first packet.
    pub(super) fn ogg_codec(packet: &[u8]) -> Self {
        if packet.starts_with(b"OpusHead") {
            Self::OggOpus
        } else if packet.starts_with(b"\x7fFLAC") {
            Self::OggFlac
        } else if packet.starts_with(b"\x01vorbis") {
            Self::OggVorbis
        } else {
            Self::Ogg
        }
    }

    /// True if the server declared a correct type for this format. Without a
    /// type, or for an unknown format, the result is `None`.
    pub fn agrees_with(self, declared: Option<&str>) -> Option<bool> {
        let declared = media_type(declared?);
        let correct: &[&str] = match self {
            Self::Mp3 => &["audio/mpeg", "audio/mp3", "audio/mpeg3", "audio/x-mpeg"],
            Self::Mp2 => &["audio/mpeg", "audio/mp2", "audio/x-mpeg"],
            Self::Adts | Self::Loas => &[
                "audio/aac",
                "audio/aacp",
                "audio/x-aac",
                "audio/x-aacp",
                "audio/mp4a-latm",
            ],
            Self::Flac => &["audio/flac", "audio/x-flac"],
            Self::OggOpus | Self::OggFlac | Self::OggVorbis | Self::Ogg => {
                &["application/ogg", "audio/ogg", "audio/opus", "audio/vorbis"]
            }
            Self::WebM => &["audio/webm", "video/webm", "video/x-matroska"],
            Self::Mp4 => &["audio/mp4", "video/mp4", "audio/x-m4a", "video/iso.segment"],
            Self::Ts => &["video/mp2t", "audio/mp2t"],
            Self::Unknown => return None,
        };
        Some(correct.contains(&declared.as_str()))
    }

    /// The format that the server declares, if overseer can decode it.
    pub(super) fn declared(declared: &str) -> Option<Self> {
        [Self::Mp3, Self::Adts, Self::Flac]
            .into_iter()
            .find(|format| format.agrees_with(Some(declared)) == Some(true))
    }
}

/// The size of a frame, and a value that is the same in all the frames.
pub(super) type Header = (usize, u32);

/// True if complete frames of the same type follow each other. `None` if more
/// data is necessary.
pub(super) fn chain(data: &[u8], header: fn(&[u8]) -> Option<Header>) -> Option<bool> {
    let mut position = 0;
    let mut first = None;
    for _ in 0..FRAMES {
        let data = data.get(position..).unwrap_or_default();
        match header(data) {
            Some((size, kind)) if *first.get_or_insert(kind) == kind => position += size,
            None if data.len() < HEADER => return None,
            _ => return Some(false),
        }
    }
    Some(true)
}

pub(super) fn adts(data: &[u8]) -> Option<Header> {
    let data = data.first_chunk::<7>()?;
    let rate = data[2] >> 2 & 15;
    let size =
        usize::from(data[3] & 3) << 11 | usize::from(data[4]) << 3 | usize::from(data[5]) >> 5;
    let correct = data[0] == 0xff && data[1] & 0xf6 == 0xf0 && rate < 13 && size > 7;
    // The version, the checksum, the type and the sample rate.
    correct.then_some((size, u32::from(data[1]) << 8 | u32::from(data[2] & 0xfc)))
}

pub(super) fn loas(data: &[u8]) -> Option<Header> {
    let data = data.first_chunk::<3>()?;
    let size = usize::from(data[1] & 0x1f) << 8 | usize::from(data[2]);
    (data[0] == 0x56 && data[1] & 0xe0 == 0xe0 && size > 0).then_some((size + 3, 0))
}

fn layer_3(data: &[u8]) -> Option<Header> {
    let header = mp3::Header::read(data)?;
    // The free format has no size here.
    let size = header.size(None)?;
    Some((size, header.sample_rate() * 2 + header.channels() as u32))
}

fn layer_2(data: &[u8]) -> Option<Header> {
    const MPEG1: [usize; 14] = [
        32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ];
    const MPEG2: [usize; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let data = data.first_chunk::<4>()?;
    // The sync bits, MPEG-1 or MPEG-2, and layer II.
    if data[0] != 0xff || data[1] & 0xf6 != 0xf4 || data[2] >> 2 & 3 == 3 {
        return None;
    }
    let mpeg1 = data[1] & 0x08 != 0;
    let rate = [44_100, 48_000, 32_000][usize::from(data[2] >> 2 & 3)];
    let (table, rate) = if mpeg1 {
        (MPEG1, rate)
    } else {
        (MPEG2, rate / 2)
    };
    let kilobits = table.get(usize::from(data[2] >> 4).checked_sub(1)?)?;
    let size = 144_000 * kilobits / rate + usize::from(data[2] >> 1 & 1);
    Some((size, rate as u32))
}

#[cfg(test)]
mod tests {
    use super::Format;

    const MP3: &[u8] = include_bytes!("../../tests/mp3/stereo-48k.mp3");

    fn frames(header: &[u8], size: usize) -> Vec<u8> {
        let mut frame = header.to_vec();
        frame.resize(size, 0);
        frame.repeat(4)
    }

    #[test]
    fn finds_the_format_from_each_position() {
        let adts = frames(&[0xff, 0xf1, 0x50, 0x80, 0x19, 0x00, 0xfc], 200);
        let loas = frames(&[0x56, 0xe0, 0x61], 100);
        let mp2 = frames(&[0xff, 0xfd, 0x84, 0x00], 384);
        for (data, format) in [
            (MP3, Format::Mp3),
            (&adts, Format::Adts),
            (&loas, Format::Loas),
            (&mp2, Format::Mp2),
        ] {
            for start in 0..100 {
                assert_eq!(Format::find(&data[start..]), Some(format), "from {start}");
            }
            assert_eq!(Format::find(&data[..90]), None);
        }
    }

    #[test]
    fn finds_containers() {
        let ogg = |first: u8, packet: &[u8]| {
            let mut page = b"OggS\0".to_vec();
            page.push(first);
            page.resize(26, 0);
            page.extend([1, packet.len() as u8]);
            page.extend_from_slice(packet);
            page
        };
        for (data, format) in [
            (ogg(2, b"OpusHead\x01"), Some(Format::OggOpus)),
            (ogg(2, b"\x7fFLAC\x01\0\0"), Some(Format::OggFlac)),
            (ogg(2, b"\x01vorbis\0"), Some(Format::OggVorbis)),
            (ogg(0, b"some data"), Some(Format::Ogg)),
            (ogg(2, b"Opus"), None),
            (b"fLaC".to_vec(), Some(Format::Flac)),
            (b"\0\0\0\x18ftypM4A ".to_vec(), Some(Format::Mp4)),
            (b"\x1a\x45\xdf\xa3".to_vec(), Some(Format::WebM)),
            (b"<html>OggS</html>".to_vec(), None),
            (frames(&[0x47, 0x40, 0, 0x10], 188), Some(Format::Ts)),
            (frames(&[0x47, 0x40, 0, 0x10], 188)[10..].to_vec(), None),
            (
                frames(&[0x47, 0x40, 0, 0x10], 188).repeat(2)[10..].to_vec(),
                Some(Format::Ts),
            ),
        ] {
            assert_eq!(Format::find(&data), format, "{data:?}");
        }
    }

    #[test]
    fn compares_the_declared_type() {
        let mpeg = Some("Audio/MPEG; charset=x");
        assert_eq!(Format::Mp3.agrees_with(mpeg), Some(true));
        assert_eq!(Format::Adts.agrees_with(mpeg), Some(false));
        assert_eq!(Format::Adts.agrees_with(None), None);
        assert_eq!(Format::declared("audio/aacp"), Some(Format::Adts));
        assert_eq!(Format::declared("text/html"), None);
    }
}
