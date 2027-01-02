// SPDX-License-Identifier: AGPL-3.0-only

//! The log of the program, and the files of the debug mode.
//!
//! One thread writes all the files, so that no other thread waits for the
//! drive. If its queue is full, a line is lost, and the log says how many. To
//! protect a USB drive, the usual lines go to the drive once each minute.
//! Warnings and errors go there immediately.
//!
//! Each line has the time, the level, a fixed code and a text in English.

use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The number of entries that can wait.
const QUEUE: usize = 4096;
/// The longest time that a usual line waits for the drive.
const WRITE_INTERVAL: Duration = Duration::from_secs(60);
/// The size of one log file, and the number of files.
const LOG_SIZE: u64 = 10_000_000;
const LOG_FILES: u32 = 10;
/// The size of one file of the debug log.
const DEBUG_FILE_SIZE: u64 = 10_000_000;

/// The importance of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
    Info,
    /// Only in the debug log.
    Debug,
}

/// The files at the start of a debug session.
#[derive(Debug)]
pub struct DebugStart {
    /// The folder for all sessions.
    pub folder: PathBuf,
    /// The maximum size of all sessions, in bytes.
    pub max_size: u64,
    /// The content of `system.json`.
    pub system: String,
    /// The content of the configuration file.
    pub config: Vec<u8>,
}

enum Entry {
    Line(Level, String),
    Performance(String),
    StartDebug(Box<DebugStart>),
    DebugSize(u64),
    StopDebug,
    End,
}

