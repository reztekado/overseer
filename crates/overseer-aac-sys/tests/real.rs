// SPDX-License-Identifier: AGPL-3.0-only

//! Tests with the real AAC library. `cargo xtask test-aac` compiles the library
//! and starts these tests. Without it, they are not a part of the tests.

use std::path::PathBuf;

use overseer_aac_sys::{DecodeError, Decoder, Format, Library, Output};

const SIGNAL: &[u8] = include_bytes!("../src/test-signal.aac");
const HEADER: usize = 7;

fn library() -> Library {
    let path = std::env::var_os("OVERSEER_AAC_LIBRARY").expect("use cargo xtask test-aac");
    Library::open(&PathBuf::from(path)).unwrap()
}

/// What the decoder found in some data.
#[derive(Debug, Default, PartialEq)]
struct Found {
    samples: Vec<f32>,
    replaced: usize,
}

fn decode(decoder: &mut Decoder, mut data: &[u8], found: &mut Found) -> Result<(), DecodeError> {
    let mut steps = 0;
    loop {
        steps += 1;
        assert!(steps < 100_000, "the decoder does not stop");
        match decoder.decode(data) {
            Ok((output, used)) => {
                data = &data[used..];
                match output {
                    Output::NeedData => return Ok(()),
                    Output::NoSync => {}
                    Output::Frame(frame) => {
                        found.samples.extend(frame.samples);
                        found.replaced += usize::from(frame.replaced);
                    }
                }
            }
            // Damaged data can look like a different type of stream. A usual
            // program stops here, but the library must also survive more data.
            Err(DecodeError::Unsupported) => {
                if data.is_empty() {
                    return Ok(());
                }
                data = &data[1..];
            }
            Err(error) => return Err(error),
        }
    }
}

/// The ADTS frames of the test signal.
fn frames() -> Vec<&'static [u8]> {
    let mut frames = Vec::new();
    let mut rest = SIGNAL;
    while !rest.is_empty() {
        let size =
            usize::from(rest[3] & 3) << 11 | usize::from(rest[4]) << 3 | usize::from(rest[5]) >> 5;
        let (frame, next) = rest.split_at(size);
        frames.push(frame);
        rest = next;
    }
    frames
}

/// Random numbers that are the same in each run (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
}

#[test]
#[ignore = "needs the real AAC library"]
fn the_self_test_passes() {
    let library = library();
    assert!(library.description().contains("Fraunhofer"));
    library.self_test().unwrap();
}

#[test]
#[ignore = "needs the real AAC library"]
fn the_size_of_the_parts_does_not_change_the_audio() {
    let library = library();
    let results: Vec<Found> = [1, 100, SIGNAL.len()]
        .into_iter()
        .map(|size| {
            let mut decoder = library.decoder(Format::Adts).unwrap();
            let mut found = Found::default();
            for part in SIGNAL.chunks(size) {
                decode(&mut decoder, part, &mut found).unwrap();
            }
            found
        })
        .collect();
    assert_eq!(results[0].samples.len(), frames().len() * 2048);
    assert_eq!(results[0].replaced, 0);
    assert!(results[0] == results[1] && results[1] == results[2]);
}

#[test]
#[ignore = "needs the real AAC library"]
fn packets_without_headers_give_the_same_audio() {
    let library = library();
    let mut with_headers = Found::default();
    let mut decoder = library.decoder(Format::Adts).unwrap();
    decode(&mut decoder, SIGNAL, &mut with_headers).unwrap();

    // AAC-LC, 48 kHz, 2 channels.
    let mut decoder = library.decoder(Format::Raw(&[0x11, 0x90])).unwrap();
    let mut packets = Found::default();
    for frame in frames() {
        decode(&mut decoder, &frame[HEADER..], &mut packets).unwrap();
    }
    assert!(with_headers == packets);
}

#[test]
#[ignore = "needs the real AAC library"]
fn damaged_data_does_not_stop_the_library() {
    let library = library();
    let mut random = Random(1);
    let mut replaced = 0;
    for round in 0..3000 {
        let mut data = SIGNAL.to_vec();
        for _ in 0..=round % 20 {
            let position = random.next(data.len());
            data[position] = random.next(256) as u8;
        }
        data.drain(..random.next(300));
        let format = match round % 4 {
            0 => Format::Raw(&[0x11, 0x90]),
            1 => Format::Loas,
            _ => Format::Adts,
        };
        let mut decoder = library.decoder(format).unwrap();
        let mut found = Found::default();
        for part in data.chunks(1 + random.next(1500)) {
            if let Err(error) = decode(&mut decoder, part, &mut found) {
                panic!("round {round}: {error}");
            }
        }
        replaced += found.replaced;
    }
    assert!(replaced > 0);
}

#[test]
#[ignore = "needs the real AAC library"]
fn an_incorrect_configuration_is_an_error() {
    let library = library();
    for config in [&[][..], &[0], &[0xff; 1], &[0xff; 5000]] {
        assert!(library.decoder(Format::Raw(config)).is_err(), "{config:?}");
    }
}
