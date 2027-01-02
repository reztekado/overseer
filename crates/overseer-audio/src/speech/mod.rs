// SPDX-License-Identifier: AGPL-3.0-only

//! The clarity and the loudness of speech.
//!
//! The method for the clarity is LEAP: R. Huber, C. Spille and B. T. Meyer,
//! "Single-ended prediction of listening effort based on automatic speech
//! recognition" (Interspeech 2017), and R. Huber et al., "Improvement of
//! broadcast speech intelligibility based on instantaneous listening effort"
//! (DAGA 2021). R. Huber and J. Rennies showed the formula in the ETSI STQ
//! Workshop 2022. A network gives the probability of each speech sound. In clear
//! speech, these change quickly. Music or noise makes them similar at all
//! times.
//!
//! The networks are those of the earlier program Desvio75. The scale follows the
//! speech transmission index (STI) of IEC 60268-16. The loudness of the
//! programme (LUFS-L) is the anchor for the level: the level of the full signal
//! has no effect. A voice that is much quieter than LUFS-L or
//! than the integrated loudness (LUFS-I) gets a lower value.

mod detector;
mod header;
mod network;
mod phones;

use std::ops::RangeInclusive;
use std::sync::Arc;

use overseer_dsp::resample::Resampler;

use crate::error::{Error, check_sample_rate};
use crate::k_weighting::ChannelLoudness;
use crate::last::Last;
use crate::loudness::{Blocks, LongTerm, lufs};
use crate::valid;
use detector::{Detector, DetectorNetwork};
use network::Tensors;
use phones::{PHONES, PhoneMeter, PhoneNetwork};

/// The networks need this sample rate.
const RATE: u32 = 16_000;
/// The end of the flat range of the audio for the networks, in Hz.
const BANDWIDTH: f64 = 7600.0;
/// The meter calculates blocks of 50 ms.
const BLOCKS_PER_SECOND: u64 = 20;
/// The time of the mean values.
const SECONDS: usize = 10;
/// The speech in this time that is necessary for a result.
const MIN_SPEECH: usize = 2;
/// The results stay for this time after the end of the speech.
const HOLD: usize = 2;
/// The steps of 30 ms between the speech sounds that the meter compares.
const LAGS: RangeInclusive<usize> = 12..=27;
/// The networks get a signal with this LUFS-L. The punch meter uses the same
/// value.
const REFERENCE_LOUDNESS: f64 = -23.0;

/// The trained networks for [`SpeechMeter`]. A copy is fast, and uses the same
/// memory.
#[derive(Clone, Debug)]
pub struct SpeechNetworks {
    detector: Arc<DetectorNetwork>,
    phones: Arc<PhoneNetwork>,
}

impl SpeechNetworks {
    /// Reads the contents of the file `speech/speech.safetensors`.
    pub fn read(file: &[u8]) -> Result<Self, Error> {
        Self::try_read(file).ok_or(Error::SpeechNetworks)
    }

    fn try_read(file: &[u8]) -> Option<Self> {
        let tensors = Tensors::read(file)?;
        Some(Self {
            detector: Arc::new(DetectorNetwork::read(&tensors)?),
            phones: Arc::new(PhoneNetwork::read(&tensors)?),
        })
    }
}

/// The three zones of the clarity, for a colour on the display.
///
/// The limits are 40 % and 55 %. The zone changes only when the clarity is 3
/// points after a limit, so that a value near a limit does not change the colour
/// again and again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechZone {
    /// Green: listeners understand the speech easily.
    Clear,
    /// Yellow: listeners need more effort.
    Problematic,
    /// Red: listeners do not understand a part of the speech.
    Unclear,
}

impl SpeechZone {
    /// The lowest clarity of the yellow zone and of the green zone.
    const LIMITS: [f64; 2] = [40.0, 55.0];
    /// The distance after a limit that is necessary for a change.
    const MARGIN: f64 = 3.0;

    fn new(clarity: f64) -> Self {
        let [yellow, green] = Self::LIMITS;
        if clarity >= green {
            Self::Clear
        } else if clarity >= yellow {
            Self::Problematic
        } else {
            Self::Unclear
        }
    }

