// SPDX-License-Identifier: AGPL-3.0-only

//! The position of all files: next to the program file.
//!
//! Only the configuration file is directly next to the program. All the other
//! files are in the folder `overseer-data`. overseer never uses a folder of the
//! user or of the system, so that it can operate from a USB drive.

use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// The name of the configuration file. Windows opens a `.txt` file in Notepad.
pub const CONFIG_FILE: &str = "overseer-config.txt";

/// Why overseer cannot use its folder.
#[derive(Debug)]
pub enum FolderError {
    /// A different overseer uses the folder.
    InUse(PathBuf),
    /// The folder or a file in it cannot be written.
    Write(PathBuf, io::Error),
}

/// The position of the files.
#[derive(Clone, Debug)]
pub struct Folders {
    program: PathBuf,
}

/// Keeps the data folder for this process only. The system releases it at the
/// end of the process, also after a crash.
#[derive(Debug)]
pub struct Lock(#[expect(dead_code, reason = "its life is the lock")] File);

impl Folders {
    /// Finds the folder of the program file, not the current folder.
    pub fn find() -> io::Result<Self> {
        let program = std::env::current_exe()?;
        let folder = program
            .parent()
            .ok_or_else(|| io::Error::other("the program file has no folder"))?;
        Ok(Self::new(folder))
    }

    pub fn new(program: &Path) -> Self {
        Self {
            program: program.to_owned(),
        }
    }

    /// The folder of the program file.
    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn config(&self) -> PathBuf {
        self.program.join(CONFIG_FILE)
    }

    pub fn data(&self) -> PathBuf {
        self.program.join("overseer-data")
    }

    pub fn config_backup(&self) -> PathBuf {
        self.data().join("config-backup")
    }

    pub fn reports(&self) -> PathBuf {
        self.data().join("reports")
    }

    pub fn logs(&self) -> PathBuf {
        self.data().join("logs")
    }

    pub fn debug(&self) -> PathBuf {
        self.data().join("debug")
    }

    /// Makes the data folder, and keeps it for this process.
    pub fn lock(&self) -> Result<Lock, FolderError> {
        for folder in [self.data(), self.logs(), self.reports()] {
            fs::create_dir_all(&folder).map_err(|error| FolderError::Write(folder, error))?;
        }
        let path = self.data().join("overseer.lock");
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|error| FolderError::Write(path.clone(), error))?;
        match file.try_lock() {
            Ok(()) => Ok(Lock(file)),
            Err(TryLockError::WouldBlock) => Err(FolderError::InUse(self.data())),
            Err(TryLockError::Error(error)) => Err(FolderError::Write(path, error)),
        }
    }

    /// Writes a file completely or not at all. The text first goes to a
    /// temporary file in the data folder, which then gets its name and position.
    pub fn write_complete(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        let temporary = self.data().join("temporary.tmp");
        let result = (|| {
            let mut file = File::create(&temporary)?;
            file.write_all(content)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}
