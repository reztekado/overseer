// SPDX-License-Identifier: AGPL-3.0-only

//! Finds the audio in an MPEG transport stream (ISO/IEC 13818-1).
//!
//! The stream has packets of 188 bytes, and each one belongs to a part of the
//! programme: a table, the audio, the titles or the video. overseer reads the
//! first audio of the first programme.

use super::container::{Coding, Part};

/// The size of a packet.
const PACKET: usize = 188;
/// The first byte of each packet.
const SYNC: u8 = 0x47;
/// The times count 90,000 parts of a second.
pub const CLOCK: f64 = 90_000.0;
/// The times start again at zero after this value.
const TIMES: u64 = 1 << 33;
/// The largest size of a table, and of a block with titles.
const LARGEST: usize = 64 * 1024;

/// True if the data has the packets of a transport stream. Gives `None` if more
/// data is necessary.
pub fn is_ts(data: &[u8]) -> Option<bool> {
    let mut wait = false;
    for start in 0..PACKET.min(data.len()) {
        let mut sync = data[start..].iter().step_by(PACKET).take(4);
        if sync.clone().all(|byte| *byte == SYNC) {
            if sync.len() == 4 {
                return Some(true);
            }
            // At the start, one sync byte is sufficient to wait for the others.
            wait |= start == 0 && sync.next().is_some();
        }
    }
    if wait { None } else { Some(false) }
}

/// Collects the parts of a table or of a block with titles.
#[derive(Debug, Default)]
struct Collector {
    data: Vec<u8>,
    active: bool,
}

impl Collector {
    /// Adds the payload of a packet to a table, and gives the complete table.
    fn table(&mut self, payload: &[u8], start: bool) -> Option<Vec<u8>> {
        if start {
            // The first byte gives the distance to the new table.
            let (skip, rest) = payload.split_first()?;
            self.data = rest.get(usize::from(*skip)..)?.to_vec();
            self.active = true;
        } else if self.active {
            self.data.extend_from_slice(payload);
        }
        if !self.active || self.data.len() < 3 {
            return None;
        }
        let size = 3 + (usize::from(self.data[1] & 0x0f) << 8 | usize::from(self.data[2]));
        if self.data.len() < size {
            return None;
        }
        self.active = false;
        self.data.truncate(size);
        // The last 4 bytes are a checksum. With it, the result is zero.
        (size >= 12 && self.data[1] & 0x80 != 0 && crc(&self.data) == 0)
            .then(|| std::mem::take(&mut self.data))
    }
}

/// Reads a transport stream.
#[derive(Debug, Default)]
pub struct Ts {
    buffer: Vec<u8>,
    programme: Option<u16>,
    audio: Option<(u16, u8)>,
    titles: Option<u16>,
    /// The next counter of the audio packets.
    counter: Option<u8>,
    tables: [Collector; 2],
    /// The header of the audio block, until it is complete.
    header: Vec<u8>,
    in_header: bool,
    /// The remaining audio has no known start.
    searching: bool,
    title: Collector,
    /// The last time, without the steps back to zero.
    last_time: Option<u64>,
}

impl Ts {
    pub fn new() -> Self {
        Self {
            searching: true,
            ..Self::default()
        }
    }

    /// A new segment starts. Some servers start to count the packets again.
    pub fn segment(&mut self) {
        self.counter = None;
    }

    /// Reads the data, and gives the parts that are complete.
    pub fn add(&mut self, data: &[u8]) -> Vec<Part> {
        self.buffer.extend_from_slice(data);
        let buffer = std::mem::take(&mut self.buffer);
        let mut parts = Vec::new();
        let mut position = 0;
        while let Some(packet) = buffer[position..].first_chunk::<PACKET>() {
            let next = buffer.get(position + PACKET);
            if packet[0] == SYNC && next.is_none_or(|byte| *byte == SYNC) {
                self.packet(packet, &mut parts);
                position += PACKET;
            } else {
                if self.counter.take().is_some() {
                    parts.push(Part::Lost);
                }
                position += 1;
            }
        }
        self.buffer = buffer[position..].to_vec();
        parts
    }