    /// The zone after `self`, which is the zone of the last block.
    fn next(self, clarity: f64) -> Self {
        // If the zone stays the same with the margin in one direction, the
        // value is not far enough from the limit.
        let [low, high] = [-Self::MARGIN, Self::MARGIN].map(|x| Self::new(clarity + x));
        if low == self || high == self {
            self
        } else {
            Self::new(clarity)
        }
    }
}

/// The mean values of the speech in the last 10 s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speech {
    /// How clear the speech is above music, noise and distortion, from 0 % to
    /// 100 %. It is lower if the speech is much quieter than the programme. This
    /// is an estimate with its own scale, not a standard.
    pub clarity: f64,
    /// The zone of the clarity.
    pub zone: SpeechZone,
    /// The loudness of the parts with speech in LUFS.
    pub loudness: f64,
    /// The loudness of the speech above that of the programme in LU. Negative
    /// values are for quiet speech. The loudness of the programme is the larger
    /// one of LUFS-L and LUFS-I at the times with speech.
    pub above_programme: f64,
}

/// Measures the clarity and the loudness of speech.
///
/// The results do not change with the size of the blocks.
///
/// The meter needs much more time than [`Meter`](crate::Meter), and it reserves
/// memory during the measurement. Do not use it in a sound card callback: use a
/// different thread.
#[derive(Clone, Debug)]
pub struct SpeechMeter {
    sample_rate: u32,
    /// The left and the right samples of the block that is not complete.
    samples: [Vec<f64>; 2],
    /// The blocks that are complete.
    blocks: u64,
    loudness: [ChannelLoudness; 2],
    long_term: LongTerm,
    /// All the blocks from the start, for LUFS-I.
    all: Blocks,
    integrated: Option<f64>,
    /// The factor at the end of the last block that changes the signal to
    /// [`REFERENCE_LOUDNESS`].
    gain: f32,
    resampler: Resampler,
    detector: Detector,
    phones: PhoneMeter,
    /// The samples that the detector has not used yet.
    waiting: Vec<f32>,
    /// The decisions of the detector for the last steps.
    decisions: Last<bool>,
    /// The last moments, with `None` for a time without speech.
    moments: Last<Option<Moment>>,
    distance: SpeechMean,
    power: SpeechMean,
    /// The larger one of LUFS-L and LUFS-I at the times with speech.
    programme: SpeechMean,
    /// The results at the end of the last block.
    speech: Option<Speech>,
}

impl SpeechMeter {
    /// Prepares the measurement for a sample rate in Hz.
    ///
    /// Rates below 15 201 Hz are not possible, and also rates without a simple
    /// ratio to 16 kHz. All the usual rates from 16 kHz to 384 kHz are
    /// possible.
    pub fn new(networks: &SpeechNetworks, sample_rate: u32) -> Result<Self, Error> {
        check_sample_rate(sample_rate)?;
        let resampler = Resampler::new(sample_rate, RATE, BANDWIDTH)
            .ok_or(Error::SpeechSampleRate(sample_rate))?;
        let detector = Detector::new(Arc::clone(&networks.detector));
        let phones = PhoneMeter::new(Arc::clone(&networks.phones));
        let loudness = ChannelLoudness::new(sample_rate);
        Ok(Self {
            sample_rate,
            samples: [Vec::new(), Vec::new()],
            blocks: 0,
            loudness: [loudness.clone(), loudness],
            long_term: LongTerm::new(),
            all: Blocks::new(),
            integrated: None,
            gain: 1.0,
            resampler,
            detector,
            waiting: Vec::new(),
            decisions: Last::new(phones.delay() / detector::STEP + 3),
            moments: Last::new(LAGS.end() + 1),
            distance: SpeechMean::new(f64::from(RATE) / phones::STEP as f64),
            power: SpeechMean::new(BLOCKS_PER_SECOND as f64),
            programme: SpeechMean::new(BLOCKS_PER_SECOND as f64),
            speech: None,
            phones,
        })
    }

