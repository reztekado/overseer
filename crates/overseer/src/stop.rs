// SPDX-License-Identifier: AGPL-3.0-only

//! The request to stop: the key q, Ctrl+C, and the signals of the system.
//!
//! The first request stops overseer in the usual way: it completes the results
//! and writes the report. A second Ctrl+C stops it immediately.
//!
//! On Windows, the close of the console also gives a signal. Windows then stops
//! the process almost immediately, so the report can be missing.

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal;

use crate::console;
use crate::exit::Exit;

/// The time between two checks if the key thread must stop.
const KEY_INTERVAL: Duration = Duration::from_millis(200);

/// The request to stop. All clones are the same request.
#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<(Mutex<bool>, Condvar)>);

impl Stop {
    /// The user or the system asks overseer to stop.
    pub fn request(&self) {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.0.1.notify_all();
    }

    pub fn requested(&self) -> bool {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for the request. Gives `true` if it came before the time ended.
    pub fn wait(&self, time: Duration) -> bool {
        let requested = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (requested, _) = self
            .0
            .1
            .wait_timeout_while(requested, time, |requested| !*requested)
            .unwrap_or_else(PoisonError::into_inner);
        *requested
    }

    /// Ctrl+C or a signal. The second one stops the program immediately.
    fn interrupt(&self) {
        if self.requested() {
            restore_terminal();
            std::process::exit(Exit::NotMeasured.code().into());
        }
        self.request();
    }

    fn key(&self, key: KeyEvent) {
        // Windows also tells when the user releases the key.
        if key.kind != KeyEventKind::Press {
            return;
        }
        match key.code {
            KeyCode::Char('c' | 'C') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.interrupt();
            }
            // A key that the user holds comes many times. Thus q never stops
            // the program immediately.
            KeyCode::Char('q' | 'Q')
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.request();
            }
            _ => {}
        }
    }
}

/// Receives the keys and the signals until the end of its life.
#[derive(Debug)]
pub struct Listener {
    end: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    /// Starts to listen. Without a terminal, for example as a service, only the
    /// signals operate.
    ///
    /// Do this one time in a process.
    pub fn start(stop: &Stop) -> Result<Self, String> {
        let signal = stop.clone();
        ctrlc::set_handler(move || signal.interrupt()).map_err(|error| error.to_string())?;

        let end = Arc::new(AtomicBool::new(false));
        let mut listener = Self { end, thread: None };
        if std::io::stdin().is_terminal() && terminal::enable_raw_mode().is_ok() {
            console::set_single_keys(true);
            let end = Arc::clone(&listener.end);
            let stop = stop.clone();
            let thread = std::thread::Builder::new()
                .name("keys".into())
                .spawn(move || read_keys(&stop, &end));
            match thread {
                Ok(thread) => listener.thread = Some(thread),
                Err(error) => {
                    restore_terminal();
                    return Err(error.to_string());
                }
            }
        }
        Ok(listener)
    }

    /// The key q operates.
    pub fn has_keys(&self) -> bool {
        self.thread.is_some()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.end.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            // A panic is already in the log.
            let _ = thread.join();
            restore_terminal();
        }
    }
}

/// Puts the terminal back into its usual mode. It is not a problem to do this
/// more than one time.
pub fn restore_terminal() {
    let _ = terminal::disable_raw_mode();
    console::set_single_keys(false);
}

fn read_keys(stop: &Stop, end: &AtomicBool) {
    while !end.load(Ordering::SeqCst) {
        match crossterm::event::poll(KEY_INTERVAL) {
            Ok(false) => {}
            Ok(true) => match crossterm::event::read() {
                Ok(Event::Key(key)) => stop.key(key),
                Ok(_) => {}
                Err(_) => return,
            },
            // The terminal is not there any more.
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_q_and_ctrl_c_stop() {
        let press = |code, modifiers| {
            let stop = Stop::default();
            stop.key(KeyEvent::new(code, modifiers));
            stop.requested()
        };
        assert!(press(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
        assert!(press(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!press(KeyCode::Char('c'), KeyModifiers::NONE));
        assert!(!press(KeyCode::Char('q'), KeyModifiers::CONTROL));
        assert!(!press(KeyCode::Enter, KeyModifiers::NONE));
    }

    #[test]
    fn the_release_of_a_key_does_nothing() {
        let stop = Stop::default();
        let mut key = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        key.kind = KeyEventKind::Release;
        stop.key(key);
        assert!(!stop.requested());
    }

    #[test]
    fn a_held_q_does_not_stop_the_process() {
        let stop = Stop::default();
        for _ in 0..10 {
            stop.key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        }
        assert!(stop.requested());
    }

    #[test]
    fn a_wait_ends_with_the_request() {
        let stop = Stop::default();
        assert!(!stop.wait(Duration::from_millis(1)));
        let other = stop.clone();
        let thread = std::thread::spawn(move || other.wait(Duration::from_secs(60)));
        stop.request();
        assert!(thread.join().unwrap());
    }
}
