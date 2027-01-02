// SPDX-License-Identifier: AGPL-3.0-only

//! The build tool of overseer.
//!
//! It uses only the standard library, so that it compiles quickly.
//! Start it with `cargo xtask <command>`.

mod aac;
mod alsa;
mod crates;
mod docs;
mod jack;
mod package;
mod pipewire;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const USAGE: &str = "\
Usage: cargo xtask <command>

Commands:
  check           Do all the checks below
  format          Make sure that the code has the standard format
  lint            Do the strict code check. Each warning is an error
  test            Do the tests
  test-pipewire   Test the PipeWire connection with a service of its own (Linux).
                  This is not a part of check
  test-jack       Test the JACK connection in the same way (Linux)
  test-alsa       Test the ALSA connection with a virtual device (Linux)
  test-aac        Compile the separate AAC library, and test it. This downloads
                  its source code. Read aac/README.md first
  test-aac <file> Test an AAC library that is already compiled
  package <folder>
                  Make the final programs, and put them in the folder with their
                  licence texts
  package-aac <file> <folder>
                  Put a compiled AAC library in the folder with its licence texts
                  and its source code
  workflows       Make sure that GitHub keeps a compiled AAC library only for the
                  separate file of the test build, and never in a cache
  docs            Compare the English and the Portuguese documents
  docs --strict   As docs, but a page that is not current is an error
  docs --accept   Record that all the Portuguese pages are current
  crates          Check the crates, their licences and security problems";

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[&str]) -> Result {
    let root = root();
    match args {
        ["check"] => {
            format(&root)?;
            docs::check(&root, false)?;
            aac::check_workflows(&root)?;
            crates::check(&root)?;
            lint(&root)?;
            test(&root)
        }
        ["format"] => format(&root),
        ["lint"] => lint(&root),
        ["test"] => test(&root),
        ["test-pipewire"] => pipewire::test(&root),
        ["test-jack"] => jack::test(&root),
        ["test-alsa"] => alsa::test(&root),
        ["test-aac"] => aac::test(&root),
        ["test-aac", library] => aac::test_library(&root, Path::new(library)),
        ["package", folder] => package::programs(&root, Path::new(folder)),
        ["package-aac", library, folder] => {
            package::aac(&root, Path::new(library), Path::new(folder))
        }
        ["workflows"] => aac::check_workflows(&root),
        ["docs"] => docs::check(&root, false),
        ["docs", "--strict"] => docs::check(&root, true),
        ["docs", "--accept"] => docs::accept(&root),
        ["crates"] => crates::check(&root),
        _ => Err(USAGE.to_owned()),
    }
}

/// The main folder of the repository.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask is in a folder of the repository")
        .to_owned()
}

fn format(root: &Path) -> Result {
    cargo(root, &["fmt", "--all", "--check"])?;
    // The AAC library is not a part of the workspace.
    cargo(&root.join("aac"), &["fmt", "--check"])
}

fn lint(root: &Path) -> Result {
    cargo(
        root,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--locked",
            "--",
            "--deny",
            "warnings",
        ],
    )
}

fn test(root: &Path) -> Result {
    cargo(root, &["test", "--workspace", "--all-features", "--locked"])
}

/// Starts cargo in the main folder, and waits until it stops.
fn cargo(root: &Path, args: &[&str]) -> Result {
    run_command(&mut cargo_command(root, args), args)
}

fn cargo_command(root: &Path, args: &[&str]) -> Command {
    // Cargo sets CARGO to its own path when it starts xtask.
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command.args(args).current_dir(root);
    command
}

/// Starts a Cargo command. `args` is only for the messages.
fn run_command(command: &mut Command, args: &[&str]) -> Result {
    let text = format!("cargo {}", args.join(" "));
    println!("> {text}");
    let status = command
        .status()
        .map_err(|error| format!("Cannot start {text}: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("This command found a problem: {text}"))
    }
}

/// Reads a text file. The error message contains the path.
fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path)
        .map_err(|error| format!("Cannot read {}: {error}", path.display()))
}

/// The paths in a folder, in alphabetical order.
fn list(folder: &Path) -> Result<Vec<PathBuf>> {
    let error = |error| format!("Cannot read {}: {error}", folder.display());
    let mut paths = std::fs::read_dir(folder)
        .map_err(error)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(error)?;
    paths.sort();
    Ok(paths)
}