    /// Adds samples of the left and the right channel. For a mono signal, give
    /// the same samples two times. The loudness is then that of two
    /// loudspeakers, as for [`Channel::DualMono`](crate::Channel::DualMono).
    ///
    /// The meter uses 0 for a sample that is not valid.
    ///
    /// # Panics
    ///
    /// If the channels have different lengths.
    pub fn process(&mut self, left: &[f64], right: &[f64]) {
        assert_eq!(
            left.len(),
            right.len(),
            "the channels have different lengths"
        );
        let mut start = 0;
        while start < left.len() {
            let missing = self.block_length() - self.samples[0].len();
            let end = left.len().min(start + missing);
            for (samples, input) in self.samples.iter_mut().zip([left, right]) {
                let input = input[start..end].iter();
                samples.extend(input.map(|&x| valid(x).unwrap_or(0.0)));
            }
            start = end;
            if self.samples[0].len() == self.block_length() {
                self.complete_block();
            }
        }
    }

    /// Call this after a gap in the signal, before the next samples.
    ///
    /// The measurement starts again, and also LUFS-I. Thus no result contains
    /// samples from before and after the gap.
    pub fn restart(&mut self) {
        self.samples.iter_mut().for_each(Vec::clear);
        self.blocks = 0;
        self.loudness.iter_mut().for_each(ChannelLoudness::restart);
        self.long_term.restart();
        self.all = Blocks::new();
        self.integrated = None;
        self.gain = 1.0;
        self.resampler.restart();
        self.detector.restart();
        self.phones.restart();
        self.waiting.clear();
        self.decisions.clear();
        self.moments.clear();
        self.distance.values.clear();
        self.power.values.clear();
        self.programme.values.clear();
        self.speech = None;
    }

    /// The results of this moment. `None` without speech.
    ///
    /// The results start after 2 s of speech, and stop 2 s after its end.
    #[must_use]
    pub fn speech(&self) -> Option<Speech> {
        self.speech
    }

    fn results(&self) -> Option<Speech> {
        let loudness = self.power.mean().map(lufs).filter(|x| x.is_finite())?;
        let above_programme = loudness - self.programme.mean()?;
        let clarity = clarity(self.distance.mean()?) * level_factor(above_programme);
        let zone = match self.speech {
            Some(last) => last.zone.next(clarity),
            None => SpeechZone::new(clarity),
        };
        Some(Speech {
            clarity,
            zone,
            loudness,
            above_programme,
        })
    }

    /// The length of the current block. At some rates, the blocks have two
    /// different lengths.
    fn block_length(&self) -> usize {
        let start = |block: u64| block * u64::from(self.sample_rate) / BLOCKS_PER_SECOND;
        (start(self.blocks + 1) - start(self.blocks)) as usize
    }

    fn complete_block(&mut self) {
        let channels = self.loudness.iter_mut().zip(&self.samples);
        let power = channels.map(|(channel, samples)| channel.power(samples));
        let power = power.sum();
        if let Some(block) = self.long_term.add(power) {
            self.all.add(block);
            self.integrated = self.all.integrated();
        }
        let long_term = self.long_term.loudness();

        let [left, right] = &self.samples;
        let mono = left.iter().zip(right).map(|(l, r)| (0.5 * (l + r)) as f32);
        let mono: Vec<f32> = mono.collect();
        let mut audio = Vec::new();
        self.resampler.process(&mono, &mut audio);
        self.change_level(&mut audio, long_term);
        self.find_speech(&audio);
        // The detector uses 32 ms for a decision, thus the last one is for this
        // block.
        let is_speech = self.decisions.newest().next() == Some(true);
        self.power.values.push(is_speech.then_some(power));
        // LUFS-L finds a change at once. LUFS-I stays after LUFS-L is the
        // loudness of the quiet voice.
        let programme = [long_term, self.integrated].into_iter().flatten();
        let programme = programme.reduce(f64::max).filter(|_| is_speech);
        self.programme.values.push(programme);
        self.compare_sounds(&audio);
        self.speech = self.results();
        self.samples.iter_mut().for_each(Vec::clear);
        self.blocks += 1;
    }

