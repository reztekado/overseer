// SPDX-License-Identifier: AGPL-3.0-only

//! Divides AAC data into frames, and finds missing bytes.

use super::format::{Header, chain};
use crate::mp3::{MAX_TAG, TAG_START, tag_size};

/// Finds the complete frames in the data of a stream.
#[derive(Clone, Debug)]
pub struct Frames {
    header: fn(&[u8]) -> Option<Header>,
    buffer: Vec<u8>,
    /// The remaining bytes of a tag.
    skip: usize,
    /// The type of the last frame.
    last: Option<u32>,
    /// Bytes are missing, or are not a part of a frame, after the last frame.
    lost: bool,
}

impl Frames {
    pub fn new(header: fn(&[u8]) -> Option<Header>) -> Self {
        Self {
            header,
            buffer: Vec::new(),
            skip: 0,
            last: None,
            lost: false,
        }
    }

    pub fn add(&mut self, data: &[u8]) {
        let skipped = self.skip.min(data.len());
        self.skip -= skipped;
        self.buffer.extend_from_slice(&data[skipped..]);
    }

    /// Gives the next complete frame, and `true` if data is missing before it.
    ///
    /// The header of the next frame must come directly after a frame. If not,
    /// some bytes of the frame are missing, and it is not given.
    pub fn next(&mut self) -> Option<(Vec<u8>, bool)> {
        let mut start = 0;
        let size = loop {
            let data = &self.buffer[start..];
            if data.len() < TAG_START {
                break None;
            }
            if let Some(size) = tag_size(data).filter(|size| *size <= MAX_TAG) {
                let available = size.min(data.len());
                start += available;
                self.skip = size - available;
                continue;
            }
            if let Some((size, kind)) = (self.header)(data) {
                let known = !self.lost && self.last == Some(kind);
                let correct = if known {
                    data.get(size..)
                        .filter(|after| after.len() >= TAG_START)
                        .map(|after| (self.header)(after).is_some() || tag_size(after).is_some())
                } else {
                    chain(data, self.header)
                };
                match correct {
                    None => break None,
                    Some(true) => {
                        self.last = Some(kind);
                        break Some(size);
                    }
                    Some(false) => {}
                }
            }
            self.lost = true;
            start += 1;
        };
        self.buffer.drain(..start);
        let frame = self.buffer.drain(..size?).collect();
        Some((frame, std::mem::take(&mut self.lost)))
    }

    /// Gives the last frame, at the end of the stream. There is no header after
    /// it, so its size must agree exactly with the remaining data.
    pub fn end(&mut self) -> Option<Vec<u8>> {
        let data = std::mem::take(&mut self.buffer);
        let (size, kind) = (self.header)(&data)?;
        (size == data.len() && !self.lost && self.last == Some(kind)).then_some(data)
    }
}

#[cfg(test)]
mod tests {
    use super::Frames;
    use crate::stream::format::adts;

    const SIGNAL: &[u8] = include_bytes!("../../../overseer-aac-sys/src/test-signal.aac");
    /// The size of each frame in the signal.
    const SIZE: usize = 256;

    fn frames(data: &[u8], block: usize) -> Vec<(Vec<u8>, bool)> {
        let mut frames = Frames::new(adts);
        let mut result = Vec::new();
        for block in data.chunks(block) {
            frames.add(block);
            while let Some(frame) = frames.next() {
                result.push(frame);
            }
        }
        result
    }

    #[test]
    fn finds_all_the_frames() {
        for block in [1, 100, SIGNAL.len()] {
            let result = frames(SIGNAL, block);
            // The header after the last frame is missing.
            assert_eq!(result.len(), 9);
            let mut all = Frames::new(adts);
            all.add(SIGNAL);
            while all.next().is_some() {}
            assert!(all.end().unwrap() == SIGNAL[9 * SIZE..]);
            for ((frame, lost), correct) in result.iter().zip(SIGNAL.chunks(SIZE)) {
                assert!(frame == correct && !lost);
            }
        }
    }

    #[test]
    fn a_tag_is_not_a_loss() {
        let mut tag = b"ID3\x04\0\0\0\0\x02\0".to_vec();
        tag.resize(10 + 256, 0xff);
        let (first, second) = SIGNAL.split_at(3 * SIZE);
        let data = [first, &tag, second].concat();
        for block in [1, 50, 5000] {
            let result = frames(&data, block);
            assert_eq!(result.len(), 9);
            assert!(result.iter().all(|(_, lost)| !lost));
        }
    }

    #[test]
    fn finds_missing_bytes() {
        for start in [0, 1, 5, 7, 100, 250] {
            let mut data = SIGNAL.to_vec();
            data.drain(3 * SIZE + start..3 * SIZE + start + 6);
            let result = frames(&data, 1000);
            // The frames without a complete header after them are not there.
            assert!(result.len() >= 7, "from {start}");
            assert_eq!(result.iter().filter(|(_, lost)| *lost).count(), 1);
            let after = result.iter().position(|(_, lost)| *lost).unwrap();
            let end = result.len() - after;
            for (frame, correct) in result[..after].iter().zip(SIGNAL.chunks(SIZE)) {
                assert!(frame.0 == correct);
            }
            let correct = SIGNAL.chunks(SIZE).skip(9 - end);
            for (frame, correct) in result[after..].iter().zip(correct) {
                assert!(frame.0 == correct);
            }
        }
    }
}
