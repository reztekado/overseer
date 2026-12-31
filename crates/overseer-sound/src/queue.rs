// SPDX-License-Identifier: AGPL-3.0-only

//! The queue between the thread of the sound system and the measurement.
//!
//! The thread of a sound system has a strict time limit. Thus the [`Writer`]
//! never waits, never reserves memory and never calls the operating system. If
//! the queue is full, it discards the new samples and counts them, and the
//! [`Reader`] gets the exact gap.
//!
//! There is one writer and one reader. All the shared values are atomic, so the
//! queue needs no lock and no unsafe code. The writer first writes the samples
//! and the record of the block, and then moves `records_written` with `Release`.
//! The reader sees this value with `Acquire`, and only then reads the samples.
//! In the opposite direction, `records_read` and `words_read` show the free
//! memory in the same way.

use std::sync::Arc;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize};
use std::time::{Duration, Instant};

use crate::{Block, End, Error, Event, Layout, Loss, LossCause};

/// The queue can contain the samples of this time.
const SECONDS: usize = 2;
/// The queue has a record for each group of this number of frames. Usual sound
/// systems have blocks of 32 frames or more.
const FRAMES_PER_RECORD: usize = 32;
/// The time between two looks at an empty queue. The writer cannot wake the
/// reader, because that is a call of the operating system.
const LOOK_INTERVAL: Duration = Duration::from_millis(5);
/// This number means "not known" in a record.
const UNKNOWN: u64 = u64::MAX;

const KIND_SAMPLES: u64 = 0;
const KIND_LOST_DEVICE: u64 = 1;
const KIND_LOST_QUEUE_FULL: u64 = 2;

const OPEN: u64 = 0;
const ENDED_STOPPED: u64 = 1;
const ENDED_REMOVED: u64 = 2;
const ENDED_RATE: u64 = 3;
const ENDED_FAILED: u64 = 4;

/// The description of one block or one gap.
#[derive(Default)]
struct Record {
    kind: AtomicU64,
    first_frame: AtomicU64,
    frames: AtomicU64,
    time_ns: AtomicU64,
}

impl Record {
    fn set(&self, kind: u64, first_frame: u64, frames: u64, time_ns: u64) {
        self.kind.store(kind, Relaxed);
        self.first_frame.store(first_frame, Relaxed);
        self.frames.store(frames, Relaxed);
        self.time_ns.store(time_ns, Relaxed);
    }

    fn set_loss(&self, loss: Loss) {
        let kind = match loss.cause {
            LossCause::Device => KIND_LOST_DEVICE,
            LossCause::QueueFull => KIND_LOST_QUEUE_FULL,
        };
        let frames = loss.frames.unwrap_or(UNKNOWN);
        self.set(kind, loss.first_frame, frames, UNKNOWN);
    }

    /// The gap in this record, or `None` if the record is for samples.
    fn loss(&self) -> Option<Loss> {
        let cause = match self.kind.load(Relaxed) {
            KIND_LOST_DEVICE => LossCause::Device,
            KIND_LOST_QUEUE_FULL => LossCause::QueueFull,
            _ => return None,
        };
        Some(Loss {
            first_frame: self.first_frame.load(Relaxed),
            frames: known(self.frames.load(Relaxed)),
            cause,
        })
    }
}

/// The memory that the writer and the reader share. The two lengths are powers
/// of 2. The counters never go back to zero, and `counter & (length - 1)` is
/// the position in the memory.
struct Shared {
    words: Box<[AtomicU32]>,
    records: Box<[Record]>,
    records_written: AtomicUsize,
    records_read: AtomicUsize,
    words_read: AtomicUsize,
    /// A gap at the end of the stream. It has its own memory, because the queue
    /// can be full at that time.
    last_loss: Record,
    /// The number that belongs to the reason of the end.
    end_value: AtomicU32,
    /// The reason of the end. The writer changes it last.
    end: AtomicU64,
}

/// Makes a queue for a device with this layout, number of channels and rate.
pub fn queue(layout: Layout, channels: u16, rate_hz: u32) -> Result<(Writer, Reader), Error> {
    let frames = usize::try_from(rate_hz)
        .ok()
        .and_then(|rate| rate.checked_mul(SECONDS))
        .ok_or(Error::TooLarge)?;
    let words = frames
        .checked_mul(usize::from(channels))
        .ok_or(Error::TooLarge)?;
    sized_queue(layout, channels, words, frames / FRAMES_PER_RECORD)
}

