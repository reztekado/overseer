// SPDX-License-Identifier: AGPL-3.0-only

//! Tests the MP3 decoder with streams that have a known signal.

use std::f64::consts::TAU;

use overseer_input::mp3::{Decoder, Info, Interruption, Mode, Output, Version};

const STEREO: &[u8] = include_bytes!("mp3/stereo-48k.mp3");
const MONO: &[u8] = include_bytes!("mp3/mono-24k.mp3");
const FREE: &[u8] = include_bytes!("mp3/free-44k.mp3");

/// The data of one frame, for the comparisons.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    samples: Vec<f32>,
    interruption: Option<Interruption>,
    lost_bytes: u64,
    checksum: Option<bool>,
    size: usize,
    sample_rate: u32,
    channels: usize,
    version: Version,
    bit_rate: Option<u32>,
    mode: Mode,
}

/// Adds the frame of an output. Gives `false` if the decoder needs more data.
fn keep(frames: &mut Vec<Kept>, output: Output<'_>) -> bool {
    if let Output::Frame(frame) = output {
        frames.push(Kept {
            samples: frame.samples.to_vec(),
            interruption: frame.interruption,
            lost_bytes: frame.lost_bytes,
            checksum: frame.checksum,
            size: frame.size,
            sample_rate: frame.sample_rate(),
            channels: frame.channels(),
            version: frame.version(),
            bit_rate: frame.bit_rate(),
            mode: frame.mode(),
        });
    }
    !matches!(output, Output::NeedData)
}

fn feed(decoder: &mut Decoder, frames: &mut Vec<Kept>, mut data: &[u8]) {
    loop {
        let (output, used) = decoder.decode(data).unwrap();
        data = &data[used..];
        if !keep(frames, output) {
            assert!(data.is_empty());
            return;
        }
    }
}

fn decode_blocks(data: &[u8], block: usize) -> (Vec<Kept>, Option<Info>) {
    let mut decoder = Decoder::new().unwrap();
    let mut frames = Vec::new();
    for block in data.chunks(block) {
        feed(&mut decoder, &mut frames, block);
    }
    while keep(&mut frames, decoder.finish().unwrap()) {}
    (frames, decoder.info().cloned())
}

fn decode(data: &[u8]) -> Vec<Kept> {
    decode_blocks(data, 1460).0
}

/// The position of each frame in a stream. The information frame is not here.
fn positions(data: &[u8], frames: &[Kept]) -> Vec<usize> {
    let mut end = data.len();
    let mut positions: Vec<_> = frames
        .iter()
        .rev()
        .map(|frame| {
            end -= frame.size;
            end
        })
        .collect();
    positions.reverse();
    positions
}

