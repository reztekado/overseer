// SPDX-License-Identifier: AGPL-3.0-only

//! Tests the connection to the AAC library with the simulated library.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use overseer_aac_sys::{DecodeError, Format, Library, OpenError, Output, Position};

// Only for the format check and the strict code check of this file.
#[path = "simulated/library.rs"]
mod library;

/// The variable that gives the path of the library to a second process.
const PATH_VARIABLE: &str = "OVERSEER_AAC_SIMULATED_PATH";

/// Compiles the simulated library one time, and gives its path. Cargo has no
/// function that gives the path of a library to a test.
fn simulated() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        if let Some(path) = std::env::var_os(PATH_VARIABLE) {
            return path.into();
        }
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/simulated/library.rs");
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "{}overseer_aac_simulated{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        ));
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let status = Command::new(rustc)
            .args(["--edition=2024", "--crate-type=cdylib"])
            .args(["--crate-name=overseer_aac_simulated", "-o"])
            .arg(&path)
            .arg(source)
            .status()
            .unwrap();
        assert!(status.success(), "rustc cannot compile the library");
        path
    })
}

fn open_and_test() -> Result<(), OpenError> {
    Library::open(simulated())?.self_test()
}

/// Two ADTS frames of 10 bytes. The simulated library reads only the size.
fn stream() -> Vec<u8> {
    [0xff, 0xf1, 0x4c, 0x80, 0x01, 0x5f, 0xfc, 1, 2, 3].repeat(2)
}

#[test]
fn a_correct_library_passes() {
    let library = Library::open(simulated()).unwrap();
    assert_eq!(library.description(), "Simulated library without AAC");
    library.self_test().unwrap();
}

#[test]
fn decodes_a_stream_in_small_parts() {
    let library = Library::open(simulated()).unwrap();
    let mut decoder = library.decoder(Format::Adts).unwrap();
    let mut frames = 0;
    for part in stream().chunks(3) {
        let mut part = part;
        loop {
            let (output, used) = decoder.decode(part).unwrap();
            part = &part[used..];
            match output {
                Output::NeedData => break,
                Output::NoSync => panic!("no sync"),
                Output::Frame(frame) => {
                    frames += 1;
                    assert_eq!(frame.samples.len(), 2048);
                    assert_eq!(frame.codec(), "AAC-LC");
                    assert_eq!(frame.position(1), Position::Front);
                    assert_eq!(frame.declared_loudness(), None);
                    assert!(!frame.replaced);
                }
            }
        }
    }
    assert_eq!(frames, 2);
}

#[test]
fn a_decoder_can_move_to_a_different_thread() {
    let library = Library::open(simulated()).unwrap();
    let mut decoder = library.decoder(Format::Adts).unwrap();
    std::thread::spawn(move || assert!(decoder.decode(&stream()).is_ok()))
        .join()
        .unwrap();
}

#[test]
fn an_unknown_format_is_an_error() {
    let library = Library::open(simulated()).unwrap();
    let error = library.decoder(Format::Raw(&[0x11, 0x90])).unwrap_err();
    assert_eq!(error, DecodeError::Unsupported);
}

#[test]
fn a_missing_file_has_its_own_error() {
    let path = simulated().with_file_name("there-is-no-such-file");
    assert_eq!(Library::open(&path).unwrap_err(), OpenError::Missing);
}

#[test]
fn a_file_that_is_not_our_library_is_damaged() {
    let folder = std::env::temp_dir().join(format!("overseer-aac-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("text.so");
    std::fs::write(&path, "This is not a library").unwrap();
    let error = Library::open(&path).unwrap_err();
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(matches!(error, OpenError::Damaged(_)), "{error:?}");
}

#[test]
fn a_relative_path_is_not_permitted() {
    let error = Library::open("library.so".as_ref()).unwrap_err();
    assert!(matches!(error, OpenError::Damaged(_)), "{error:?}");
}

#[test]
fn a_library_with_a_fault_does_not_pass() {
    // The library reads the variable, so each fault needs its own process.
    for (fault, result) in [
        ("version", "OtherVersion(999)"),
        ("level", "WrongAudio(\"channel 1: level error -0.92 dB"),
        (
            "internal",
            "WrongAudio(\"the AAC library has an internal error",
        ),
    ] {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "with_a_fault", "--ignored", "--nocapture"])
            .env("OVERSEER_AAC_SIMULATED", fault)
            .env(PATH_VARIABLE, simulated())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains(result), "{fault}: {text}");
    }
}

/// The test above starts this one.
#[test]
#[ignore = "only a part of the test a_library_with_a_fault_does_not_pass"]
fn with_a_fault() {
    println!("{:?}", open_and_test().unwrap_err());
}
