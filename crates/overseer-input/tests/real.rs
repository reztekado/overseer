// SPDX-License-Identifier: AGPL-3.0-only

//! Streams with the real AAC library. `cargo xtask test-aac` starts these tests.
//! `cargo xtask test` does not start them.

use std::path::PathBuf;

use overseer_aac_sys::Library;
use overseer_input::stream::{Decoder, Format, Interruption, Output};

const SIGNAL: &[u8] = include_bytes!("../../overseer-aac-sys/src/test-signal.aac");
const HE_AAC_V2: &[u8] = include_bytes!("../../overseer-aac-sys/tests/streams/he-aac-v2.aac");
const TS: &[u8] = include_bytes!("streams/aac.ts");
const MP4: &[u8] = include_bytes!("streams/aac.mp4");

fn library() -> Library {
    let path = std::env::var_os("OVERSEER_AAC_LIBRARY").expect("use cargo xtask test-aac");
    Library::open(&PathBuf::from(path)).unwrap()
}

#[derive(Debug, Default)]
struct Found {
    /// The samples without an interruption.
    samples: Vec<f32>,
    /// The codec and the interruption of each frame, without repetitions.
    log: Vec<(&'static str, Option<Interruption>)>,
    frames: usize,
    formats: Vec<Format>,
}

fn decode(decoder: &mut Decoder, data: &[u8]) -> Found {
    let mut found = Found::default();
    for part in data.chunks(1460) {
        decoder.decode(part, |output| match output {
            Output::Format(format) => found.formats.push(format),
            Output::Title(title) => panic!("{title:?}"),
            Output::NotDecoded(reason) => panic!("{reason}"),
            Output::Audio(audio) => {
                found.frames += 1;
                let entry = (audio.codec, audio.interruption);
                if found.log.last() != Some(&entry) {
                    found.log.push(entry);
                }
                if audio.interruption.is_none() {
                    found.samples.extend_from_slice(audio.samples);
                }
            }
        });
    }
    found
}

/// After a new connection in the middle of the stream, the measured samples are
/// the same as without an interruption.
#[test]
#[ignore = "needs the real AAC library"]
fn the_samples_after_an_interruption_are_correct() {
    let stream = SIGNAL.repeat(4);
    let mut decoder = Decoder::new(Some(library()));
    decoder.connected(Some("audio/aac"));
    let full = decode(&mut decoder, &stream);
    assert_eq!(
        full.log,
        [("AAC-LC", Some(Interruption::Start)), ("AAC-LC", None)]
    );
    decoder.connected(Some("audio/aac"));
    let part = decode(&mut decoder, &stream[SIGNAL.len() + 100..]);
    assert_eq!(
        part.log,
        [("AAC-LC", Some(Interruption::Lost)), ("AAC-LC", None)]
    );
    assert!(part.samples.len() > 10_000);
    // The decoder adds a very small noise, which is different each time.
    let start = full.samples.len() - part.samples.len();
    for (a, b) in full.samples[start..].iter().zip(&part.samples) {
        assert!((a - b).abs() < 1e-4, "{a} {b}");
    }
}

/// A part of the stream is missing, and the network did not tell it.
#[test]
#[ignore = "needs the real AAC library"]
fn finds_damaged_data() {
    // At the start of a frame, in the middle of it, and more than one frame.
    for (start, size) in [(0, 50), (10, 1), (100, 300)] {
        let mut stream = SIGNAL.repeat(6);
        let start = stream.len() / 2 + start;
        stream.drain(start..start + size);
        let found = decode(&mut Decoder::new(Some(library())), &stream);
        let reasons: Vec<_> = found.log.iter().map(|(_, reason)| *reason).collect();
        let (start, lost) = (Some(Interruption::Start), Some(Interruption::Lost));
        assert_eq!(reasons, [start, None, lost, None]);
    }
    // The size is correct, but the data is not.
    let mut stream = SIGNAL.repeat(6);
    let start = stream.len() / 2 + 7;
    stream[start..start + 200].fill(0xa5);
    let found = decode(&mut Decoder::new(Some(library())), &stream);
    assert_eq!(found.log.len(), 4, "{:?}", found.log);
    assert_eq!(found.log[2].1, Some(Interruption::Damaged));
}

/// The decoder needs some time until it knows that the stream is HE-AAC v2.
#[test]
#[ignore = "needs the real AAC library"]
fn waits_for_the_stereo_data() {
    let found = decode(&mut Decoder::new(Some(library())), &HE_AAC_V2.repeat(4));
    assert_eq!(found.log.last(), Some(&("HE-AAC v2", None)));
    for (codec, reason) in &found.log {
        assert!(reason.is_some() || *codec == "HE-AAC v2", "{:?}", found.log);
    }
    let measured = found.samples.len() / (2 * 2048);
    assert_eq!(found.frames - measured, 24, "{:?}", found.log);
}

/// The containers of HLS give the same samples as the frames with headers.
#[test]
#[ignore = "needs the real AAC library"]
fn reads_the_containers() {
    let direct = decode(&mut Decoder::new(Some(library())), &HE_AAC_V2.repeat(4));
    assert_eq!(direct.formats, [Format::Adts]);
    for (data, formats) in [
        (TS, vec![Format::Ts, Format::Adts]),
        (MP4, vec![Format::Mp4]),
    ] {
        let found = decode(&mut Decoder::new(Some(library())), data);
        assert_eq!(found.formats, formats);
        assert_eq!(found.log.last(), direct.log.last());
        // With headers, the decoder waits for the next one.
        let count = direct.samples.len();
        assert!(count > 1000 && found.samples.len() >= count, "{count}");
        for (a, b) in direct.samples.iter().zip(&found.samples) {
            assert!((a - b).abs() < 1e-4, "{a} {b}");
        }
    }
}
