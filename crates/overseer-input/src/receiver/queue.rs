// SPDX-License-Identifier: AGPL-3.0-only

//! The queue between a receiver and the measurements.
//!
//! All the memory is reserved at the start. The thread of the receiver never
//! waits and never reserves memory: if the measurements are too slow, it
//! discards samples, and the next block contains the exact number of them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{
    Receiver as Output, RecvTimeoutError, SyncSender, TryRecvError, TrySendError, sync_channel,
};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Makes a queue with a fixed number of blocks.
///
/// `block_bytes` is the largest block that the receiver writes.
/// `settings` is a number of your choice. Each block contains it, so that you
/// know which settings of the receiver apply to the block.
///
/// # Panics
///
/// If `blocks` or `block_bytes` is zero.
#[must_use]
pub fn queue(blocks: usize, block_bytes: usize, settings: u64) -> (BlockWriter, BlockReader) {
    assert!(blocks > 0 && block_bytes > 0, "the queue has no space");
    let (full_in, full_out) = sync_channel(blocks);
    let (empty_in, empty_out) = sync_channel(blocks);
    for _ in 0..blocks {
        empty_in
            .try_send(Vec::with_capacity(block_bytes))
            .expect("the queue has a place for each block");
    }
    let finish = Arc::new(Mutex::new(None));
    let writer = BlockWriter {
        full: full_in,
        empty: empty_out,
        empty_in,
        finish: Arc::clone(&finish),
        block_bytes,
        next_sample: 0,
        gap: Gap::None,
        settings,
    };
    let reader = BlockReader {
        full: full_out,
        finish,
    };
    (writer, reader)
}

/// The samples that are missing before a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gap {
    /// No samples are missing.
    #[default]
    None,
    /// This number of samples is missing.
    Samples(u64),
    /// Samples are missing, but the receiver does not know how many.
    Unknown,
}

impl Gap {
    /// The two gaps together. An unknown length stays unknown.
    #[must_use]
    pub fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unknown, _) | (_, Self::Unknown) => Self::Unknown,
            (Self::None, gap) | (gap, Self::None) => gap,
            (Self::Samples(a), Self::Samples(b)) => Self::Samples(a + b),
        }
    }
}

/// The samples of a block, in the format of the converter.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Samples<'a> {
    /// I and Q in turn, with 8 bits each. The value of zero is 127.5.
    U8(&'a [u8]),
}

impl Samples<'_> {
    /// The number of samples. One I and one Q value together are one sample.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::U8(bytes) => bytes.len() / 2,
        }
    }

    /// True if there are no samples.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Some samples that follow each other without a gap.
///
/// The memory goes back to the queue when you drop the block. Thus do not
/// keep a block longer than necessary.
#[derive(Debug)]
pub struct Block {
    bytes: Vec<u8>,
    empty: SyncSender<Vec<u8>>,
    /// The number of the first sample since the start. It includes the missing
    /// samples, but not those of a [`Gap::Unknown`].
    pub first_sample: u64,
    /// The time when the block came from the receiver.
    pub time: Instant,
    /// The number of the settings, from [`queue`].
    pub settings: u64,
    /// The samples that are missing before this block. No measurement can
    /// continue across a gap.
    pub gap_before: Gap,
}

impl Block {
    /// The samples.
    #[must_use]
    pub fn samples(&self) -> Samples<'_> {
        Samples::U8(&self.bytes)
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // If this is not possible, the receiver does not exist any more.
        let _ = self.empty.try_send(std::mem::take(&mut self.bytes));
    }
}

/// The reason why there are no more blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum End {
    /// The program stopped the receiver.
    Stopped,
    /// The recording is complete.
    Complete,
    /// The receiver does not answer. The cause is usually that a person
    /// disconnected it.
    Removed,
    /// The receiver or its driver had an error.
    Failed(String),
}

/// The end of the samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finish {
    /// The reason.
    pub reason: End,
    /// The samples that are missing after the last block.
    pub gap_before: Gap,
}

