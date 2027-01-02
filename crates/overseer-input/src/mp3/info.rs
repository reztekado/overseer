// SPDX-License-Identifier: AGPL-3.0-only

//! The data that is not audio: the information frame of the encoder, and tags.

use super::header::{HEADER, Header};

/// The data that the encoder wrote in the first frame of a file (the Xing or
/// LAME tag). Live streams usually do not have it. The decoder changes nothing
/// because of this data.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// The name and the version of the encoder, for example `LAME3.100`.
    pub encoder: Option<String>,
    /// The number of samples that the encoder added at the start.
    pub delay: Option<u16>,
    /// The number of samples that the encoder added at the end.
    pub padding: Option<u16>,
    /// The number of frames of the file.
    pub frames: Option<u32>,
    /// The limit of the low-pass filter of the encoder, in Hz.
    pub low_pass: Option<u32>,
    /// The declared ReplayGain of the track, in dB. It is not applied.
    pub track_gain: Option<f32>,
    /// The declared ReplayGain of the album, in dB. It is not applied.
    pub album_gain: Option<f32>,
}

impl Info {
    /// Reads the information frame, or gives `None` if this frame has audio.
    pub fn read(header: Header, frame: &[u8]) -> Option<Self> {
        // Most encoders ignore the two bytes of the checksum for the position.
        let usual = HEADER + header.side_size();
        // The Fraunhofer encoders have a tag at a constant position.
        let fraunhofer = frame.get(HEADER + 32..);
        if fraunhofer.is_some_and(|data| data.starts_with(b"VBRI")) {
            return Some(Self::default());
        }
        let data = [usual, header.side_start() + header.side_size()]
            .into_iter()
            .filter_map(|position| frame.get(position..))
            .find(|data| data.starts_with(b"Xing") || data.starts_with(b"Info"))?;
        let mut info = Self::default();
        // A frame that is too short does not contain all the values.
        let _ = info.read_values(&data[4..]);
        Some(info)
    }

    fn read_values(&mut self, mut data: &[u8]) -> Option<()> {
        let mut take = |count| {
            let (first, others) = data.split_at_checked(count)?;
            data = others;
            Some(first)
        };
        let flags = take(4)?[3];
        if flags & 1 != 0 {
            self.frames = Some(u32::from_be_bytes(*take(4)?.first_chunk()?));
        }
        // The number of bytes, the table of positions, and the quality.
        for (flag, size) in [(2, 4), (4, 100), (8, 4)] {
            if flags & flag != 0 {
                take(size)?;
            }
        }
        let name = take(9)?;
        let lame = take(15)?;
        if !name[0].is_ascii_alphabetic() {
            return None;
        }
        let name = String::from_utf8_lossy(name);
        let name = name.trim_end_matches(|c: char| c == '\0' || c.is_whitespace());
        self.encoder = Some(name.to_owned());
        self.low_pass = Some(u32::from(lame[1]) * 100).filter(|limit| *limit != 0);
        for place in [&lame[6..8], &lame[8..10]] {
            let value = u16::from_be_bytes([place[0], place[1]]);
            let gain = f32::from(value & 0x1ff) / 10.0;
            let gain = if value & 0x200 != 0 { -gain } else { gain };
            // The value is not valid without an originator.
            match (value >> 13, value >> 10 & 7) {
                (_, 0) => {}
                (1, _) => self.track_gain = Some(gain),
                (2, _) => self.album_gain = Some(gain),
                _ => {}
            }
        }
        let [a, b, c] = [lame[12], lame[13], lame[14]].map(u16::from);
        self.delay = Some(a << 4 | b >> 4);
        self.padding = Some((b & 15) << 8 | c);
        Some(())
    }
}

/// The number of bytes that are sufficient for [`tag_size`].
pub const TAG_START: usize = 32;

/// The size of the tag that starts here, or `None` if there is no tag. Files
/// have such tags before and after the audio, and a station can send them
/// between two songs.
pub fn tag_size(data: &[u8]) -> Option<usize> {
    if let [b'I', b'D', b'3', 2..=4, _, flags, size @ ..] = data {
        let size = size.first_chunk::<4>()?;
        if size.iter().any(|byte| *byte > 127) {
            return None;
        }
        let size = size
            .iter()
            .fold(0, |sum, byte| sum << 7 | usize::from(*byte));
        let footer = if flags & 0x10 != 0 { 10 } else { 0 };
        Some(10 + size + footer)
    } else if data.starts_with(b"TAG") {
        Some(128)
    } else if data.starts_with(b"APETAGEX") {
        let size = u32::from_le_bytes(*data.get(12..)?.first_chunk()?) as usize;
        let header = data.get(23)? & 0x20 != 0;
        // A tag without a header ends here, and its entries came before.
        Some(32 + if header { size } else { 0 })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::tag_size;

    #[test]
    fn finds_the_sizes_of_the_tags() {
        assert_eq!(tag_size(b"ID3\x04\0\0\0\0\x02\x01"), Some(10 + 257));
        assert_eq!(tag_size(b"ID3\x04\0\x10\0\0\0\x05"), Some(25));
        assert_eq!(tag_size(b"ID3\x04\0\0\0\0\x80\x01"), None);
        assert_eq!(tag_size(b"TAG"), Some(128));
        let mut ape = [0; 32];
        ape[..8].copy_from_slice(b"APETAGEX");
        ape[12] = 40;
        assert_eq!(tag_size(&ape), Some(32));
        ape[23] = 0xa0;
        assert_eq!(tag_size(&ape), Some(72));
        assert_eq!(tag_size(b"audio"), None);
    }
}
