// SPDX-License-Identifier: AGPL-3.0-only

//! FLAC and Opus streams, with and without interruptions.

use overseer_input::stream::{Decoder, Format, Interruption, Output};

const OPUS: &[u8] = include_bytes!("streams/stereo.opus");
const FLAC: &[u8] = include_bytes!("streams/stereo.flac");
const OGG_FLAC: &[u8] = include_bytes!("streams/stereo.oga");

/// The number of samples of each channel in each file.
const LENGTH: usize = 72_000;

const START: Option<Interruption> = Some(Interruption::Start);
const LOST: Option<Interruption> = Some(Interruption::Lost);
const DAMAGED: Option<Interruption> = Some(Interruption::Damaged);

#[derive(Debug, Default, PartialEq)]
struct Found {
    formats: Vec<Format>,
    titles: Vec<Option<String>>,
    /// All the samples.
    samples: Vec<f32>,
    /// The interruption of each frame without repetitions, and the number of
    /// samples of each channel.
    log: Vec<(Option<Interruption>, usize)>,
}

impl Found {
    fn interruptions(&self) -> Vec<Option<Interruption>> {
        self.log.iter().map(|(reason, _)| *reason).collect()
    }
}

fn decode(data: &[u8], block: usize) -> Found {
    let mut found = Found::default();
    let mut decoder = Decoder::new(None);
    for data in data.chunks(block) {
        decoder.decode(data, |output| match output {
            Output::Format(format) => found.formats.push(format),
            Output::Title(title) => found.titles.push(title.title),
            Output::NotDecoded(reason) => panic!("{reason}"),
            Output::Audio(audio) => {
                assert_eq!((audio.sample_rate, audio.channels), (48_000, 2));
                let count = audio.samples.len() / 2;
                found.samples.extend_from_slice(audio.samples);
                match found.log.last_mut() {
                    Some((reason, sum)) if *reason == audio.interruption => *sum += count,
                    _ => found.log.push((audio.interruption, count)),
                }
            }
        });
    }
    found
}

/// The end of the last FLAC frame is known only when the next data starts.
fn with_end(data: &[u8]) -> Vec<u8> {
    [data, b"fLaC", &[0; 64]].concat()
}

/// The pages of an Ogg stream.
fn pages(data: &[u8]) -> Vec<&[u8]> {
    let mut rest = data;
    let mut pages = Vec::new();
    while !rest.is_empty() {
        let body = 27 + usize::from(rest[26]);
        let size: usize = rest[27..body].iter().copied().map(usize::from).sum();
        let (page, next) = rest.split_at(body + size);
        pages.push(page);
        rest = next;
    }
    pages
}

/// Compares the samples with the calculated tone.
fn assert_tone(samples: &[f32], limit: f64) {
    for (number, sample) in samples.chunks(2).enumerate() {
        let phase = (number % 48) as f64 / 48.0;
        let tone = 0.25 * (std::f64::consts::TAU * phase).sin();
        for (sample, tone) in sample.iter().zip([tone, tone / 2.0]) {
            let error = (f64::from(*sample) - tone).abs();
            assert!(error <= limit, "{number}: {sample} {tone}");
        }
    }
}

#[test]
fn decodes_flac_exactly() {
    let file = with_end(FLAC);
    for (data, format) in [(&file[..], Format::Flac), (OGG_FLAC, Format::OggFlac)] {
        for block in [1, 1460, data.len()] {
            let found = decode(data, block);
            assert_eq!(found.formats, [format]);
            assert_eq!(found.titles, [Some("overseer - Tone".to_owned())]);
            assert_eq!(found.log, [(START, 4096), (None, LENGTH - 4096)]);
            // The encoder rounded the tone to 16 bits.
            assert_tone(&found.samples, 0.51 / 32768.0);
        }
    }
}

#[test]
fn decodes_opus() {
    for block in [1, 1460, OPUS.len()] {
        let found = decode(OPUS, block);
        assert_eq!(found.formats, [Format::OggOpus]);
        assert_eq!(found.titles, [Some("overseer - Tone".to_owned())]);
        // The header and the last page give the exact length. The first packet
        // has 20 ms, but 312 samples are not a part of the audio.
        assert_eq!(found.log, [(START, 648), (None, LENGTH - 648)]);
        // The start and the end of the tone are not accurate.
        let middle = &found.samples[2 * 4800..2 * (LENGTH - 4800)];
        assert_tone(middle, 0.01);
    }
}