fn sized_queue(
    layout: Layout,
    channels: u16,
    words: usize,
    records: usize,
) -> Result<(Writer, Reader), Error> {
    if channels == 0 {
        return Err(Error::Channels {
            requested: 1,
            available: 0,
        });
    }
    let length = |count: usize| {
        count
            .max(2)
            .checked_next_power_of_two()
            .ok_or(Error::TooLarge)
    };
    let shared = Arc::new(Shared {
        words: (0..length(words)?).map(|_| AtomicU32::new(0)).collect(),
        records: (0..length(records)?).map(|_| Record::default()).collect(),
        records_written: AtomicUsize::new(0),
        records_read: AtomicUsize::new(0),
        words_read: AtomicUsize::new(0),
        last_loss: Record::default(),
        end_value: AtomicU32::new(0),
        end: AtomicU64::new(OPEN),
    });
    // The operating system can give new memory only at the first write. This
    // write must not occur in the thread of the sound system.
    for word in &shared.words {
        word.store(1, Relaxed);
    }
    for record in &shared.records {
        record.set(KIND_SAMPLES, 1, 1, 1);
    }
    let writer = Writer {
        shared: Arc::clone(&shared),
        layout,
        channels,
        records_written: 0,
        words_written: 0,
        position: 0,
        device_position: None,
        waiting_loss: None,
    };
    let reader = Reader {
        shared,
        layout,
        channels,
        records_read: 0,
        words_read: 0,
        gave_last_loss: false,
    };
    Ok((writer, reader))
}

/// The side of the queue for the thread of the sound system.
///
/// If it goes out of scope without [`Writer::end`], the stream ends with
/// [`End::Stopped`].
pub struct Writer {
    shared: Arc<Shared>,
    layout: Layout,
    channels: u16,
    records_written: usize,
    words_written: usize,
    /// The position of the next frame in the stream.
    position: u64,
    /// The position of the next frame in the counter of the device.
    device_position: Option<u64>,
    /// A gap that is not in the queue yet.
    waiting_loss: Option<Loss>,
}

impl Writer {
    /// Writes one block with the bytes of the device.
    ///
    /// `device_position` is the counter of the device for the first frame. If
    /// it is higher than expected, the frames between are lost. If it is lower,
    /// the counter started again, and the size of the gap is not known.
    pub fn write(&mut self, bytes: &[u8], device_position: Option<u64>, time_ns: Option<u64>) {
        let frame_bytes = self.frame_bytes();
        let frames = bytes.len() / frame_bytes;
        self.compare_position(device_position, frames as u64);
        if frames > 0 {
            self.store(&bytes[..frames * frame_bytes], frames, time_ns);
        }
        if !bytes.len().is_multiple_of(frame_bytes) {
            // A part of a frame is a defect of the sound system. Do not hide it.
            self.lose(None, LossCause::Device);
        }
    }

    /// Records that the sound system lost frames before the next block. Use it
    /// if the sound system gives no position.
    pub fn lost(&mut self, frames: Option<u64>) {
        self.lose(frames, LossCause::Device);
    }

    /// Ends the stream. The reader first gets all the samples in the queue.
    pub fn end(self, reason: End) {
        self.finish(reason);
    }

    /// True if a block with this number of frames has room in the queue now.
    pub fn has_room(&self, frames: usize) -> bool {
        // One record more, for a gap that comes together with the block.
        self.room_for(frames * usize::from(self.channels), 2)
    }

    /// The layout of the samples that this queue expects.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// The number of bytes of one frame.
    pub fn frame_bytes(&self) -> usize {
        self.layout.bytes() * usize::from(self.channels)
    }

    fn compare_position(&mut self, now: Option<u64>, frames: u64) {
        if let (Some(expected), Some(now)) = (self.device_position, now) {
            match now.checked_sub(expected) {
                Some(0) => {}
                Some(missing) => self.lose(Some(missing), LossCause::Device),
                None => self.lose(None, LossCause::Device),
            }
        }
        self.device_position = now
            .or(self.device_position)
            .map(|position| position.wrapping_add(frames));
    }