    /// Changes the signal to [`REFERENCE_LOUDNESS`]. The factor changes slowly
    /// in the block. Without a loudness, it stays the same.
    fn change_level(&mut self, audio: &mut [f32], long_term: Option<f64>) {
        let start = self.gain;
        if let Some(loudness) = long_term {
            self.gain = 10_f64.powf((REFERENCE_LOUDNESS - loudness) / 20.0) as f32;
        }
        let step = (self.gain - start) / audio.len() as f32;
        for (n, x) in (1_u16..).zip(audio) {
            *x *= start + step * f32::from(n);
        }
    }

    fn find_speech(&mut self, audio: &[f32]) {
        const THRESHOLD: f32 = 0.5;
        self.waiting.extend_from_slice(audio);
        let (steps, rest) = self.waiting.as_chunks::<{ detector::STEP }>();
        for step in steps {
            self.decisions.push(self.detector.next(step) > THRESHOLD);
        }
        self.waiting = rest.to_vec();
    }

    fn compare_sounds(&mut self, audio: &[f32]) {
        let delay = self.phones.delay();
        self.phones.process(audio, |phones, newer| {
            // The detector has not used the last samples yet.
            let age = (newer + delay).saturating_sub(self.waiting.len());
            let decision = self.decisions.newest().nth(age / detector::STEP);
            let moment = (decision == Some(true)).then(|| Moment::new(phones));
            self.moments.push(moment);
            let distance = moment.and_then(|now| {
                let (count, sum) = self
                    .moments
                    .newest()
                    .enumerate()
                    .filter(|(lag, _)| LAGS.contains(lag))
                    .filter_map(|(_, moment)| moment)
                    .map(|moment| now.distance(&moment))
                    .fold((0, 0.0), |(count, sum), x| (count + 1, sum + x));
                (count > 0).then(|| sum / f64::from(count))
            });
            self.distance.values.push(distance);
        });
    }
}

/// The mean distance of the speech sounds in 0.36 s to 0.81 s, as a value in
/// percent.
///
/// The scale follows the speech transmission index (STI) of IEC 60268-16, where
/// 100 % is an STI of 1. It is a straight line through the values of 14 voices
/// with known steady noise and reverberation. The error is 0.08 (RMS) for a
/// voice that is not in the calculation. There was no comparison with
/// listeners.
fn clarity(distance: f64) -> f64 {
    const LOWEST: f64 = 20.0;
    const SLOPE: f64 = 7.3;
    (LOWEST + SLOPE * distance).min(100.0)
}

/// The part of the clarity that stays if the speech has a different loudness
/// than the programme.
///
/// EBU R 128 s4 permits dialogue up to 5 LU below the programme loudness, and
/// the comfort zone in EBU Tech 3343 has the same limit. Thus there is no effect
/// up to there. The end of the range is a choice without a test with listeners.
fn level_factor(above_programme: f64) -> f64 {
    const RANGE: [f64; 2] = [-15.0, -5.0];
    let [low, high] = RANGE;
    ((above_programme - low) / (high - low)).clamp(0.0, 1.0)
}

/// The mean of the last 10 s, only from the parts with speech.
#[derive(Clone, Debug)]
struct SpeechMean {
    /// `None` for a part without speech.
    values: Last<Option<f64>>,
}

impl SpeechMean {
    fn new(values_per_second: f64) -> Self {
        Self {
            values: Last::new((values_per_second * SECONDS as f64) as usize),
        }
    }

    fn mean(&self) -> Option<f64> {
        let part = |seconds: usize| self.values.capacity() * seconds / SECONDS;
        let is_active = self.values.newest().take(part(HOLD)).flatten().count() > 0;
        // The oldest value is the first one, so that the sum is always the same.
        let values = self.values.oldest().flatten();
        let count = values.clone().count();
        let sum: f64 = values.sum();
        (is_active && count >= part(MIN_SPEECH)).then_some(sum / count as f64)
    }
}

/// The probabilities of the speech sounds at one time.
#[derive(Clone, Copy, Debug)]
struct Moment {
    phones: [f32; PHONES],
    logarithms: [f32; PHONES],
}