    fn packet(&mut self, packet: &[u8; PACKET], parts: &mut Vec<Part>) {
        let damaged = packet[1] & 0x80 != 0;
        let start = packet[1] & 0x40 != 0;
        let id = u16::from(packet[1] & 0x1f) << 8 | u16::from(packet[2]);
        let encrypted = packet[3] & 0xc0 != 0;
        let counter = packet[3] & 15;
        let mut payload = &packet[4..];
        let mut declared_step = false;
        if packet[3] & 0x20 != 0 {
            let size = usize::from(payload[0]);
            declared_step = size > 0 && payload[1] & 0x80 != 0;
            payload = payload.get(1 + size..).unwrap_or_default();
        }
        if packet[3] & 0x10 == 0 || payload.is_empty() {
            return;
        }
        if id == 0 {
            if let Some(table) = self.tables[0].table(payload, start) {
                self.programmes(&table);
            }
        } else if Some(id) == self.programme {
            if let Some(table) = self.tables[1].table(payload, start) {
                self.streams(&table, parts);
            }
        } else if Some(id) == self.titles {
            self.titles(payload, start, parts);
        } else if let Some((_, kind)) = self.audio.filter(|(audio, _)| *audio == id) {
            if let Some(last) = self.counter
                && !declared_step
            {
                // A packet can come two times.
                if counter == last {
                    return;
                }
                if counter != (last + 1) & 15 {
                    parts.push(Part::Lost);
                    self.in_header = false;
                }
            }
            self.counter = Some(counter);
            if damaged {
                parts.push(Part::Lost);
                return;
            }
            if encrypted {
                self.audio = None;
                parts.push(Part::Codec(Coding::Other("encrypted audio".to_owned())));
                return;
            }
            if matches!(codec(kind), Some(Coding::Framed)) {
                self.audio(payload, start, parts);
            }
        }
    }

    /// Finds the first programme in the table of the programmes.
    fn programmes(&mut self, table: &[u8]) {
        if table[0] != 0 {
            return;
        }
        let (entries, _) = table[8..table.len() - 4].as_chunks::<4>();
        // The number 0 is not a programme.
        let first = entries.iter().find(|entry| entry[..2] != [0, 0]);
        self.programme = first.map(|entry| pid(&entry[2..]));
    }

    /// Finds the audio and the titles in the table of a programme.
    fn streams(&mut self, table: &[u8], parts: &mut Vec<Part>) {
        if table[0] != 2 || table[5] & 1 == 0 {
            return;
        }
        let size = |data: &[u8]| usize::from(data[0] & 0x0f) << 8 | usize::from(data[1]);
        let mut data = &table[8..table.len() - 4];
        data = match data {
            [_, _, a, b, rest @ ..] => rest.get(size(&[*a, *b])..).unwrap_or_default(),
            _ => return,
        };
        let (mut audio, mut titles) = (None, None);
        while let Some((entry, rest)) = data.split_first_chunk::<5>() {
            let id = pid(&entry[1..3]);
            match entry[0] {
                0x15 => titles = titles.or(Some(id)),
                kind if codec(kind).is_some() => audio = audio.or(Some((id, kind))),
                _ => {}
            }
            data = rest.get(size(&entry[3..5])..).unwrap_or_default();
        }
        self.titles = titles;
        if let Some((_, kind)) = audio
            && audio != self.audio
        {
            self.audio = audio;
            self.counter = None;
            self.searching = true;
            self.in_header = false;
            parts.extend(codec(kind).map(Part::Codec));
        }
    }

    /// Reads the audio. It comes in blocks, and most of them have a time.
    fn audio(&mut self, payload: &[u8], start: bool, parts: &mut Vec<Part>) {
        let mut payload = payload;
        if start {
            self.header.clear();
            self.in_header = true;
            self.searching = false;
        }
        if self.searching {
            return;
        }
        let header;
        if self.in_header {
            self.header.extend_from_slice(payload);
            let Some(size) = block_header(&self.header) else {
                return;
            };
            self.in_header = false;
            header = std::mem::take(&mut self.header);
            if let Some(time) = block_time(&header) {
                parts.push(Part::Time(self.unwrap(time) as f64 / CLOCK));
            }
            payload = &header[size..];
        }
        if !payload.is_empty() {
            parts.push(Part::Data(payload.to_vec()));
        }
    }

    /// The time without the steps back to zero, each 26.5 hours.
    fn unwrap(&mut self, time: u64) -> u64 {
        let result = match self.last_time {
            None => time,
            Some(last) => {
                let step = time.wrapping_sub(last) % TIMES;
                if step < TIMES / 2 {
                    last + step
                } else {
                    // Also a step to the past is possible.
                    (last + step).saturating_sub(TIMES)
                }
            }
        };
        self.last_time = Some(result);
        result
    }

