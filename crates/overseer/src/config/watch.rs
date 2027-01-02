// SPDX-License-Identifier: AGPL-3.0-only

//! Looks for changes of the configuration file while overseer operates.

use std::fs;
use std::io;

use super::{ConfigError, Settings};
use crate::folders::Folders;

/// What occurred since the last check.
#[derive(Debug)]
pub enum Change {
    /// The user changed the file, and it is correct.
    Settings(Settings),
    /// The file has an error. overseer continues with the last correct values.
    Error(ConfigError),
    /// The file is not there any more.
    Removed,
}

/// Compares the file with its last content. Call [`Watcher::check`] each 2
/// seconds.
#[derive(Debug)]
pub struct Watcher {
    folders: Folders,
    /// The content that overseer examined last. `None`: no file.
    known: Option<Vec<u8>>,
    /// A new content that is possibly not complete.
    new: Option<Vec<u8>>,
}

impl Watcher {
    /// Starts with the content that the file has now.
    pub fn new(folders: &Folders) -> Self {
        Self {
            folders: folders.clone(),
            known: fs::read(folders.config()).ok(),
            new: None,
        }
    }

    /// Looks for a change. A change counts only if the next check finds the same
    /// content, because the editor can still be writing.
    pub fn check(&mut self) -> Option<Change> {
        let content = match fs::read(self.folders.config()) {
            Ok(content) => Some(content),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            // For example, the editor has the file open. Try again later.
            Err(_) => return None,
        };
        if content == self.known {
            self.new = None;
            return None;
        }
        let Some(content) = content else {
            // Some editors remove the file before they write the new one. An
            // empty content stands for the removed file here.
            if self.new.as_ref().is_some_and(Vec::is_empty) {
                self.known = None;
                self.new = None;
                return Some(Change::Removed);
            }
            self.new = Some(Vec::new());
            return None;
        };
        if self.new.as_ref() != Some(&content) {
            self.new = Some(content);
            return None;
        }
        let change = match super::parse(&content) {
            Ok(settings) => Change::Settings(settings),
            Err(error) => Change::Error(error),
        };
        self.known = Some(content);
        self.new = None;
        Some(change)
    }
}
