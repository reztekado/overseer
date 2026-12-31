// SPDX-License-Identifier: AGPL-3.0-only

//! A receiver that reads recorded or calculated samples.

use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Instant;

use super::{BlockWriter, Description, End, Error, Receiver, Settings, Wanted};

type Open = Box<dyn FnMut() -> io::Result<Box<dyn Read + Send>> + Send>;

/// Reads samples with 8 bits, I and Q in turn. The program `rtl_sdr` writes
/// files with this format.
///
/// It loses no samples: if the measurements are slow, it waits. Each start
/// begins again with the first sample.
pub struct RecordedReceiver {
    description: Description,
    settings: Settings,
    open: Open,
    running: Option<Running>,
}

struct Running {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl RecordedReceiver {
    /// Reads a file. It contains no settings, so you must supply them, together
    /// with the largest error of the crystal that made the recording.
    #[must_use]
    pub fn from_file(path: PathBuf, settings: Settings, crystal_tolerance_ppm: f64) -> Self {
        let name = path.display().to_string();
        Self::new(name, settings, crystal_tolerance_ppm, move || {
            std::fs::File::open(&path)
        })
    }

    /// Reads from a different source, for example a calculated signal.
    /// The receiver calls `open` at each start.
    pub fn new<R: Read + Send + 'static>(
        name: String,
        settings: Settings,
        crystal_tolerance_ppm: f64,
        mut open: impl FnMut() -> io::Result<R> + Send + 'static,
    ) -> Self {
        Self {
            description: Description {
                name,
                serial: String::new(),
                connector: None,
                bits: 8,
                crystal_tolerance_ppm,
                gains_db: settings.gain_db.into_iter().collect(),
            },
            settings,
            open: Box::new(move || Ok(Box::new(open()?))),
            running: None,
        }
    }
}

impl Receiver for RecordedReceiver {
    fn describe(&self) -> &Description {
        &self.description
    }

    /// Always returns the settings of the recording, because nobody can change them.
    fn configure(&mut self, _wanted: &Wanted) -> Result<Settings, Error> {
        if self.running.is_some() {
            return Err(Error::Running);
        }
        Ok(self.settings)
    }

    fn start(&mut self, queue: BlockWriter) -> Result<(), Error> {
        if self.running.is_some() {
            return Err(Error::Running);
        }
        let source = (self.open)()
            .map_err(|error| Error::System(format!("{}: {error}", self.description.name)))?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("recorded receiver".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                move || copy(source, queue, &stop)
            })
            .map_err(|error| Error::System(error.to_string()))?;
        self.running = Some(Running { stop, thread });
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.stop.store(true, Ordering::Relaxed);
            // A thread that stopped with a panic gives an end without a reason.
            let _ = running.thread.join();
        }
    }
}

impl Drop for RecordedReceiver {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Copies the source into the queue until its end.
fn copy(mut source: Box<dyn Read + Send>, mut queue: BlockWriter, stop: &AtomicBool) {
    let mut buffer = vec![0; queue.block_bytes()];
    let reason = loop {
        if stop.load(Ordering::Relaxed) {
            break End::Stopped;
        }
        let length = match fill(&mut *source, &mut buffer) {
            Ok(length) => length,
            Err(error) => break End::Failed(error.to_string()),
        };
        // A recording can end with only the I part of a sample.
        let whole = length - length % 2;
        if whole > 0 && !queue.write_and_wait(&buffer[..whole], stop, Instant::now()) {
            break End::Stopped;
        }
        if length < buffer.len() {
            break End::Complete;
        }
    };
    queue.finish(reason);
}

/// Reads until the buffer is full or the source is at its end.
fn fill(source: &mut dyn Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut length = 0;
    while length < buffer.len() {
        match source.read(&mut buffer[length..]) {
            Ok(0) => break,
            Ok(number) => length += number,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(length)
}

#[cfg(test)]
mod tests {
    use super::RecordedReceiver;
    use crate::receiver::{
        BlockReader, End, Error, Finish, Gap, Receiver, Samples, Settings, Wanted, queue,
    };
    use std::io::{self, Read};
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(10);
    const SETTINGS: Settings = Settings {
        centre_hz: 105.1e6,
        sample_rate: 2.4e6,
        gain_db: Some(20.7),
    };

    /// Gives the bytes in small parts, as a slow network does.
    struct Parts(io::Cursor<Vec<u8>>);

    impl Read for Parts {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let length = buffer.len().min(7);
            self.0.read(&mut buffer[..length])
        }
    }

    fn receiver(bytes: Vec<u8>) -> RecordedReceiver {
        RecordedReceiver::new("test".to_owned(), SETTINGS, 3.0, move || {
            Ok(Parts(io::Cursor::new(bytes.clone())))
        })
    }

    /// All the samples, and the reason for the end.
    fn read_all(reader: &BlockReader) -> (Vec<u8>, Finish) {
        let mut all = Vec::new();
        loop {
            match reader.next(WAIT) {
                Ok(block) => {
                    let block = block.unwrap();
                    assert_eq!(block.gap_before, Gap::None);
                    assert_eq!(block.first_sample, all.len() as u64 / 2);
                    let Samples::U8(bytes) = block.samples();
                    all.extend_from_slice(bytes);
                }
                Err(end) => return (all, end),
            }
        }
    }

    #[test]
    fn gives_each_sample_and_starts_again() {
        let bytes: Vec<u8> = (0..10_001_u32).map(|x| (x * x % 251) as u8).collect();
        let mut receiver = receiver(bytes.clone());
        for (blocks, size) in [(1, 2), (3, 1024), (4, 10_000), (2, 20_000)] {
            let (writer, reader) = queue(blocks, size, 0);
            receiver.start(writer).unwrap();
            let (all, end) = read_all(&reader);
            // The last byte is only the I part of a sample.
            assert_eq!(all, bytes[..10_000]);
            assert_eq!((end.reason, end.gap_before), (End::Complete, Gap::None));
            receiver.stop();
        }
    }

    #[test]
    fn uses_the_settings_of_the_recording() {
        let mut receiver = receiver(vec![0; 100]);
        let wanted = Wanted {
            centre_hz: 90e6,
            sample_rate: 1.2e6,
            gain_db: 0.0,
        };
        assert_eq!(receiver.configure(&wanted), Ok(SETTINGS));
        assert_eq!(receiver.describe().bits, 8);
        let (writer, _reader) = queue(1, 10, 0);
        receiver.start(writer).unwrap();
        assert_eq!(receiver.configure(&wanted), Err(Error::Running));
    }

    #[test]
    fn stops_when_nobody_reads() {
        let mut receiver = receiver(vec![0; 100_000]);
        let (writer, reader) = queue(1, 10, 0);
        receiver.start(writer).unwrap();
        receiver.stop();
        let (_, end) = read_all(&reader);
        assert_eq!(end.reason, End::Stopped);
    }

    #[test]
    fn a_missing_file_is_an_error() {
        let path = std::path::PathBuf::from("this file does not exist.bin");
        let mut receiver = RecordedReceiver::from_file(path, SETTINGS, 3.0);
        let (writer, _reader) = queue(1, 10, 0);
        let Err(Error::System(text)) = receiver.start(writer) else {
            panic!("the file must not exist");
        };
        assert!(text.contains("this file does not exist.bin"));
    }
}
