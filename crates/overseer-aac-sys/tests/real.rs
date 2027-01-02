// SPDX-License-Identifier: AGPL-3.0-only

//! Tests with the real AAC library. `cargo xtask test-aac` compiles the library
//! and starts these tests. `cargo xtask test` does not start them.

use std::path::PathBuf;

use overseer_aac_sys::{DecodeError, Decoder, Format, Library, Output};

const SIGNAL: &[u8] = include_bytes!("../src/test-signal.aac");
const HEADER: usize = 7;

/// The tone of the self-test, 0.8 s long. We calculated the tone ourselves, and
/// made the streams with the encoders of the same Fraunhofer source.
const HE_AAC: &[u8] = include_bytes!("streams/he-aac.aac");
const HE_AAC_V2: &[u8] = include_bytes!("streams/he-aac-v2.aac");
const XHE_AAC: &[u8] = include_bytes!("streams/xhe-aac.loas");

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
fn each_type_of_aac_has_the_correct_level() {
    let library = library();
    for (codec, format, mut data, core_rate, core_channels, loudness) in [
        ("HE-AAC", Format::Adts, HE_AAC, 24_000, 2, None),
        ("HE-AAC v2", Format::Adts, HE_AAC_V2, 24_000, 1, None),
        ("xHE-AAC", Format::Loas, XHE_AAC, 24_000, 2, Some(-22.25)),
    ] {
        let mut decoder = library.decoder(format).unwrap();
        let mut samples: Vec<[f32; 2]> = Vec::new();
        let mut last = None;
        loop {
            let (output, used) = decoder.decode(data).unwrap();
            data = &data[used..];
            match output {
                Output::NeedData => break,
                Output::NoSync => panic!("{codec}: no sync"),
                Output::Frame(frame) => {
                    assert!(!frame.replaced, "{codec}");
                    assert_eq!(frame.sample_rate(), 48_000, "{codec}");
                    assert_eq!(frame.channels(), 2, "{codec}");
                    samples.extend(frame.samples.as_chunks().0);
                    last = Some((
                        frame.codec(),
                        frame.core_sample_rate(),
                        frame.core_channels(),
                        frame.declared_loudness(),
                    ));
                }
            }
        }
        assert_eq!(last, Some((codec, core_rate, core_channels, loudness)));
        // 0.4 s in the middle, without the start and the end of the tone. The
        // declared loudness must not change the level.
        let middle = &samples[9_600..28_800];
        for (channel, peak) in [(0, 0.1_f64), (1, 0.05)] {
            let sum: f64 = middle
                .iter()
                .map(|pair| f64::from(pair[channel]).powi(2))
                .sum();
            let level = 10.0 * (2.0 * sum / middle.len() as f64).log10();
            let error = level - 20.0 * peak.log10();
            assert!(error.abs() < 0.3, "{codec}: level error {error:.2} dB");
        }
    }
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
