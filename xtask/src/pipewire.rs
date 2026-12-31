// SPDX-License-Identifier: AGPL-3.0-only

//! The test with the real PipeWire service and a virtual device.
//!
//! It starts a service of its own in a new folder, so it does not change the
//! sound of the computer. It needs these programs: pipewire, wireplumber,
//! wpctl, pw-cli, pw-link, pw-metadata and pw-cat.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::{Result, cargo_command, run_command};

/// The programs of the test. They stop at the end, also if the test fails.
struct Service {
    folder: PathBuf,
    children: Vec<Child>,
}

impl Drop for Service {
    fn drop(&mut self) {
        for child in self.children.iter_mut().rev() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// Starts the service and does the test.
pub fn test(root: &Path) -> Result {
    let mut service = Service {
        folder: std::env::temp_dir().join(format!("overseer-pipewire-{}", std::process::id())),
        children: Vec::new(),
    };
    let folder = service.folder.clone();
    let settings = folder.join("wireplumber/wireplumber.conf.d");
    std::fs::create_dir_all(&settings).map_err(|error| error.to_string())?;
    std::fs::copy(
        root.join("crates/overseer-sound/tests/pipewire/wireplumber.conf"),
        settings.join("test.conf"),
    )
    .map_err(|error| error.to_string())?;

    for program in ["pipewire", "wireplumber"] {
        let child = with_folder(&mut Command::new(program), &folder)
            .stdin(Stdio::null())
            .spawn()
            .map_err(|error| format!("Cannot start {program}: {error}"))?;
        service.children.push(child);
        wait_for(&folder.join("pipewire-0"))?;
    }
    let arguments = "test --package overseer-sound --locked --test pipewire \
                     -- --ignored --nocapture";
    let arguments: Vec<&str> = arguments.split_whitespace().collect();
    let mut command = cargo_command(root, &arguments);
    run_command(with_folder(&mut command, &folder), &arguments)
}

fn with_folder<'a>(command: &'a mut Command, folder: &Path) -> &'a mut Command {
    command
        .env("XDG_RUNTIME_DIR", folder)
        .env("XDG_CONFIG_HOME", folder)
        .env("XDG_STATE_HOME", folder.join("state"))
        .env("OVERSEER_TEST_SERVICE", folder)
        .env_remove("PIPEWIRE_REMOTE")
        .env_remove("PIPEWIRE_RUNTIME_DIR")
}

fn wait_for(file: &Path) -> Result {
    let start = Instant::now();
    while !file.exists() {
        if start.elapsed() > Duration::from_secs(10) {
            return Err(format!("PipeWire did not make {}", file.display()));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}