/// The end of the queue for the receiver.
#[derive(Debug)]
pub struct BlockWriter {
    full: SyncSender<Block>,
    empty: Output<Vec<u8>>,
    empty_in: SyncSender<Vec<u8>>,
    finish: Arc<Mutex<Option<Finish>>>,
    block_bytes: usize,
    next_sample: u64,
    gap: Gap,
    settings: u64,
}

impl BlockWriter {
    /// The largest number of bytes in one block.
    #[must_use]
    pub fn block_bytes(&self) -> usize {
        self.block_bytes
    }

    /// Copies samples into the queue and does not wait.
    ///
    /// If the queue is full, the samples are lost, and the next block contains
    /// their number. Returns false if there is no reader any more.
    ///
    /// # Panics
    ///
    /// If `bytes` is larger than a block, or if it contains only a part of a sample.
    pub fn write(&mut self, bytes: &[u8], time: Instant) -> bool {
        self.check(bytes);
        match self.empty.try_recv() {
            Ok(buffer) => self.send(buffer, bytes, time),
            Err(TryRecvError::Empty) => {
                self.lose(Gap::Samples(bytes.len() as u64 / 2));
                true
            }
            Err(TryRecvError::Disconnected) => unreachable!("the writer has its own sender"),
        }
    }

    /// As [`write`](Self::write), but it waits for space. Only for sources that
    /// can wait, for example a file. Returns false also if `stop` becomes true.
    ///
    /// # Panics
    ///
    /// As [`write`](Self::write).
    pub fn write_and_wait(&mut self, bytes: &[u8], stop: &AtomicBool, time: Instant) -> bool {
        /// The time after which the function looks if it must stop.
        const CHECK: Duration = Duration::from_millis(20);
        self.check(bytes);
        loop {
            match self.empty.recv_timeout(CHECK) {
                Ok(buffer) => return self.send(buffer, bytes, time),
                Err(_) if self.has_reader() && !stop.load(Ordering::Relaxed) => {}
                Err(_) => return false,
            }
        }
    }

    /// Records that samples are missing before the next block.
    pub fn lose(&mut self, gap: Gap) {
        if let Gap::Samples(number) = gap {
            self.next_sample += number;
        }
        self.gap = self.gap.and(gap);
    }

    /// Records the end. The reader first gets the blocks that are in the queue.
    pub fn finish(self, reason: End) {
        *self.finish.lock().unwrap_or_else(PoisonError::into_inner) = Some(Finish {
            reason,
            gap_before: self.gap,
        });
    }

    fn check(&self, bytes: &[u8]) {
        assert!(bytes.len() <= self.block_bytes, "the block is too large");
        assert!(
            bytes.len().is_multiple_of(2),
            "a part of a sample is missing"
        );
    }

    /// The reader has the only other reference to `finish`.
    fn has_reader(&self) -> bool {
        Arc::strong_count(&self.finish) > 1
    }

    fn send(&mut self, mut buffer: Vec<u8>, bytes: &[u8], time: Instant) -> bool {
        buffer.clear();
        buffer.extend_from_slice(bytes);
        let block = Block {
            bytes: buffer,
            empty: self.empty_in.clone(),
            first_sample: self.next_sample,
            time,
            settings: self.settings,
            gap_before: self.gap,
        };
        self.next_sample += bytes.len() as u64 / 2;
        self.gap = Gap::None;
        match self.full.try_send(block) {
            Ok(()) => true,
            Err(TrySendError::Disconnected(_)) => false,
            Err(TrySendError::Full(_)) => unreachable!("the queue has a place for each block"),
        }
    }
}

/// The end of the queue for the measurements.
#[derive(Debug)]
pub struct BlockReader {
    full: Output<Block>,
    finish: Arc<Mutex<Option<Finish>>>,
}