/// The log. All clones write to the same files.
#[derive(Clone, Debug)]
pub struct Log(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    sender: SyncSender<Entry>,
    lost: Arc<AtomicU64>,
    debug: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Log {
    /// Starts the log in this folder.
    pub fn start(folder: &Path) -> io::Result<Self> {
        let log = LogFile::open(folder)?;
        let (sender, receiver) = sync_channel(QUEUE);
        let lost = Arc::new(AtomicU64::new(0));
        let writer = Writer {
            log,
            debug: None,
            lost: Arc::clone(&lost),
            failed: false,
        };
        let thread = std::thread::Builder::new()
            .name("log".into())
            .spawn(move || writer.run(&receiver))?;
        Ok(Self(Arc::new(Inner {
            sender,
            lost,
            debug: AtomicBool::new(false),
            thread: Mutex::new(Some(thread)),
        })))
    }

    pub fn error(&self, code: &str, text: &str) {
        self.line(Level::Error, code, text);
    }

    pub fn warning(&self, code: &str, text: &str) {
        self.line(Level::Warning, code, text);
    }

    pub fn info(&self, code: &str, text: &str) {
        self.line(Level::Info, code, text);
    }

    /// A line for the debug mode only. The text is a function, so that it needs
    /// no time if the debug mode is off.
    pub fn debug(&self, code: &str, text: impl FnOnce() -> String) {
        if self.debug_mode() {
            self.line(Level::Debug, code, &text());
        }
    }

    /// One line of JSON for `performance.jsonl`.
    pub fn performance(&self, text: impl FnOnce() -> String) {
        if self.debug_mode() {
            self.send(Entry::Performance(text()));
        }
    }

    pub fn debug_mode(&self) -> bool {
        self.0.debug.load(Ordering::Relaxed)
    }

    pub fn start_debug(&self, start: DebugStart) {
        // This entry must not be lost, so it can wait.
        if self
            .0
            .sender
            .send(Entry::StartDebug(Box::new(start)))
            .is_ok()
        {
            self.0.debug.store(true, Ordering::Relaxed);
        }
    }

    pub fn set_debug_size(&self, size: u64) {
        let _ = self.0.sender.send(Entry::DebugSize(size));
    }

    pub fn stop_debug(&self) {
        self.0.debug.store(false, Ordering::Relaxed);
        let _ = self.0.sender.send(Entry::StopDebug);
    }

    /// Writes all lines that wait, and closes the files. Later lines are lost.
    pub fn end(&self) {
        let thread = self
            .0
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = self.0.sender.send(Entry::End);
            let _ = thread.join();
        }
    }

    fn line(&self, level: Level, code: &str, text: &str) {
        self.send(Entry::Line(level, line(level, code, text)));
    }

    fn send(&self, entry: Entry) {
        if let Err(TrySendError::Full(_)) = self.0.sender.try_send(entry) {
            self.0.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn line(level: Level, code: &str, text: &str) -> String {
    let level = match level {
        Level::Error => "ERROR",
        Level::Warning => "WARNING",
        Level::Info => "INFO",
        Level::Debug => "DEBUG",
    };
    let mut line = format!("{} {level} {code} ", crate::time::now());
    // One event is always one line, also if a text from outside is strange.
    for sign in text.chars() {
        if sign.is_control() {
            line.extend(sign.escape_default());
        } else {
            line.push(sign);
        }
    }
    line.push('\n');
    line
}

/// The thread that writes the files.
struct Writer {
    log: LogFile,
    debug: Option<DebugFiles>,
    lost: Arc<AtomicU64>,
    /// The user already has the message about the drive.
    failed: bool,
}

impl Writer {
    fn run(mut self, receiver: &Receiver<Entry>) {
        // The first lines that wait for the drive came at this time.
        let mut waiting: Option<Instant> = None;
        loop {
            let time = waiting.map_or(WRITE_INTERVAL, |start| {
                WRITE_INTERVAL.saturating_sub(start.elapsed())
            });
            let result = match receiver.recv_timeout(time) {
                Ok(Entry::End) | Err(RecvTimeoutError::Disconnected) => {
                    let result = self.report_lost().and_then(|()| self.flush());
                    self.check(result);
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {
                    waiting = None;
                    self.report_lost().and_then(|()| self.flush())
                }
                Ok(entry) => {
                    let urgent = matches!(entry, Entry::Line(Level::Error | Level::Warning, _));
                    let result = self.entry(entry);
                    let late = waiting.is_some_and(|start| start.elapsed() >= WRITE_INTERVAL);
                    if urgent || late {
                        waiting = None;
                        result
                            .and_then(|()| self.report_lost())
                            .and_then(|()| self.flush())
                    } else {
                        waiting.get_or_insert_with(Instant::now);
                        result
                    }
                }
            };
            self.check(result);
        }
    }

    fn entry(&mut self, entry: Entry) -> io::Result<()> {
        match entry {
            Entry::Line(level, text) => {
                if let Some(debug) = &mut self.debug {
                    debug.line(&text)?;
                }
                if level != Level::Debug {
                    self.log.line(&text)?;
                }
                Ok(())
            }
            Entry::Performance(text) => match &mut self.debug {
                Some(debug) => debug.performance(&text),
                None => Ok(()),
            },
            Entry::StartDebug(start) => {
                self.debug = Some(DebugFiles::new(&start)?);
                Ok(())
            }
            Entry::DebugSize(size) => {
                if let Some(debug) = &mut self.debug {
                    debug.max_size = size;
                }
                Ok(())
            }
            Entry::StopDebug => match self.debug.take() {
                Some(mut debug) => debug.flush(),
                None => Ok(()),
            },
            // `run` uses this entry.
            Entry::End => Ok(()),
        }
    }

    fn report_lost(&mut self) -> io::Result<()> {
        match self.lost.swap(0, Ordering::Relaxed) {
            0 => Ok(()),
            count => {
                let text = format!("{count} log entries are lost, because the queue was full");
                self.entry(Entry::Line(
                    Level::Warning,
                    line(Level::Warning, "log-lost", &text),
                ))
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(debug) = &mut self.debug {
            debug.flush()?;
        }
        self.log.file.flush()
    }

    /// overseer continues if the drive has a fault. The user gets one message.
    fn check(&mut self, result: io::Result<()>) {
        match result {
            Ok(()) => self.failed = false,
            Err(error) if !self.failed => {
                self.failed = true;
                crate::console::message(&format!("overseer cannot write a log file: {error}"));
            }
            Err(_) => {}
        }
    }
}

/// `overseer.log`, and the older files `overseer-1.log` to `overseer-9.log`.
struct LogFile {
    folder: PathBuf,
    file: BufWriter<File>,
    size: u64,
}

impl LogFile {
    fn open(folder: &Path) -> io::Result<Self> {
        let file = File::options()
            .create(true)
            .append(true)
            .open(folder.join("overseer.log"))?;
        let size = file.metadata()?.len();
        Ok(Self {
            folder: folder.to_owned(),
            file: BufWriter::new(file),
            size,
        })
    }

    fn line(&mut self, text: &str) -> io::Result<()> {
        if self.size >= LOG_SIZE {
            self.next_file()?;
        }
        self.size += text.len() as u64;
        self.file.write_all(text.as_bytes())
    }

    fn next_file(&mut self) -> io::Result<()> {
        self.file.flush()?;
        let name = |number: u32| self.folder.join(format!("overseer-{number}.log"));
        for number in (1..LOG_FILES - 1).rev() {
            match fs::rename(name(number), name(number + 1)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        // Windows cannot rename a file that is open with the usual rights of
        // some programs, but it can rename our own.
        fs::rename(self.folder.join("overseer.log"), name(1))?;
        *self = Self::open(&self.folder)?;
        Ok(())
    }
}

/// The files of one debug session.
struct DebugFiles {
    /// The folder for all sessions.
    all: PathBuf,
    session: PathBuf,
    max_size: u64,
    log: BufWriter<File>,
    log_size: u64,
    /// The number of the debug log file. A long session has many files.
    number: u32,
    performance: BufWriter<File>,
    performance_size: u64,
}

impl DebugFiles {
    fn new(start: &DebugStart) -> io::Result<Self> {
        let session = start.folder.join(crate::time::file_name());
        fs::create_dir_all(&session)?;
        fs::write(session.join("system.json"), &start.system)?;
        fs::write(session.join("config.txt"), &start.config)?;
        let mut files = Self {
            all: start.folder.clone(),
            log: BufWriter::new(File::create(session.join(debug_name(1)))?),
            log_size: 0,
            number: 1,
            performance: BufWriter::new(File::create(session.join(performance_name(1)))?),
            performance_size: 0,
            max_size: start.max_size,
            session,
        };
        files.remove_old()?;
        Ok(files)
    }

    fn line(&mut self, text: &str) -> io::Result<()> {
        self.log_size += text.len() as u64;
        self.log.write_all(text.as_bytes())?;
        self.next_files()
    }

    fn performance(&mut self, text: &str) -> io::Result<()> {
        self.performance_size += text.len() as u64 + 1;
        writeln!(self.performance, "{text}")?;
        self.next_files()
    }

    fn next_files(&mut self) -> io::Result<()> {
        if self.log_size < DEBUG_FILE_SIZE && self.performance_size < DEBUG_FILE_SIZE {
            return Ok(());
        }
        self.flush()?;
        self.number += 1;
        let log = File::create(self.session.join(debug_name(self.number)))?;
        let performance = File::create(self.session.join(performance_name(self.number)))?;
        self.log = BufWriter::new(log);
        self.performance = BufWriter::new(performance);
        self.log_size = 0;
        self.performance_size = 0;
        self.remove_old()
    }

    /// Removes the oldest files until there is space for the next two files.
    fn remove_old(&mut self) -> io::Result<()> {
        let mut files = Vec::new();
        for session in fs::read_dir(&self.all)? {
            let session = session?.path();
            if !session.is_dir() {
                continue;
            }
            for file in fs::read_dir(&session)? {
                let file = file?;
                files.push((file.path(), file.metadata()?.len()));
            }
        }
        // The names of the folders start with the time, and those of the files
        // end with a number.
        files.sort();
        let open = [debug_name(self.number), performance_name(self.number)];
        let small = ["system.json".to_owned(), "config.txt".to_owned()];
        let mut size: u64 = files.iter().map(|(_, size)| size).sum();
        for (path, file_size) in files {
            if size + 2 * DEBUG_FILE_SIZE <= self.max_size {
                break;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let current = path.parent() == Some(&self.session);
            if current && (open.contains(&name.to_string()) || small.contains(&name.to_string())) {
                continue;
            }
            fs::remove_file(&path)?;
            size -= file_size;
            if let Some(folder) = path.parent() {
                // Only an empty folder disappears.
                let _ = fs::remove_dir(folder);
            }
        }
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.log.flush()?;
        self.performance.flush()
    }
}

fn debug_name(number: u32) -> String {
    format!("debug-{number:05}.log")
}

fn performance_name(number: u32) -> String {
    format!("performance-{number:05}.jsonl")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn one_event_is_one_line() {
        let line = line(Level::Warning, "code", "a\nb\u{1b}[31m é");
        assert!(
            line.ends_with(" WARNING code a\\nb\\u{1b}[31m é\n"),
            "{line}"
        );
    }

    #[test]
    fn writes_all_lines_at_the_end() {
        let folder = TestFolder::new("log-end");
        let log = Log::start(folder.path()).unwrap();
        for number in 0..1000 {
            log.info("test", &number.to_string());
        }
        log.debug("test", || "not in the log".into());
        log.end();
        let text = read(&folder.path().join("overseer.log"));
        assert_eq!(text.lines().count(), 1000);
        assert!(text.ends_with(" INFO test 999\n"));
    }

    #[test]
    fn the_log_has_a_maximum_size() {
        let folder = TestFolder::new("log-size");
        fs::write(folder.path().join("overseer-9.log"), "old").unwrap();
        let mut file = LogFile::open(folder.path()).unwrap();
        for number in 1..=12 {
            file.size = LOG_SIZE;
            file.line(&format!("{number}\n")).unwrap();
        }
        file.file.flush().unwrap();
        assert_eq!(read(&folder.path().join("overseer.log")), "12\n");
        assert_eq!(read(&folder.path().join("overseer-1.log")), "11\n");
        assert_eq!(read(&folder.path().join("overseer-9.log")), "3\n");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 10);
    }

    #[test]
    fn a_debug_session_has_its_files() {
        let folder = TestFolder::new("log-debug");
        let log = Log::start(folder.path()).unwrap();
        log.start_debug(DebugStart {
            folder: folder.path().join("debug"),
            max_size: 100_000_000,
            system: "{}".into(),
            config: b"language = 'en'".to_vec(),
        });
        log.debug("detail", || "text".into());
        log.performance(|| "{\"a\":1}".into());
        log.stop_debug();
        log.debug("detail", || "too late".into());
        log.end();
        let session = fs::read_dir(folder.path().join("debug"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(read(&session.join(debug_name(1))).ends_with(" DEBUG detail text\n"));
        assert_eq!(read(&session.join(performance_name(1))), "{\"a\":1}\n");
        assert_eq!(read(&session.join("config.txt")), "language = 'en'");
        assert_eq!(read(&folder.path().join("overseer.log")), "");
    }

    #[test]
    fn old_debug_files_disappear_at_the_limit() {
        let folder = TestFolder::new("log-debug-size");
        let old = folder.path().join("2000-01-01-000000-000");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("debug-00001.log"), vec![b'x'; 2000]).unwrap();
        let mut files = DebugFiles::new(&DebugStart {
            folder: folder.path().to_owned(),
            max_size: 2 * DEBUG_FILE_SIZE + 2500,
            system: "{}".into(),
            config: Vec::new(),
        })
        .unwrap();
        assert!(old.exists());
        for _ in 0..3 {
            files.line(&"y".repeat(1000)).unwrap();
            files.log_size = DEBUG_FILE_SIZE;
            files.line("").unwrap();
        }
        assert!(!old.exists());
        let session = files.session.clone();
        assert!(!session.join(debug_name(1)).exists());
        assert!(session.join(debug_name(3)).exists());
        assert!(session.join(debug_name(4)).exists());
        assert!(session.join("system.json").exists());
    }
}
