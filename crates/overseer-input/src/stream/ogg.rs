// SPDX-License-Identifier: AGPL-3.0-only

//! Reads Ogg (RFC 3533): a container that divides the audio data into pages.
//!
//! Each page has a number and a checksum, so that each loss can be found. A
//! station can send many streams one after the other, for example one for each
//! song. Each one starts with a page that contains only the header of the codec.

/// The size of a page header without the table of the segments.
const HEADER: usize = 27;

/// A larger packet is not usual. Song pictures can have some megabytes.
const MAX_PACKET: usize = 1 << 24;

/// The table of the checksum: polynomial 0x04c11db7, highest bit first.
const TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut number = 0;
    while number < 256 {
        let mut value = (number as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            value = value << 1 ^ if value >> 31 == 1 { 0x04c1_1db7 } else { 0 };
            bit += 1;
        }
        table[number] = value;
        number += 1;
    }
    table
};

fn checksum(page: &[u8]) -> u32 {
    page.iter().enumerate().fold(0, |value, (number, byte)| {
        // The checksum does not include itself.
        let byte = if (22..26).contains(&number) { 0 } else { *byte };
        value << 8 ^ TABLE[usize::from((value >> 24) as u8 ^ byte)]
    })
}

/// A page of the selected stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// The first page of a stream.
    pub start: bool,
    /// The last page of a stream.
    pub end: bool,
    /// Data is missing between this page and the page before it.
    pub lost: bool,
    /// The position after the last complete packet of this page. The codec
    /// gives its unit.
    pub granule: Option<u64>,
    /// The complete packets. The start of the first one can come from the
    /// pages before.
    pub packets: Vec<Vec<u8>>,
}

/// The stream that the reader selected.
#[derive(Clone, Debug)]
struct Stream {
    serial: u32,
    /// The number of the next page.
    next: u32,
    /// There was no page after the first one.
    new: bool,
    /// The start of a packet that continues on the next page.
    partial: Option<Vec<u8>>,
}

/// Finds the pages in the data of a station.
#[derive(Clone, Debug)]
pub struct Reader {
    /// Tells if overseer knows the codec of a first packet.
    known: fn(&[u8]) -> bool,
    buffer: Vec<u8>,
    stream: Option<Stream>,
}

impl Reader {
    /// If many streams start at the same time, the reader selects the first one
    /// with a known codec.
    pub fn new(known: fn(&[u8]) -> bool) -> Self {
        Self {
            known,
            buffer: Vec::new(),
            stream: None,
        }
    }

    pub fn add(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    /// Gives the next page of the selected stream.
    pub fn next(&mut self) -> Option<Page> {
        let mut start = 0;
        let mut result = None;
        while result.is_none() {
            let data = &self.buffer[start..];
            let Some(table) = data.get(HEADER - 1) else {
                break;
            };
            if !data.starts_with(b"OggS\0") {
                start += 1;
                continue;
            }
            let body = HEADER + usize::from(*table);
            let Some(table) = data.get(HEADER..body) else {
                break;
            };
            let size = body + table.iter().copied().map(usize::from).sum::<usize>();
            let Some(page) = data.get(..size) else {
                break;
            };
            if checksum(page) != number(page, 22) {
                // The number of the next page shows the loss.
                start += 1;
                continue;
            }
            result = read(&mut self.stream, self.known, page, body);
            start += size;
        }
        self.buffer.drain(..start);
        result
    }
}

fn number(page: &[u8], start: usize) -> u32 {
    (0..4).fold(0, |value, byte| {
        value | u32::from(page[start + byte]) << (8 * byte)
    })
}

/// Reads a correct page. Gives `None` if it belongs to a different stream.
fn read(
    stream: &mut Option<Stream>,
    known: fn(&[u8]) -> bool,
    page: &[u8],
    body: usize,
) -> Option<Page> {
    let (flags, serial, sequence) = (page[5], number(page, 14), number(page, 18));
    let (continued, first, last) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0);
    if first {
        // The first pages of all the parallel streams come before other pages.
        let parallel = stream.as_ref().is_some_and(|stream| stream.new);
        if parallel && !known(&page[body..]) {
            return None;
        }
        *stream = Some(Stream {
            serial,
            next: sequence,
            new: true,
            partial: None,
        });
    }
    // The data can start in the middle of a stream.
    let stream = stream.get_or_insert(Stream {
        serial,
        next: sequence,
        new: false,
        partial: None,
    });
    if stream.serial != serial {
        return None;
    }
    stream.new = first;
    let mut lost = stream.next != sequence;
    stream.next = sequence.wrapping_add(1);
    if lost {
        stream.partial = None;
    }
    let mut packet = match (continued, stream.partial.take()) {
        (true, Some(packet)) => Some(packet),
        (false, None) => Some(Vec::new()),
        (false, Some(_)) => {
            lost = true;
            Some(Vec::new())
        }
        // The start of the packet is missing.
        (true, None) => {
            lost = true;
            None
        }
    };
    let mut packets = Vec::new();
    let mut position = body;
    let mut open = false;
    for size in &page[HEADER..body] {
        let end = position + usize::from(*size);
        if let Some(data) = &mut packet {
            data.extend_from_slice(&page[position..end]);
            if data.len() > MAX_PACKET {
                packet = None;
            }
        }
        position = end;
        open = *size == 255;
        if !open {
            packets.extend(packet.replace(Vec::new()));
        }
    }
    if open {
        stream.partial = packet;
    }
    let granule = u64::from(number(page, 6)) | u64::from(number(page, 10)) << 32;
    Some(Page {
        start: first,
        end: last,
        lost,
        granule: (granule != u64::MAX).then_some(granule),
        packets,
    })
}

