// SPDX-License-Identifier: AGPL-3.0-only

//! The test with the real ALSA library and a virtual device, which reads a file.
//! It needs no sound card and no other program.

use std::path::Path;

use crate::{Result, cargo_command, run_command};

/// Makes a folder for the file, and does the test.
pub fn test(root: &Path) -> Result {
    let arguments = "test --package overseer-sound --locked --lib alsa:: \
                     -- --ignored --nocapture";
    let arguments: Vec<&str> = arguments.split_whitespace().collect();
    let folder = std::env::temp_dir().join(format!("overseer-alsa-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let mut command = cargo_command(root, &arguments);
    command.env("OVERSEER_TEST_ALSA", &folder).env(
        "ALSA_CONFIG_PATH",
        root.join("crates/overseer-sound/tests/alsa/asound.conf"),
    );
    let result = run_command(&mut command, &arguments);
    let _ = std::fs::remove_dir_all(&folder);
    result
}