impl Moment {
    fn new(phones: [f32; PHONES]) -> Self {
        /// Smaller probabilities have no effect.
        const FLOOR: f32 = 1e-4;
        let phones = phones.map(|x| x.max(FLOOR));
        Self {
            phones,
            logarithms: phones.map(f32::ln),
        }
    }

    /// The Kullback-Leibler divergence in both directions.
    fn distance(&self, other: &Self) -> f64 {
        let term = |n: usize| {
            (self.phones[n] - other.phones[n]) * (self.logarithms[n] - other.logarithms[n])
        };
        f64::from((0..PHONES).map(term).sum::<f32>())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::SpeechZone::{Clear, Problematic, Unclear};
    use super::detector::{self, Detector};
    use super::phones::{self, PHONES, PhoneMeter};
    use super::{SpeechMeter, SpeechNetworks, SpeechZone};

    #[test]
    fn zones_change_only_after_the_margin() {
        let first = [100.0, 55.0, 54.9, 40.0, 39.9, 0.0].map(SpeechZone::new);
        let expected = [Clear, Clear, Problematic, Problematic, Unclear, Unclear];
        assert_eq!(first, expected);

        let mut zone = Clear;
        for (clarity, expected) in [
            (52.1, Clear),
            (51.9, Problematic),
            (57.9, Problematic),
            (58.1, Clear),
            (36.0, Unclear),
            (42.9, Unclear),
            (43.1, Problematic),
            (37.1, Problematic),
            (36.9, Unclear),
            (70.0, Clear),
        ] {
            zone = zone.next(clarity);
            assert_eq!(zone, expected, "{clarity}");
        }
    }

    /// The expected values are from the original networks with ONNX Runtime and
    /// a Kaldi calculation in Python.
    #[test]
    fn networks_give_the_original_results() {
        let networks =
            SpeechNetworks::read(include_bytes!("../../../../speech/speech.safetensors")).unwrap();
        let voice = include_bytes!("../../tests/speech/voice.wav")[44..].as_chunks::<2>();
        let value = |&x| f32::from(i16::from_le_bytes(x)) / 32_768.0;
        let speech: Vec<f32> = voice.0.iter().map(value).collect();

        let mut detector = Detector::new(Arc::clone(&networks.detector));
        let steps = speech.as_chunks::<{ detector::STEP }>().0;
        let found: Vec<f32> = steps.iter().map(|step| detector.next(step)).collect();
        for (n, expected) in [
            (45, 0.054),
            (46, 0.212),
            (47, 0.565),
            (48, 0.96),
            (56, 0.996),
        ] {
            assert!((found[n] - expected).abs() < 0.002, "{n}: {}", found[n]);
        }
        assert_eq!(found.iter().filter(|&&x| x > 0.5).count(), 144);

        let mut meter = PhoneMeter::new(Arc::clone(&networks.phones));
        let mut results = Vec::new();
        for part in speech.chunks(777) {
            meter.process(part, |phones, _| results.push(phones));
        }
        // The first results belong to the time before the first sample.
        let results = &results[results.len() - (speech.len() / phones::STEP - 6)..];
        let best = |phones: &[f32; PHONES]| {
            let sounds = phones.iter().copied().enumerate();
            sounds.max_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
        };
        let results: Vec<(usize, f32)> = results.iter().map(best).collect();
        let sounds = [27, 27, 27, 1, 23, 23, 27, 27, 21, 2, 2, 29, 29, 29, 29, 3];
        let start = results
            .windows(sounds.len())
            .position(|part| part.iter().map(|x| x.0).eq(sounds))
            .unwrap();
        let expected = [0.928, 0.905, 0.624, 0.645, 0.266, 0.68, 0.579, 0.521];
        for (result, expected) in results[start..].iter().zip(expected) {
            assert!((result.1 - expected).abs() < 0.005, "{result:?} {expected}");
        }
    }

    /// The server can move the meter to its own thread.
    #[test]
    fn can_go_to_a_different_thread() {
        fn check<T: Send>() {}
        check::<SpeechMeter>();
        check::<SpeechNetworks>();
    }
}