impl BlockReader {
    /// Waits for the next block.
    ///
    /// Returns `Ok(None)` if no block came during this time.
    ///
    /// # Errors
    ///
    /// There are no more blocks. The error contains the reason.
    pub fn next(&self, wait: Duration) -> Result<Option<Block>, Finish> {
        match self.full.recv_timeout(wait) {
            Ok(block) => Ok(Some(block)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(self
                .finish
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
                .unwrap_or_else(|| Finish {
                    reason: End::Failed("the thread of the receiver stopped".to_owned()),
                    gap_before: Gap::Unknown,
                })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Block, BlockReader, End, Finish, Gap, Samples, queue};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    const WAIT: Duration = Duration::from_secs(10);

    fn next(reader: &BlockReader) -> Block {
        reader.next(WAIT).unwrap().unwrap()
    }

    #[test]
    fn a_slow_reader_gets_a_gap_with_the_exact_length() {
        let (mut writer, reader) = queue(2, 2000, 7);
        let now = Instant::now();
        assert!(writer.write(&[1; 2000], now));
        assert!(writer.write(&[2; 2000], now));
        // The queue is full. These samples are lost.
        assert!(writer.write(&[3; 2000], now));
        assert!(writer.write(&[4; 512], now));
        let first = next(&reader);
        assert_eq!((first.first_sample, first.gap_before), (0, Gap::None));
        assert_eq!(first.samples(), Samples::U8(&[1; 2000]));
        assert_eq!((first.settings, first.time), (7, now));
        drop(first);
        assert!(writer.write(&[5; 100], now));
        let second = next(&reader);
        assert_eq!((second.first_sample, second.gap_before), (1000, Gap::None));
        let third = next(&reader);
        assert_eq!(third.samples(), Samples::U8(&[5; 100]));
        assert_eq!(third.first_sample, 3256);
        assert_eq!(third.gap_before, Gap::Samples(1256));
    }

    #[test]
    fn a_loss_with_an_unknown_length_stays_unknown() {
        let (mut writer, reader) = queue(2, 100, 0);
        writer.lose(Gap::Samples(10));
        writer.lose(Gap::Unknown);
        writer.lose(Gap::Samples(5));
        assert!(writer.write(&[0; 100], Instant::now()));
        let block = next(&reader);
        assert_eq!((block.first_sample, block.gap_before), (15, Gap::Unknown));
    }

    #[test]
    fn the_end_comes_after_the_last_block() {
        let (mut writer, reader) = queue(1, 100, 0);
        assert!(writer.write(&[0; 100], Instant::now()));
        assert!(writer.write(&[0; 60], Instant::now()));
        writer.finish(End::Removed);
        assert_eq!(next(&reader).samples().len(), 50);
        let end = Finish {
            reason: End::Removed,
            gap_before: Gap::Samples(30),
        };
        assert_eq!(reader.next(WAIT).unwrap_err(), end);
        assert_eq!(reader.next(WAIT).unwrap_err(), end);
    }

    #[test]
    fn a_thread_that_stops_without_a_reason_is_an_error() {
        let (writer, reader) = queue(1, 100, 0);
        assert!(reader.next(Duration::ZERO).unwrap().is_none());
        drop(writer);
        let end = reader.next(WAIT).unwrap_err();
        assert!(matches!(end.reason, End::Failed(_)));
        assert_eq!(end.gap_before, Gap::Unknown);
    }

    #[test]
    fn the_writer_sees_that_there_is_no_reader() {
        let stop = AtomicBool::new(false);
        let (mut writer, reader) = queue(1, 100, 0);
        assert!(writer.write_and_wait(&[0; 100], &stop, Instant::now()));
        drop(reader);
        assert!(!writer.write_and_wait(&[0; 100], &stop, Instant::now()));
    }

    #[test]
    fn the_queue_uses_the_same_memory_again() {
        let (mut writer, reader) = queue(3, 4096, 0);
        let mut places = std::collections::BTreeSet::new();
        for _ in 0..1000 {
            assert!(writer.write(&[9; 4096], Instant::now()));
            let block = next(&reader);
            let Samples::U8(bytes) = block.samples();
            places.insert(bytes.as_ptr());
        }
        assert!(places.len() <= 3);
    }
}