/// True if the samples agree. After an interruption, mpg123 adds the same
/// values in a different sequence, so that the last bit can be different.
fn agrees(a: &Kept, b: &Kept) -> bool {
    a.samples.len() == b.samples.len()
        && std::iter::zip(&a.samples, &b.samples).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The peak of the 1 kHz tone in one channel, from 0.1 s to 0.4 s.
fn tone(frames: &[Kept], channel: usize) -> f64 {
    let rate = frames[0].sample_rate as usize;
    let samples: Vec<f64> = frames
        .iter()
        .flat_map(|frame| frame.samples.iter().skip(channel).step_by(frame.channels))
        .map(|sample| f64::from(*sample))
        .collect();
    let part = &samples[rate / 10..rate / 10 * 4];
    let sum = |function: fn(f64) -> f64| -> f64 {
        let values = part.iter().enumerate().map(|(n, sample)| {
            let turn = (n as f64 * 1000.0 / rate as f64).fract();
            sample * function(TAU * turn)
        });
        values.sum::<f64>() * 2.0 / part.len() as f64
    };
    sum(f64::sin).hypot(sum(f64::cos))
}

fn difference_db(a: f64, b: f64) -> f64 {
    (20.0 * (a / b).log10()).abs()
}

#[test]
fn decodes_the_tone_with_the_correct_level() {
    let (frames, info) = decode_blocks(STEREO, 1460);
    assert!(frames.iter().all(|frame| {
        (frame.sample_rate, frame.channels, frame.samples.len()) == (48_000, 2, 2304)
            && (frame.version, frame.bit_rate) == (Version::Mpeg1, Some(96))
            && frame.checksum == Some(true)
            && matches!(
                frame.mode,
                Mode::Joint {
                    intensity: false,
                    ..
                }
            )
            && frame.lost_bytes == 0
    }));
    // At these bit rates, LAME multiplies the signal by 0.95.
    assert!(difference_db(tone(&frames, 0), 0.095) < 0.01);
    assert!(difference_db(tone(&frames, 1), 0.0475) < 0.01);

    let info = info.unwrap();
    assert_eq!(info.encoder.as_deref(), Some("LAME4.1"));
    assert_eq!(info.frames, Some(frames.len() as u32));
    let length = frames.len() as u32 * 1152;
    let added = u32::from(info.delay.unwrap()) + u32::from(info.padding.unwrap());
    assert_eq!(length - added, 48_000);

    let frames = decode(MONO);
    assert!(frames.iter().all(|frame| {
        (frame.sample_rate, frame.channels, frame.samples.len()) == (24_000, 1, 576)
            && (frame.version, frame.mode) == (Version::Mpeg2, Mode::Mono)
            && frame.checksum.is_none()
    }));
    assert!(difference_db(tone(&frames, 0), 0.1) < 0.01);
    let rates: Vec<_> = frames.iter().map(|frame| frame.bit_rate).collect();
    assert!(rates.iter().max() > rates.iter().min());

    let frames = decode(FREE);
    assert!(frames.iter().all(|frame| frame.bit_rate.is_none()));
    assert!(difference_db(tone(&frames, 0), 0.095) < 0.01);
    // 100 kbit/s
    let bytes: usize = frames.iter().map(|frame| frame.size).sum();
    let rate = bytes as f64 * 8.0 / (frames.len() as f64 * 1152.0 / 44_100.0);
    assert!((rate - 100_000.0).abs() < 200.0, "{rate}");
}

#[test]
fn marks_only_the_start_of_a_complete_stream() {
    // The start changes the first 1056 samples.
    for (data, count) in [(STEREO, 1), (MONO, 2), (FREE, 1)] {
        let frames = decode(data);
        let (start, others) = frames.split_at(count);
        let reason = Some(Interruption::Start);
        assert!(start.iter().all(|frame| frame.interruption == reason));
        assert!(others.iter().all(|frame| frame.interruption.is_none()));
    }
}

/// Each target processor must give the same bits.
#[test]
fn gives_the_same_samples_on_each_processor() {
    let sum = |data| {
        // The FNV-1a checksum.
        decode(data)
            .iter()
            .flat_map(|frame| &frame.samples)
            .flat_map(|sample| sample.to_bits().to_le_bytes())
            .fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| {
                (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
            })
    };
    assert_eq!(
        [sum(STEREO), sum(MONO), sum(FREE)],
        [
            0x151f_325e_98fc_6116,
            0xcd8e_81df_c431_c54b,
            0x3c8c_a491_b404_b71e
        ]
    );
}

#[test]
fn the_size_of_the_blocks_changes_nothing() {
    for data in [STEREO, MONO, FREE] {
        let expected = decode_blocks(data, data.len());
        for block in [1, 7, 417, 5000] {
            assert!(decode_blocks(data, block) == expected, "blocks of {block}");
        }
    }
}

#[test]
fn starts_in_the_middle_of_a_stream() {
    for data in [STEREO, MONO, FREE] {
        let expected = decode(data);
        for start in (1000..data.len() / 2).step_by(97) {
            let frames = decode(&data[start..]);
            let correct = frames.iter().filter(|frame| frame.interruption.is_none());
            let correct: Vec<_> = correct.collect();
            assert!(correct.len() + 12 > frames.len());
            let same = &expected[expected.len() - correct.len()..];
            assert!(std::iter::zip(correct, same).all(|(a, b)| agrees(a, b)));
        }
    }
}

#[test]
fn finds_lost_bytes() {
    for data in [STEREO, MONO, FREE] {
        let expected = decode(data);
        for (start, count) in [(2000, 1), (2321, 100), (2500, 900)] {
            let mut damaged = data[..start].to_vec();
            damaged.extend_from_slice(&data[start + count..]);
            let frames = decode(&damaged);
            let lost = Some(Interruption::Lost);
            let first = frames.iter().position(|f| f.interruption == lost).unwrap();
            assert!(frames[first].lost_bytes > 0);
            let after = frames.len() - first;
            for (n, frame) in frames.iter().enumerate().skip(2) {
                let same = match n < first {
                    true => &expected[n],
                    false => &expected[expected.len() - after + n - first],
                };
                match frame.interruption {
                    None => assert!(agrees(frame, same), "frame {n}"),
                    reason => assert!(reason == lost && (first..first + 12).contains(&n)),
                }
            }
        }
    }
}

#[test]
fn the_caller_can_tell_that_full_frames_are_lost() {
    let expected = decode(STEREO);
    let positions = positions(STEREO, &expected);
    let mut decoder = Decoder::new().unwrap();
    let mut frames = Vec::new();
    feed(&mut decoder, &mut frames, &STEREO[..positions[10] + 50]);
    assert_eq!(frames.len(), 10);
    decoder.data_lost().unwrap();
    feed(&mut decoder, &mut frames, &STEREO[positions[12]..]);
    while keep(&mut frames, decoder.finish().unwrap()) {}
    assert_eq!(frames.len(), expected.len() - 2);
    assert_eq!(frames[10].interruption, Some(Interruption::Lost));
    assert_eq!(frames[10].lost_bytes, 50);
    let correct = frames[10..].iter().zip(&expected[12..]);
    let correct = correct.filter(|(frame, _)| frame.interruption.is_none());
    assert!(correct.clone().count() > 20);
    assert!(correct.clone().all(|(a, b)| agrees(a, b)));
}

#[test]
fn ignores_tags() {
    let expected = decode(STEREO);
    let position = positions(STEREO, &expected)[15];
    let mut data = b"ID3\x04\0\0\0\0\x50\0".to_vec();
    data.resize(10 + 0x50 * 128, 0xff);
    data.extend_from_slice(&STEREO[..position]);
    data.extend_from_slice(b"ID3\x03\0\0\0\0\0\x05title");
    data.extend_from_slice(&STEREO[position..]);
    data.extend_from_slice(b"TAG");
    data.resize(data.len() + 125, b' ');
    for block in [100, 1460] {
        assert!(decode_blocks(&data, block).0 == expected);
    }
}

#[test]
fn marks_a_change_of_the_format() {
    let data = [STEREO, MONO].concat();
    let (first, second) = (decode(STEREO), decode(MONO));
    let frames = decode(&data);
    assert_eq!(frames.len(), first.len() + second.len());
    assert!(frames[..first.len()] == first);
    let frames = &frames[first.len()..];
    let new = Some(Interruption::NewFormat);
    assert!(frames[..2].iter().all(|frame| frame.interruption == new));
    for (frame, expected) in frames.iter().zip(&second).skip(2) {
        assert!(frame.interruption.is_none() && agrees(frame, expected));
    }
}

#[test]
fn a_wrong_checksum_is_damage_only_after_a_correct_one() {
    let expected = decode(STEREO);
    let positions = positions(STEREO, &expected);
    let mut data = STEREO.to_vec();
    data[positions[20] + 4] ^= 1;
    let frames = decode(&data);
    assert_eq!(frames[20].checksum, Some(false));
    assert_eq!(frames[20].interruption, Some(Interruption::Damaged));
    assert!(frames[20].samples.iter().all(|sample| *sample == 0.0));
    assert!(frames.last().unwrap().interruption.is_none());

    for position in &positions {
        data[position + 4] = STEREO[position + 4] ^ 1;
    }
    let frames = decode(&data);
    for (frame, expected) in frames.iter().zip(&expected) {
        assert_eq!(frame.checksum, Some(false));
        assert_eq!(frame.interruption, expected.interruption);
        assert!(frame.samples == expected.samples);
    }
}

#[test]
fn survives_all_types_of_damage() {
    let mut random = 1_u64;
    let mut next = |limit: usize| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (random >> 33) as usize % limit
    };
    for turn in 0..60 {
        let mut data = [STEREO, MONO, FREE][turn % 3].to_vec();
        for _ in 0..1 + next(100) {
            let position = next(data.len());
            match next(3) {
                0 => data[position] = next(256) as u8,
                1 => data[position] ^= 1 << next(8),
                _ => drop(data.drain(position..data.len().min(position + next(50)))),
            }
        }
        for frame in decode_blocks(&data, 1 + next(3000)).0 {
            assert!(frame.samples.iter().all(|sample| sample.abs() <= 16.0));
        }
    }
    // Data without any frame.
    let noise: Vec<u8> = (0..50_000).map(|_| next(256) as u8).collect();
    assert!(decode(&noise).is_empty());
    assert!(decode(&[]).is_empty());
}
