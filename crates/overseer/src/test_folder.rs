// SPDX-License-Identifier: AGPL-3.0-only

//! An empty folder for one test.

use std::path::{Path, PathBuf};

/// The folder disappears at the end of the test.
#[derive(Debug)]
pub struct TestFolder(PathBuf);

impl TestFolder {
    /// `name` must be different in each test.
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("overseer-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
