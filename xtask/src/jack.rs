// SPDX-License-Identifier: AGPL-3.0-only

//! The tests with a real JACK server and a virtual sound card, and with the JACK
//! interface of PipeWire.
//!
//! They start servers of their own, so they do not change the sound of the
//! computer. They need the programs jackd and pw-jack, and the programs of the
//! PipeWire test.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::{Result, cargo_command, pipewire, run_command};

const ARGUMENTS: [&str; 8] = [
    "test",
    "--package=overseer-sound",
    "--locked",
    "--test=jack",
    "--",
    "--ignored",
    "--nocapture",
    "--exact",
];

/// A JACK server. It stops at the end, also if the test fails.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Does the tests with JACK at two rates, and then with PipeWire.
pub fn test(root: &Path) -> Result {
    for (rate, block) in [("48000", "1024"), ("192000", "4096")] {
        with_jack(root, rate, block)?;
    }
    let service = pipewire::Service::start(root)?;
    let mut command = cargo_command(root, &[&ARGUMENTS[..], &["interface_of_pipewire"]].concat());
    // pw-jack makes a program use the library of PipeWire.
    let cargo = command.get_program().to_owned();
    let mut wrapped = Command::new("pw-jack");
    wrapped
        .arg(cargo)
        .args(command.get_args())
        .current_dir(root)
        .env("OVERSEER_TEST_SERVER", service.process().to_string());
    command = wrapped;
    run_command(service.connect(&mut command), &ARGUMENTS)
}

fn with_jack(root: &Path, rate: &str, block: &str) -> Result {
    let name = format!("overseer-{}", std::process::id());
    let mut server = Command::new("jackd");
    server
        .args(["--name", &name, "--no-realtime", "-d", "dummy"])
        .args(["--rate", rate, "--period", block])
        .stdin(Stdio::null());
    let mut command = cargo_command(root, &[&ARGUMENTS[..], &["jack_server"]].concat());
    command
        .env("JACK_DEFAULT_SERVER", &name)
        .env("OVERSEER_TEST_RATE", rate);
    if let Some(folder) = jack_folder() {
        for command in [&mut server, &mut command] {
            command.env("LD_LIBRARY_PATH", &folder);
        }
    }
    let server = server
        .spawn()
        .map_err(|error| format!("Cannot start jackd: {error}"))?;
    let server = Server(server);
    command.env("OVERSEER_TEST_SERVER", server.0.id().to_string());
    run_command(&mut command, &ARGUMENTS)
}

/// The folder of the real JACK library, if the computer uses the one of PipeWire
/// for all the programs, as Fedora does.
fn jack_folder() -> Option<PathBuf> {
    let folder = PathBuf::from("/usr/lib64");
    folder.join("libjack.so.0").exists().then_some(folder)
}