    fn store(&mut self, bytes: &[u8], frames: usize, time_ns: Option<u64>) {
        let count = frames * usize::from(self.channels);
        let records = 1 + usize::from(self.waiting_loss.is_some());
        if !self.room_for(count, records) {
            self.lose(Some(frames as u64), LossCause::QueueFull);
            return;
        }
        if let Some(loss) = self.waiting_loss.take() {
            self.next_record().set_loss(loss);
            self.records_written += 1;
        }

        let words = &self.shared.words;
        let start = self.words_written & (words.len() - 1);
        // The block can continue at the start of the memory.
        let in_first_part = count.min(words.len() - start);
        let (first, second) = bytes.split_at(in_first_part * self.layout.bytes());
        copy(self.layout, first, &words[start..]);
        copy(self.layout, second, words);
        self.words_written += count;

        let time_ns = time_ns.unwrap_or(UNKNOWN);
        self.next_record()
            .set(KIND_SAMPLES, self.position, frames as u64, time_ns);
        self.records_written += 1;
        self.position += frames as u64;
        self.shared
            .records_written
            .store(self.records_written, Release);
    }

    fn next_record(&self) -> &Record {
        let records = &self.shared.records;
        &records[self.records_written & (records.len() - 1)]
    }

    fn room_for(&self, words: usize, records: usize) -> bool {
        let shared = &self.shared;
        let used_words = self.words_written - shared.words_read.load(Acquire);
        let used_records = self.records_written - shared.records_read.load(Acquire);
        words <= shared.words.len() - used_words && records <= shared.records.len() - used_records
    }

    /// Keeps the gap until the next block. Gaps with no samples between them
    /// become one gap.
    fn lose(&mut self, frames: Option<u64>, cause: LossCause) {
        self.waiting_loss = Some(match self.waiting_loss {
            None => Loss {
                first_frame: self.position,
                frames,
                cause,
            },
            Some(old) => Loss {
                first_frame: old.first_frame,
                frames: old
                    .frames
                    .zip(frames)
                    .map(|(old, new)| old.saturating_add(new)),
                cause: if cause == LossCause::QueueFull {
                    cause
                } else {
                    old.cause
                },
            },
        });
        self.position = self.position.saturating_add(frames.unwrap_or(0));
    }

    fn finish(&self, reason: End) {
        let shared = &self.shared;
        if shared.end.load(Relaxed) != OPEN {
            return;
        }
        if let Some(loss) = self.waiting_loss {
            shared.last_loss.set_loss(loss);
        }
        let (kind, value) = match reason {
            End::Stopped => (ENDED_STOPPED, 0),
            End::Removed => (ENDED_REMOVED, 0),
            End::RateChanged(rate_hz) => (ENDED_RATE, rate_hz),
            End::Failed(number) => (ENDED_FAILED, number.cast_unsigned()),
        };
        shared.end_value.store(value, Relaxed);
        shared.end.store(kind, Release);
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.finish(End::Stopped);
    }
}

fn copy(layout: Layout, bytes: &[u8], words: &[AtomicU32]) {
    let mut words = words.iter();
    layout.decode(bytes, |value| {
        if let Some(word) = words.next() {
            word.store(value, Relaxed);
        }
    });
}

/// The side of the queue for the measurement.
pub struct Reader {
    shared: Arc<Shared>,
    layout: Layout,
    channels: u16,
    records_read: usize,
    words_read: usize,
    gave_last_loss: bool,
}

impl Reader {
    /// Waits for the next event, but not longer than `timeout`.
    ///
    /// Only [`Event::Samples`] changes the block.
    pub fn read(&mut self, block: &mut Block, timeout: Duration) -> Event {
        let start = Instant::now();
        loop {
            if let Some(event) = self.try_read(block) {
                return event;
            }
            let left = timeout.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Event::Timeout;
            }
            std::thread::sleep(left.min(LOOK_INTERVAL));
        }
    }

    fn try_read(&mut self, block: &mut Block) -> Option<Event> {
        // Look at the end before the records. In the opposite sequence, a block
        // that arrives between the two looks would be missed.
        let end = self.shared.end.load(Acquire);
        if self.records_read != self.shared.records_written.load(Acquire) {
            return Some(self.next_event(block));
        }
        if end == OPEN {
            return None;
        }
        if !self.gave_last_loss {
            self.gave_last_loss = true;
            if let Some(loss) = self.shared.last_loss.loss() {
                return Some(Event::Lost(loss));
            }
        }
        let value = self.shared.end_value.load(Relaxed);
        Some(Event::Ended(match end {
            ENDED_REMOVED => End::Removed,
            ENDED_RATE => End::RateChanged(value),
            ENDED_FAILED => End::Failed(value.cast_signed()),
            _ => End::Stopped,
        }))
    }

    fn next_event(&mut self, block: &mut Block) -> Event {
        let shared = &self.shared;
        let record = &shared.records[self.records_read & (shared.records.len() - 1)];
        let event = if let Some(loss) = record.loss() {
            Event::Lost(loss)
        } else {
            block.encoding = self.layout.encoding();
            block.channels = self.channels;
            block.first_frame = record.first_frame.load(Relaxed);
            block.time_ns = known(record.time_ns.load(Relaxed));
            // The writer made this number from a `usize`.
            let count = record.frames.load(Relaxed) as usize * usize::from(self.channels);
            let start = self.words_read & (shared.words.len() - 1);
            let in_first_part = count.min(shared.words.len() - start);
            let first = &shared.words[start..start + in_first_part];
            let second = &shared.words[..count - in_first_part];
            block.words.clear();
            block
                .words
                .extend(first.iter().chain(second).map(|word| word.load(Relaxed)));
            self.words_read += count;
            Event::Samples
        };
        self.records_read += 1;
        shared.words_read.store(self.words_read, Release);
        shared.records_read.store(self.records_read, Release);
        event
    }
}