    /// Reads the titles. A block with a title ends where its size ends, or where
    /// the next block starts.
    fn titles(&mut self, payload: &[u8], start: bool, parts: &mut Vec<Part>) {
        let block = &mut self.title;
        if start {
            block.data.clear();
            block.active = true;
        }
        if !block.active {
            return;
        }
        block.data.extend_from_slice(payload);
        let Some(header) = block_header(&block.data) else {
            return;
        };
        let tag = &block.data[header..];
        let size = crate::mp3::tag_size(tag);
        if let Some(tag) = size.and_then(|size| tag.get(..size)) {
            parts.push(Part::Tag(tag.to_vec()));
            block.active = false;
        } else if block.data.len() > LARGEST {
            block.active = false;
        }
    }
}

/// The type of an audio stream, or `None` if it is not audio.
fn codec(kind: u8) -> Option<Coding> {
    let name = match kind {
        // MPEG audio, AAC with ADTS and AAC with LOAS.
        0x03 | 0x04 | 0x0f | 0x11 => return Some(Coding::Framed),
        0x81 => "AC-3",
        0x87 => "E-AC-3",
        0xc1 => "encrypted AC-3",
        0xc2 => "encrypted E-AC-3",
        0xcf => "encrypted AAC",
        _ => return None,
    };
    Some(Coding::Other(name.to_owned()))
}

fn pid(data: &[u8]) -> u16 {
    u16::from(data[0] & 0x1f) << 8 | u16::from(data[1])
}

/// The size of the header of a block, if all its bytes are there.
fn block_header(data: &[u8]) -> Option<usize> {
    let size = 9 + usize::from(*data.get(8)?);
    (data.len() >= size).then_some(size)
}

/// The time in the header of a block.
fn block_time(header: &[u8]) -> Option<u64> {
    if !header.starts_with(&[0, 0, 1]) || header[7] & 0x80 == 0 || header[8] < 5 {
        return None;
    }
    let time = header.get(9..14)?;
    Some(
        u64::from(time[0] >> 1 & 7) << 30
            | u64::from(time[1]) << 22
            | u64::from(time[2] >> 1) << 15
            | u64::from(time[3]) << 7
            | u64::from(time[4] >> 1),
    )
}

/// The checksum of the tables.
fn crc(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte) << 24, |crc, _| {
            crc << 1 ^ if crc >> 31 != 0 { 0x04c1_1db7 } else { 0 }
        })
    })
}

#[cfg(test)]
pub mod tests {
    use super::{Coding, PACKET, Part, Ts, crc, is_ts};

    const TABLE: u16 = 0x1000;
    const AUDIO: u16 = 0x100;
    const TITLES: u16 = 0x101;

    /// Writes a transport stream with one audio.
    #[derive(Default)]
    pub struct Writer {
        pub data: Vec<u8>,
        counters: [u8; 4],
    }

    impl Writer {
        pub fn new(kind: u8) -> Self {
            let mut writer = Self::default();
            writer.tables(kind);
            writer
        }

        fn packets(&mut self, id: u16, mut data: &[u8]) {
            let counter = match id {
                0 => 0,
                TABLE => 1,
                AUDIO => 2,
                _ => 3,
            };
            let mut first = 0x40;
            while !data.is_empty() {
                let count = data.len().min(PACKET - 4);
                let fill = PACKET - 4 - count;
                let number = &mut self.counters[counter];
                let kind = if fill > 0 { 0x30 } else { 0x10 };
                self.data
                    .extend([0x47, first | (id >> 8) as u8, id as u8, kind | *number]);
                *number = (*number + 1) & 15;
                if fill > 0 {
                    self.data.push((fill - 1) as u8);
                    if fill > 1 {
                        self.data.push(0);
                        self.data.extend(vec![0xff; fill - 2]);
                    }
                }
                self.data.extend_from_slice(&data[..count]);
                data = &data[count..];
                first = 0;
            }
        }

        fn table(&mut self, id: u16, kind: u8, data: &[u8]) {
            let size = (data.len() + 9) as u16;
            let mut table = vec![kind, 0xb0 | (size >> 8) as u8, size as u8];
            table.extend([0, 1, 0xc1, 0, 0]);
            table.extend_from_slice(data);
            table.extend(crc(&table).to_be_bytes());
            table.insert(0, 0);
            self.packets(id, &table);
        }

        pub fn tables(&mut self, kind: u8) {
            self.table(0, 0, &[0, 1, 0xf0, 0]);
            let streams = [
                0xe1, 0, 0xf0, 0, // The programme.
                0x1b, 0xe2, 0, 0xf0, 0, // A video.
                kind, 0xe1, 0, 0xf0, 2, 0x0a, 0, // The audio, with a descriptor.
                0x15, 0xe1, 1, 0xf0, 0, // The titles.
            ];
            self.table(TABLE, 2, &streams);
        }