/// Makes the pages for the tests.
#[cfg(test)]
pub mod tests {
    use super::{HEADER, Page, Reader, checksum};

    /// A page with complete packets. `flags`: 2 is the first page, 4 the last.
    pub fn page(flags: u8, serial: u32, number: u32, granule: u64, packets: &[&[u8]]) -> Vec<u8> {
        let mut table = Vec::new();
        for packet in packets {
            table.extend(std::iter::repeat_n(255, packet.len() / 255));
            table.push((packet.len() % 255) as u8);
        }
        raw(flags, serial, number, granule, &table, &packets.concat())
    }

    fn raw(
        flags: u8,
        serial: u32,
        number: u32,
        granule: u64,
        table: &[u8],
        body: &[u8],
    ) -> Vec<u8> {
        let mut page = b"OggS\0".to_vec();
        page.push(flags);
        page.extend(granule.to_le_bytes());
        page.extend(serial.to_le_bytes());
        page.extend(number.to_le_bytes());
        page.extend([0; 4]);
        page.push(table.len() as u8);
        page.extend_from_slice(table);
        page.extend_from_slice(body);
        let checksum = checksum(&page).to_le_bytes();
        page[22..26].copy_from_slice(&checksum);
        page
    }

    fn known(packet: &[u8]) -> bool {
        packet.starts_with(b"known")
    }

    fn read(data: &[u8], block: usize) -> Vec<Page> {
        let mut reader = Reader::new(known);
        let mut pages = Vec::new();
        for data in data.chunks(block) {
            reader.add(data);
            pages.extend(std::iter::from_fn(|| reader.next()));
        }
        pages
    }

    #[test]
    fn has_the_usual_checksum() {
        // The first page of a file that libogg made.
        let page = include_bytes!("../../tests/streams/stereo.opus");
        assert_eq!(read(&page[..HEADER + 1 + 19], 7).len(), 1);
    }

    #[test]
    fn joins_the_parts_of_a_packet() {
        let long = [7; 600];
        let data = [
            page(2, 1, 0, 0, &[b"known"]),
            raw(0, 1, 1, 5, &[1, 255], &[&[9][..], &long[..255]].concat()),
            raw(1, 1, 2, u64::MAX, &[255], &long[255..510]),
            raw(1, 1, 3, 8, &[90, 0, 2], &[&long[510..], &[1, 2]].concat()),
            page(4, 1, 4, 8, &[&[3; 255]]),
        ]
        .concat();
        for block in [1, 100, data.len()] {
            let pages = read(&data, block);
            let packets: Vec<_> = pages.iter().map(|page| page.packets.clone()).collect();
            assert_eq!(
                packets,
                [
                    vec![b"known".to_vec()],
                    vec![vec![9]],
                    vec![],
                    vec![long.to_vec(), vec![], vec![1, 2]],
                    vec![vec![3; 255]],
                ]
            );
            assert!(pages.iter().all(|page| !page.lost));
            assert!(pages[0].start && !pages[1].start && pages[4].end && !pages[3].end);
            assert_eq!(pages[2].granule, None);
            assert_eq!(pages[3].granule, Some(8));
        }
    }

    #[test]
    fn finds_each_loss() {
        let pages: Vec<_> = (0..4)
            .map(|number| page(0, 1, number, 0, &[&[number as u8; 300]]))
            .collect();
        let missing = [&pages[0][..], &pages[2], &pages[3]].concat();
        let mut damaged = pages.concat();
        damaged[pages[0].len() + 100] ^= 1;
        let mut short = pages.concat();
        short.remove(pages[0].len() + 100);
        // More data between two pages is no loss.
        let more = [&pages[0], &b"OggS\0 no page"[..], &pages[1]].concat();
        for data in [missing, damaged, short] {
            let result = read(&data, 50);
            let lost: Vec<_> = result
                .iter()
                .map(|page| (page.packets[0][0], page.lost))
                .collect();
            assert_eq!(lost, [(0, false), (2, true), (3, false)]);
        }
        assert!(read(&more, 50).iter().all(|page| !page.lost));
        // The start of a packet is missing.
        let pages = read(&raw(1, 1, 9, 0, &[2, 1], &[1, 2, 3]), 50);
        assert!(pages[0].lost);
        assert_eq!(pages[0].packets, [[3]]);
    }

    #[test]
    fn selects_one_stream() {
        let data = [
            page(2, 1, 0, 0, &[b"other"]),
            page(2, 2, 0, 0, &[b"known"]),
            page(2, 3, 0, 0, &[b"other"]),
            page(0, 1, 1, 0, &[b"1"]),
            page(0, 2, 1, 0, &[b"2"]),
            page(0, 3, 1, 0, &[b"3"]),
            page(2, 4, 0, 0, &[b"other"]),
            page(0, 4, 1, 0, &[b"4"]),
        ]
        .concat();
        let packets: Vec<_> = read(&data, 64)
            .into_iter()
            .flat_map(|page| page.packets)
            .collect();
        assert_eq!(packets, [&b"other"[..], b"known", b"2", b"other", b"4"]);
    }
}