/// Many stations start a new stream for each song. No audio is missing there.
#[test]
fn continues_with_the_next_song() {
    for data in [FLAC, OGG_FLAC, OPUS] {
        let one = decode(&with_end(data), 1460);
        let found = decode(&with_end(&data.repeat(3)), 1460);
        assert_eq!(found.interruptions(), [START, None]);
        assert_eq!(found.titles.len(), 3);
        assert!(found.samples == one.samples.repeat(3));
    }
    // A station can also change the codec.
    let found = decode(&[OPUS, OGG_FLAC].concat(), 1460);
    assert_eq!(found.formats, [Format::OggOpus, Format::OggFlac]);
    assert_eq!(found.interruptions(), [START, None]);
    assert_eq!(found.samples.len(), 4 * LENGTH);
}

#[test]
fn finds_missing_pages() {
    for (data, settling) in [(OGG_FLAC, 4096), (OPUS, 24_000)] {
        let all = decode(data, 1460);
        let mut part = pages(data);
        part.remove(6);
        let found = decode(&part.concat(), 1460);
        assert_eq!(found.interruptions(), [START, None, LOST, None]);
        assert_eq!(found.log[2].1, settling);
        // The samples after the interruption are correct.
        let end = found.log[3].1 * 2;
        let (a, b) = (found.samples.iter().rev(), all.samples.iter().rev());
        assert!(a.zip(b).take(end).all(|(a, b)| (a - b).abs() < 1e-5));

        // The last page of a song is missing.
        let mut part = pages(data);
        part.pop();
        let found = decode(&[&part.concat(), data].concat(), 1460);
        assert_eq!(found.interruptions(), [START, None, LOST, None]);

        // A damaged page is a missing page.
        let mut damaged = data.to_vec();
        let start: usize = pages(data)[..6].iter().map(|page| page.len()).sum();
        damaged[start + 60] ^= 1;
        let found = decode(&damaged, 1460);
        assert_eq!(found.interruptions(), [START, None, LOST, None]);
    }
}

/// A new listener gets the header, and then the current position.
#[test]
fn starts_in_the_middle_of_a_song() {
    for (data, settling) in [(OGG_FLAC, 4096), (OPUS, 24_648)] {
        let pages = pages(data);
        let data = [&pages[..2], &pages[7..]].concat().concat();
        let found = decode(&data, 1460);
        assert_eq!(found.interruptions(), [START, None]);
        // Opus also removes 312 samples at the start.
        assert_eq!(found.log[0].1, settling);
    }
    // FLAC without a container has no header at all.
    let found = decode(&with_end(&FLAC[10_000..]), 1460);
    assert_eq!(found.formats, [Format::Flac]);
    assert_eq!(found.interruptions(), [START, None]);
    assert!(found.samples.len() < 2 * LENGTH);
}

#[test]
fn finds_damaged_flac_frames() {
    let all = decode(&with_end(FLAC), 1460).samples;
    let middle = FLAC.len() / 2;
    let mut damaged = FLAC.to_vec();
    damaged[middle] ^= 1;
    let mut short = FLAC.to_vec();
    short.drain(middle..middle + 7);
    let mut long = FLAC.to_vec();
    long.splice(middle..middle, [0xff; 9]);
    for (data, reason) in [(damaged, DAMAGED), (short, DAMAGED), (long, DAMAGED)] {
        for block in [7, 1460] {
            let found = decode(&with_end(&data), block);
            assert_eq!(found.interruptions(), [START, None, reason, None]);
            // Exactly one frame is missing.
            assert_eq!(found.samples.len(), all.len() - 2 * 4096);
            let before = 2 * (found.log[0].1 + found.log[1].1);
            assert!(found.samples[..before] == all[..before]);
            assert!(found.samples[before..] == all[before + 2 * 4096..]);
        }
    }
}

/// Data from the network can contain all values. The decoder must not stop the
/// program, and it must not use much memory.
#[test]
fn survives_incorrect_data() {
    let mut random = 1_u32;
    let mut next = || {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 16) as usize
    };
    for data in [FLAC, OGG_FLAC, OPUS] {
        for _ in 0..40 {
            let mut data = data.to_vec();
            for _ in 0..20 {
                let position = next() % data.len();
                data[position] = next() as u8;
            }
            let mut decoder = Decoder::new(None);
            for data in data.chunks(1460) {
                decoder.decode(data, |_| {});
            }
        }
    }
}
