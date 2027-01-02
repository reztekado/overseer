// SPDX-License-Identifier: AGPL-3.0-only

//! All output to the console or the terminal.
//!
//! Results go to the standard output, and messages to the error output. While
//! overseer reads single keys, a Linux terminal does not go to the start of the
//! line by itself, so this module adds the necessary character.
//!
//! An error of the output itself is not important: for example, the user closed
//! the window. Thus the functions here ignore it.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The terminal gives single keys.
static SINGLE_KEYS: AtomicBool = AtomicBool::new(false);
/// The number of characters in the status line.
static STATUS: Mutex<usize> = Mutex::new(0);

/// Tells this module if the terminal gives single keys.
pub fn set_single_keys(on: bool) {
    SINGLE_KEYS.store(on, Ordering::SeqCst);
}

/// Shows a result.
pub fn result(text: &str) {
    let mut status = lock();
    clear(&mut status);
    let stdout = std::io::stdout();
    let terminal = stdout.is_terminal();
    write(&mut stdout.lock(), terminal, text);
}

/// Shows a message.
pub fn message(text: &str) {
    let mut status = lock();
    clear(&mut status);
    let stderr = std::io::stderr();
    let terminal = stderr.is_terminal();
    write(&mut stderr.lock(), terminal, text);
}

/// Changes the last line, which shows the progress. Only in a terminal.
pub fn status(text: &str) {
    let mut length = lock();
    let mut stderr = std::io::stderr();
    if !stderr.is_terminal() {
        return;
    }
    // A longer line continues on the next one, and then does not disappear.
    let width = crossterm::terminal::size().map_or(0, |(columns, _)| usize::from(columns));
    // Some terminals do not know their width.
    let width = if width == 0 { 80 } else { width };
    let text: String = text.chars().take(width.saturating_sub(1)).collect();
    let count = text.chars().count();
    let spaces = " ".repeat(length.saturating_sub(count));
    let _ = write!(stderr, "\r{text}{spaces}");
    let _ = stderr.flush();
    *length = count;
}

fn lock() -> MutexGuard<'static, usize> {
    // The number is always valid, also after a panic in a different thread.
    STATUS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn clear(length: &mut usize) {
    if *length > 0 {
        let mut stderr = std::io::stderr();
        let _ = write!(stderr, "\r{}\r", " ".repeat(*length));
        let _ = stderr.flush();
        *length = 0;
    }
}

fn write(output: &mut impl Write, terminal: bool, text: &str) {
    let start_of_line = terminal && SINGLE_KEYS.load(Ordering::SeqCst);
    let _ = output.write_all(lines(text, start_of_line).as_bytes());
    let _ = output.flush();
}

fn lines(text: &str, start_of_line: bool) -> String {
    let end = if start_of_line { "\r\n" } else { "\n" };
    let mut output = String::with_capacity(text.len() + 2);
    for line in text.lines() {
        output.push_str(line);
        output.push_str(end);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_keys_need_the_start_of_the_line() {
        assert_eq!(lines("a\nb", false), "a\nb\n");
        assert_eq!(lines("a\nb\n", true), "a\r\nb\r\n");
    }
}