fn known(value: u64) -> Option<u64> {
    (value != UNKNOWN).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_WAIT: Duration = Duration::ZERO;

    fn small(words: usize, records: usize) -> (Writer, Reader) {
        sized_queue(Layout::I16, 1, words, records).unwrap()
    }

    fn bytes(values: std::ops::Range<i16>) -> Vec<u8> {
        values.flat_map(i16::to_le_bytes).collect()
    }

    fn lost(first_frame: u64, frames: Option<u64>, cause: LossCause) -> Event {
        Event::Lost(Loss {
            first_frame,
            frames,
            cause,
        })
    }

    #[test]
    fn gives_the_same_samples_across_the_end_of_the_memory() {
        let (mut writer, mut reader) = small(8, 8);
        let mut block = Block::default();
        for n in 0..50_i16 {
            writer.write(&bytes(n * 5..n * 5 + 5), None, Some(n as u64));
            assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
            let expected: Vec<u32> = (n * 5..n * 5 + 5).map(|value| value as u32).collect();
            assert_eq!(block.words(), expected);
            assert_eq!(block.first_frame(), n as u64 * 5);
            assert_eq!(block.time_ns(), Some(n as u64));
        }
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Timeout);
    }

    #[test]
    fn a_full_queue_gives_the_exact_gap() {
        let (mut writer, mut reader) = small(8, 8);
        let mut block = Block::default();
        writer.write(&bytes(0..8), None, None);
        writer.write(&bytes(8..11), None, None);
        writer.write(&bytes(11..13), None, None);
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
        writer.write(&bytes(13..15), None, None);
        assert_eq!(
            reader.read(&mut block, NO_WAIT),
            lost(8, Some(5), LossCause::QueueFull)
        );
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
        assert_eq!(block.first_frame(), 13);
        assert_eq!(block.words(), [13, 14]);
    }

    #[test]
    fn a_queue_without_free_records_loses_no_information() {
        let (mut writer, mut reader) = small(64, 2);
        let mut block = Block::default();
        for n in 0..4 {
            writer.write(&bytes(n..n + 1), None, None);
        }
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
        // One record is free, but the gap and the block need two.
        writer.write(&bytes(4..5), None, None);
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
        writer.write(&bytes(5..6), None, None);
        assert_eq!(
            reader.read(&mut block, NO_WAIT),
            lost(2, Some(3), LossCause::QueueFull)
        );
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
        assert_eq!((block.first_frame(), block.words()), (5, &[5][..]));
    }

    #[test]
    fn finds_a_jump_of_the_device_counter() {
        let (mut writer, mut reader) = small(64, 16);
        let mut block = Block::default();
        writer.write(&bytes(0..4), Some(1000), None);
        writer.write(&bytes(4..8), Some(1004), None);
        writer.write(&bytes(8..12), Some(1018), None);
        writer.write(&bytes(12..16), Some(7), None);
        writer.write(&bytes(16..20), None, None);
        writer.write(&bytes(20..24), Some(15), None);
        writer.end(End::Removed);

        let mut events = Vec::new();
        loop {
            let event = reader.read(&mut block, NO_WAIT);
            events.push((event, block.first_frame()));
            if matches!(event, Event::Ended(_)) {
                break;
            }
        }
        assert_eq!(
            events,
            [
                (Event::Samples, 0),
                (Event::Samples, 4),
                (lost(8, Some(10), LossCause::Device), 4),
                (Event::Samples, 18),
                (lost(22, None, LossCause::Device), 18),
                (Event::Samples, 22),
                (Event::Samples, 26),
                (Event::Samples, 30),
                (Event::Ended(End::Removed), 30),
            ]
        );
    }

    #[test]
    fn reports_a_gap_at_the_end_and_a_part_of_a_frame() {
        let (mut writer, mut reader) = small(4, 4);
        let mut block = Block::default();
        writer.write(&bytes(0..4), None, None);
        writer.write(&bytes(4..6), None, None);
        writer.end(End::Failed(-32));
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
        assert_eq!(
            reader.read(&mut block, NO_WAIT),
            lost(4, Some(2), LossCause::QueueFull)
        );
        for _ in 0..2 {
            assert_eq!(
                reader.read(&mut block, NO_WAIT),
                Event::Ended(End::Failed(-32))
            );
        }

        let (mut writer, mut reader) = small(4, 4);
        writer.write(&[1, 0, 2], None, None);
        drop(writer);
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Samples);
        assert_eq!(block.words(), [1]);
        assert_eq!(
            reader.read(&mut block, NO_WAIT),
            lost(1, None, LossCause::Device)
        );
        assert_eq!(reader.read(&mut block, NO_WAIT), Event::Ended(End::Stopped));
    }

    #[test]
    fn a_block_larger_than_the_queue_is_a_gap() {
        let (mut writer, mut reader) = small(4, 4);
        writer.write(&bytes(0..5), None, None);
        writer.lost(Some(2));
        writer.end(End::RateChanged(44_100));
        let mut block = Block::default();
        assert_eq!(
            reader.read(&mut block, NO_WAIT),
            lost(0, Some(7), LossCause::QueueFull)
        );
        assert_eq!(
            reader.read(&mut block, NO_WAIT),
            Event::Ended(End::RateChanged(44_100))
        );
    }

    /// Two threads at full speed with a queue that is much too small. Each frame
    /// must be in a block or in a gap, one time, and with the correct value.
    #[test]
    fn two_threads_account_for_each_frame() {
        const FRAMES: u32 = 400_000;
        let (mut writer, mut reader) = sized_queue(Layout::I32, 2, 256, 8).unwrap();
        let thread = std::thread::spawn(move || {
            let mut position = 0;
            let mut size = 1;
            let mut bytes = Vec::new();
            while position < FRAMES {
                let end = (position + size).min(FRAMES);
                bytes.clear();
                for frame in position..end {
                    bytes.extend(frame.to_le_bytes());
                    bytes.extend((!frame).to_le_bytes());
                }
                writer.write(&bytes, Some(u64::from(position)), None);
                position = end;
                size = size % 61 + 1;
                if position % 5 == 0 {
                    std::thread::yield_now();
                }
            }
            writer.end(End::Removed);
        });
        let mut block = Block::default();
        let mut next = 0_u64;
        let mut received = 0_u64;
        loop {
            match reader.read(&mut block, Duration::from_secs(30)) {
                Event::Samples => {
                    assert_eq!(block.first_frame(), next);
                    for frame in block.words().as_chunks::<2>().0 {
                        assert_eq!(u64::from(frame[0]), next);
                        assert_eq!(frame[1], !frame[0]);
                        next += 1;
                        received += 1;
                    }
                }
                Event::Lost(loss) => {
                    assert_eq!(loss.first_frame, next);
                    assert_eq!(loss.cause, LossCause::QueueFull);
                    next += loss.frames.unwrap();
                }
                Event::Ended(reason) => {
                    assert_eq!(reason, End::Removed);
                    break;
                }
                Event::PathChanged(_) | Event::Timeout => panic!("the writer stopped"),
            }
        }
        thread.join().unwrap();
        assert_eq!(next, u64::from(FRAMES));
        assert!(received > 0);
    }

    #[test]
    fn has_two_seconds_of_memory() {
        let (mut writer, _reader) = queue(Layout::I24, 2, 192_000).unwrap();
        let block = vec![0; 32 * 6];
        let mut frames = 0;
        while writer.has_room(32) {
            writer.write(&block, None, None);
            frames += 32;
        }
        assert!(frames >= 2 * 192_000 - 64, "{frames}");
    }
}