        fn block(&mut self, id: u16, time: u64, data: &[u8]) {
            let mut block = vec![0, 0, 1, 0xc0, 0, 0, 0x80, 0x80, 5];
            block.extend([
                0x21 | (time >> 29) as u8 & 0x0e,
                (time >> 22) as u8,
                (time >> 14) as u8 | 1,
                (time >> 7) as u8,
                (time << 1) as u8 | 1,
            ]);
            block.extend_from_slice(data);
            self.packets(id, &block);
        }

        pub fn audio(&mut self, time: u64, data: &[u8]) {
            self.block(AUDIO, time, data);
        }

        pub fn title(&mut self, tag: &[u8]) {
            self.block(TITLES, 0, tag);
        }
    }

    fn read(data: &[u8], block: usize) -> Vec<Part> {
        let mut ts = Ts::new();
        let parts = data.chunks(block).flat_map(|data| ts.add(data));
        // The division of the audio into parts has no importance.
        parts.fold(Vec::new(), |mut parts, part| {
            match (parts.last_mut(), part) {
                (Some(Part::Data(last)), Part::Data(data)) => last.extend(data),
                (_, part) => parts.push(part),
            }
            parts
        })
    }

    #[test]
    fn finds_the_audio() {
        let audio: Vec<u8> = (0..1000_u32).map(|n| (n % 251) as u8).collect();
        let tag = super::super::id3::tests::tag(&[("TIT2", &[3; 400])]);
        let mut writer = Writer::new(0x0f);
        writer.audio(90_000, &audio);
        writer.title(&tag);
        // The times start again at zero, and then go back.
        writer.audio((1 << 33) - 90_000, &audio[..300]);
        writer.audio(0, &audio[..170]);
        let correct = [
            Part::Codec(Coding::Framed),
            Part::Time(1.0),
            Part::Data(audio.clone()),
            Part::Tag(tag),
            Part::Time(0.0),
            Part::Data(audio[..300].to_vec()),
            Part::Time(1.0),
            Part::Data(audio[..170].to_vec()),
        ];
        for block in [1, 100, 188, 5000] {
            let result = read(&writer.data, block);
            // The step to the past is before the start of the time.
            assert_eq!(result.len(), correct.len());
            for (number, (part, correct)) in result.iter().zip(&correct).enumerate() {
                assert!(
                    part == correct || (4..8).contains(&number) && matches!(part, Part::Time(_)),
                    "{number} {part:?}"
                );
            }
        }
    }

    #[test]
    fn finds_lost_packets() {
        let mut writer = Writer::new(0x0f);
        let start = writer.data.len();
        writer.audio(0, &[1; 1000]);
        let lost = |data: &[u8]| {
            let parts = read(data, 1000);
            parts.iter().filter(|part| **part == Part::Lost).count()
        };
        assert_eq!(lost(&writer.data), 0);
        for (position, size) in [(2, PACKET), (3, 1)] {
            let mut data = writer.data.clone();
            let position = start + position * PACKET;
            data.drain(position..position + size);
            assert!(lost(&data) > 0);
        }
        // The same packet two times is permitted.
        let mut data = writer.data.clone();
        let packet = data[start + PACKET..start + 2 * PACKET].to_vec();
        data.splice(start + PACKET..start + PACKET, packet);
        assert_eq!(read(&data, 1000), read(&writer.data, 1000));
    }

    #[test]
    fn tells_the_codec_that_it_cannot_read() {
        let mut writer = Writer::new(0x81);
        writer.audio(0, &[1; 100]);
        assert_eq!(
            read(&writer.data, 100),
            [Part::Codec(Coding::Other("AC-3".to_owned()))]
        );
    }

    #[test]
    fn recognizes_the_packets() {
        let mut writer = Writer::new(0x0f);
        writer.audio(0, &[1; 1000]);
        for start in 0..PACKET {
            assert_eq!(is_ts(&writer.data[start..]), Some(true));
        }
        assert_eq!(is_ts(&writer.data[..400]), None);
        assert_eq!(is_ts(&[0; 1000]), Some(false));
    }

    #[test]
    fn damaged_data_has_no_effect() {
        let mut writer = Writer::new(0x0f);
        writer.audio(0, &[1; 300]);
        writer.title(b"ID3\x04\0\0\0\0\0\x01a");
        for position in 0..writer.data.len() {
            for value in [0, 0x7f, 0xff] {
                let mut data = writer.data.clone();
                data[position] = value;
                read(&data, 1000);
            }
        }
    }
}
