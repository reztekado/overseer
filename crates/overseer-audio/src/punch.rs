// SPDX-License-Identifier: AGPL-3.0-only

//! How strong a listener feels the beats of the music.
//!
//! The method is that of S. Fenton and H. Lee, "A Perceptual Model of 'Punch'
//! Based on Weighted Transient Loudness" (Journal of the AES, 2019), in the
//! version for real time: "Real-Time System for the Measurement of Perceived
//! Punch" (AES 145, 2018). The papers do not contain all the values. The other
//! values come from measurements of the Perceptual Punch Tool 1.1 of the authors.
//!
//! This is the meter of the earlier program Desvio75.

use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

use overseer_dsp::resample::Resampler;
use overseer_dsp::transient::TransientFilter;

use crate::biquad::{Biquad, Values};
use crate::error::{Error, check_sample_rate};
use crate::k_weighting::ChannelLoudness;
use crate::last::Last;
use crate::loudness::lufs;
use crate::valid;

/// The frames of the method have a fixed number of samples at this rate.
const RATE: u32 = 44_100;
/// The end of the flat range of the audio for the scores, in Hz.
const BANDWIDTH: f64 = 15_000.0;
/// The meter calculates blocks of 50 ms.
const BLOCKS_PER_SECOND: u64 = 20;
/// The blocks for one value of the loudness (400 ms).
const LOUDNESS_BLOCKS: usize = 8;
/// The blocks between two values of the loudness (100 ms).
const LOUDNESS_DISTANCE: u64 = 2;
/// The values of the loudness that are fully in a time of 10 s.
const LOUDNESS_VALUES: usize = 97;
/// The loudness of the music in the listening tests, in LUFS.
const REFERENCE_LOUDNESS: f64 = -23.0;
/// A line of the spectrum passes if its change is more than this number of
/// times the mean change.
const TRANSIENT_THRESHOLD: f64 = 6.75;

/// A frame for one score (100 ms).
const FRAME: usize = 4410;
/// The distance between two frames.
const HOP: usize = FRAME / 2;
/// The octave bands from 63 Hz to 1 kHz.
const BANDS: usize = 5;
/// The scores of 7 s.
const SCORES: usize = 141;
/// The position of the 95th percentile in the sorted scores.
const P95: usize = 134;
/// The range of the scores in dB.
const LOWEST: f64 = -100.0;
const HIGHEST: f64 = 0.0;

/// The punch of the last 7 s, for a loudness of -23 LUFS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Punch {
    /// The highest 5 % of the scores are above this value in dB. A higher value
    /// is more punch.
    pub p95: f64,
    /// `p95` in percent of `mean`. A lower value is more punch, because the two
    /// are negative. The program of the authors shows this value with a minus
    /// sign.
    pub p95m: Option<f64>,
    /// The mean of the scores in dB.
    pub mean: f64,
}

/// Measures how strong the beats of the music feel.
///
/// The results do not change with the size of the blocks.
///
/// The meter reserves memory during the measurement. Do not use it in a sound
/// card callback.
#[derive(Clone, Debug)]
pub struct PunchMeter {
    sample_rate: u32,
    /// The left and the right samples of the block that is not complete.
    samples: [Vec<f64>; 2],
    /// The blocks that are complete.
    blocks: u64,
    loudness: [ChannelLoudness; 2],
    /// The weighted powers of the last blocks.
    block_powers: Last<f64>,
    /// The weighted powers of 400 ms in the last 10 s.
    powers: Last<f64>,
    resampler: Resampler,
    scores: Scores,
}

impl PunchMeter {
    /// Prepares the measurement for a sample rate in Hz.
    ///
    /// Rates without a simple ratio to 44.1 kHz are not possible. All the usual
    /// rates from 8 kHz to 384 kHz are possible.
    pub fn new(sample_rate: u32) -> Result<Self, Error> {
        check_sample_rate(sample_rate)?;
        // Low rates do not contain the full range.
        let bandwidth = BANDWIDTH.min(0.47 * f64::from(sample_rate));
        let resampler = Resampler::new(sample_rate, RATE, bandwidth)
            .ok_or(Error::PunchSampleRate(sample_rate))?;
        let loudness = ChannelLoudness::new(sample_rate);
        Ok(Self {
            sample_rate,
            samples: [Vec::new(), Vec::new()],
            blocks: 0,
            loudness: [loudness.clone(), loudness],
            block_powers: Last::new(LOUDNESS_BLOCKS),
            powers: Last::new(LOUDNESS_VALUES),
            resampler,
            scores: Scores::new(),
        })
    }

    /// Adds samples of the left and the right channel. For a mono signal, give
    /// the same samples two times.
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
    /// The measurement starts again. Thus no result contains samples from
    /// before and after the gap.
    pub fn restart(&mut self) {
        self.samples.iter_mut().for_each(Vec::clear);
        self.blocks = 0;
        self.loudness.iter_mut().for_each(ChannelLoudness::restart);
        self.block_powers.clear();
        self.powers.clear();
        self.resampler.restart();
        self.scores.restart();
    }

    /// The results of this moment. `None` in the first 10 s, and if the last
    /// 10 s have no part above -70 LUFS.
    #[must_use]
    pub fn punch(&self) -> Option<Punch> {
        self.scores.punch(self.long_term()?)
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
        self.block_powers.push(power.sum());
        self.blocks += 1;
        if self.block_powers.is_full() && self.blocks.is_multiple_of(LOUDNESS_DISTANCE) {
            let sum: f64 = self.block_powers.oldest().sum();
            self.powers.push(sum / LOUDNESS_BLOCKS as f64);
        }

        let [left, right] = &self.samples;
        let mono = left.iter().zip(right).map(|(l, r)| (0.5 * (l + r)) as f32);
        let mono: Vec<f32> = mono.collect();
        let mut audio = Vec::new();
        self.resampler.process(&mono, &mut audio);
        let audio: Vec<f64> = audio.into_iter().map(f64::from).collect();
        self.scores.process(&audio);
        self.samples.iter_mut().for_each(Vec::clear);
    }

    /// The loudness of the last 10 s in LUFS, with the two gates of ITU-R
    /// BS.1770-6.
    fn long_term(&self) -> Option<f64> {
        const ABSOLUTE_GATE: f64 = -70.0;
        const RELATIVE_GATE: f64 = -10.0;
        let loudness_above = |gate: f64| {
            let powers = self.powers.oldest().filter(|&power| lufs(power) > gate);
            let (count, sum) = powers.fold((0, 0.0), |(count, sum), x| (count + 1, sum + x));
            (count > 0).then(|| lufs(sum / f64::from(count)))
        };
        if !self.powers.is_full() {
            return None;
        }
        let first = loudness_above(ABSOLUTE_GATE)?;
        loudness_above(ABSOLUTE_GATE.max(first + RELATIVE_GATE))
    }
}

/// Calculates the scores from the audio at [`RATE`].
#[derive(Clone, Debug)]
struct Scores {
    transients: TransientFilter,
    weighting: [Biquad; 2],
    bands: Vec<Band>,
    /// The scores in dB at the real level, or `None` for a frame without the
    /// start of a sound.
    values: Last<Option<f64>>,
}

impl Scores {
    fn new() -> Self {
        Self {
            transients: TransientFilter::new(TRANSIENT_THRESHOLD),
            weighting: [high_shelf(1000.0, 10.0), high_pass(59.0)].map(Biquad::new),
            bands: (1..=BANDS).map(Band::new).collect(),
            values: Last::new(SCORES),
        }
    }

    fn restart(&mut self) {
        self.transients.restart();
        self.weighting.iter_mut().for_each(Biquad::restart);
        self.bands.iter_mut().for_each(Band::restart);
        self.values.clear();
    }

    fn process(&mut self, audio: &[f64]) {
        let mut transients = Vec::new();
        self.transients.process(audio, &mut transients);
        for x in transients {
            let x = filter(&mut self.weighting, x);
            for band in &mut self.bands {
                let x = filter(&mut band.filter, x);
                band.samples.push(x);
            }
            if self.bands[0].samples.len() == FRAME {
                self.add_score();
            }
        }
        let bands = self.bands.iter_mut().flat_map(|band| &mut band.filter);
        bands
            .chain(&mut self.weighting)
            .for_each(Biquad::remove_tiny_values);
    }

    fn add_score(&mut self) {
        let mut sum = 0.0;
        for band in &mut self.bands {
            sum += band.onsets.weigh(&band.samples);
            band.samples.drain(..HOP);
        }
        self.values.push((sum > 0.0).then(|| lufs(sum)));
    }

    /// `loudness` is the loudness of approximately the same time in LUFS. In the
    /// listening tests, each piece of 7 s had its own correction to the
    /// reference.
    fn punch(&self, loudness: f64) -> Option<Punch> {
        if !self.values.is_full() {
            return None;
        }
        // The gates for the start of a sound are relative. Thus a gain changes
        // only the scores.
        let gain = REFERENCE_LOUDNESS - loudness;
        let score =
            |x: Option<f64>| x.map_or(LOWEST, |score| (score + gain).clamp(LOWEST, HIGHEST));
        let mut sorted: Vec<f64> = self.values.oldest().map(score).collect();
        sorted.sort_by(f64::total_cmp);
        let mean = sorted.iter().sum::<f64>() / SCORES as f64;
        let p95 = sorted[P95];
        Some(Punch {
            p95,
            p95m: (mean < 0.0).then_some(100.0 * p95 / mean),
            mean,
        })
    }
}

#[derive(Clone, Debug)]
struct Band {
    filter: [Biquad; 3],
    /// The samples of the frame that is not complete.
    samples: Vec<f64>,
    onsets: Onsets,
}

impl Band {
    /// `number` starts with 1.
    fn new(number: usize) -> Self {
        // The exact centre frequency of IEC 61260-1.
        let center = 1000.0 * 10_f64.powf(0.3 * (number as f64 - BANDS as f64));
        // The program of the authors has values with four decimals. This
        // increases the level in the lowest band by up to 13 dB.
        let round = |x: f64| (x * 1e4).round() / 1e4;
        Self {
            filter: octave(center).map(|values| Biquad::new(values.map(round))),
            samples: Vec::with_capacity(FRAME),
            onsets: Onsets::new(number),
        }
    }

    fn restart(&mut self) {
        self.filter.iter_mut().for_each(Biquad::restart);
        self.samples.clear();
        self.onsets.restart();
    }
}

/// The samples for one fine energy (1.4 ms).
const FINE_LENGTH: usize = 63;
/// The fine energies of one frame. As in Desvio75, they do not include the last
/// 10 ms of the frame.
const FINE: usize = 63;
/// The fine energies that stay from the frame before.
const OLD_FINE: usize = 31;
/// The last frames for the threshold of the energy, with the new frame.
const MEDIAN_FRAMES: usize = 5;
const MEAN_FRAMES: usize = 3;

/// Finds the start of a sound in one octave band.
#[derive(Clone, Debug)]
struct Onsets {
    /// The number of the band, starting with 1.
    band: usize,
    /// The energies of the last frames.
    energies: Last<f64>,
    fine: [f64; OLD_FINE + FINE],
    envelope: f64,
}

impl Onsets {
    fn new(band: usize) -> Self {
        Self {
            band,
            energies: Last::new(MEDIAN_FRAMES),
            fine: [0.0; OLD_FINE + FINE],
            envelope: 0.0,
        }
    }

    fn restart(&mut self) {
        *self = Self::new(self.band);
    }

    /// The power of the frame, weighted for the punch. It is 0 without the start
    /// of a sound.
    fn weigh(&mut self, frame: &[f64]) -> f64 {
        /// The factors of an envelope that rises in 150 ms and falls in 15 ms.
        const RISE: f64 = 0.990_521_4;
        const FALL: f64 = 0.909_156_4;
        self.fine.copy_within(FINE.., 0);
        let parts = frame.chunks(FINE_LENGTH);
        for (fine, part) in self.fine[OLD_FINE..].iter_mut().zip(parts) {
            *fine = energy(part);
        }
        let envelope = self.fine.map(|energy| {
            let factor = if self.envelope > energy { FALL } else { RISE };
            self.envelope = energy + (self.envelope - energy) * factor;
            self.envelope
        });

        let total = energy(frame);
        self.energies.push(total);
        if total <= self.threshold() {
            return 0.0;
        }
        // The paper of 2019 has this weight without the 1. The program of the
        // authors agrees with the sum.
        let weight = 0.954 - 0.171 * self.band as f64 - 0.088 * onset_step(&envelope);
        total / frame.len() as f64 * (1.0 + weight)
    }

    /// The sum of the mean and the median of the last energies.
    fn threshold(&self) -> f64 {
        let mut last = [0.0; MEDIAN_FRAMES];
        for (last, energy) in last.iter_mut().zip(self.energies.newest()) {
            *last = energy;
        }
        let mean = last[..MEAN_FRAMES].iter().sum::<f64>() / MEAN_FRAMES as f64;
        last.sort_by(f64::total_cmp);
        mean + last[MEDIAN_FRAMES / 2]
    }
}

fn energy(samples: &[f64]) -> f64 {
    samples.iter().map(|x| x * x).sum()
}

/// A step from 1 for a fast start to 6 for a slow start.
fn onset_step(envelope: &[f64]) -> f64 {
    /// The part of the highest value at the start of the sound.
    const START: f64 = 0.01;
    let first_highest = |best: usize, n: usize| {
        if envelope[n] > envelope[best] {
            n
        } else {
            best
        }
    };
    let peak = (0..envelope.len()).fold(0, first_highest);
    let start = (1..peak)
        .rev()
        .find(|&n| envelope[n] <= START * envelope[peak] && envelope[n] <= envelope[n - 1])
        .unwrap_or(1);
    if peak == start {
        return 5.0;
    }
    let Some(steps) = peak.checked_sub(start) else {
        return 6.0;
    };
    let milliseconds = (1e3 * (steps * FINE_LENGTH) as f64 / f64::from(RATE)).round();
    match milliseconds as u32 {
        0..5 => 1.0,
        5..10 => 2.0,
        10..20 => 3.0,
        20..60 => 4.0,
        60..=70 => 5.0,
        _ => 6.0,
    }
}

fn filter(stages: &mut [Biquad], x: f64) -> f64 {
    stages.iter_mut().fold(x, |x, stage| stage.next(x))
}

/// Increases the frequencies above `frequency` by `gain_db`.
fn high_shelf(frequency: f64, gain_db: f64) -> Values {
    let a = 10_f64.powf(gain_db / 40.0);
    let (sin, cos) = (TAU * frequency / f64::from(RATE)).sin_cos();
    let slope = 2.0 * a.sqrt() * sin * FRAC_1_SQRT_2;
    let (sum, difference) = (a + 1.0, a - 1.0);
    let a0 = sum - difference * cos + slope;
    [
        a * (sum + difference * cos + slope) / a0,
        -2.0 * a * (difference + sum * cos) / a0,
        a * (sum + difference * cos - slope) / a0,
        2.0 * (difference - sum * cos) / a0,
        (sum - difference * cos - slope) / a0,
    ]
}

/// A Butterworth high-pass filter.
fn high_pass(frequency: f64) -> Values {
    let k = (PI * frequency / f64::from(RATE)).tan();
    let slope = k / FRAC_1_SQRT_2;
    let a0 = 1.0 + slope + k * k;
    [
        1.0 / a0,
        -2.0 / a0,
        1.0 / a0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - slope + k * k) / a0,
    ]
}

/// A Butterworth band-pass filter of the sixth order for one octave of
/// IEC 61260-1, which is a factor of 10^0.3.
fn octave(center: f64) -> [Values; 3] {
    let edge = |exponent: f64| (PI * center * 10_f64.powf(exponent) / f64::from(RATE)).tan();
    let (low, high) = (edge(-0.15), edge(0.15));
    let (width, square) = (high - low, low * high);
    // Each pole of the low-pass filter of the third order gives two poles of the
    // band-pass filter. One pole of each complex pair is sufficient.
    [(2.0 / 3.0, 1.0), (1.0, 1.0), (2.0 / 3.0, -1.0)].map(|(turn, sign)| {
        let (sin, cos) = f64::sin_cos(PI * turn);
        let (re, im) = (width / 2.0 * cos, width / 2.0 * sin);
        let (root_re, root_im) = square_root(re * re - im * im - square, 2.0 * re * im);
        let (re, im) = (re + sign * root_re, im + sign * root_im);
        // The bilinear transform: (1 + pole) / (1 - pole).
        let distance = (1.0 - re).powi(2) + im * im;
        let gain = width / distance;
        let pole_re = (1.0 - re * re - im * im) / distance;
        let pole_im = 2.0 * im / distance;
        [
            gain,
            0.0,
            -gain,
            -2.0 * pole_re,
            pole_re * pole_re + pole_im * pole_im,
        ]
    })
}

/// The square root of a complex number with a real part that is not negative.
fn square_root(re: f64, im: f64) -> (f64, f64) {
    let magnitude = re.hypot(im);
    (
        ((magnitude + re) / 2.0).sqrt(),
        ((magnitude - re) / 2.0).sqrt().copysign(im),
    )
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::{
        Biquad, FINE, HOP, OLD_FINE, RATE, REFERENCE_LOUDNESS, Scores, filter, high_pass,
        high_shelf, octave, onset_step,
    };

    /// The Perceptual Punch Tool 1.1 measured this signal, and showed these
    /// scores immediately after its end. Desvio75 uses the same test.
    #[test]
    fn scores_are_those_of_the_original_program() {
        let signal = |n: usize| {
            let time = (n % 22_050) as f64;
            let sine = |frequency: f64| (TAU * frequency * time / f64::from(RATE)).sin();
            0.5 * (-time / 1500.0).exp() * (sine(80.0) + 0.5 * sine(900.0))
        };
        // The filter for the transients has a different delay in the original
        // program.
        let mut audio = vec![0.0; 512];
        audio.extend((0..30 * RATE as usize).map(signal));
        audio.resize(603 * HOP + 1024, 0.0);
        let mut scores = Scores::new();
        scores.process(&audio);
        let punch = scores.punch(REFERENCE_LOUDNESS).unwrap();
        assert!((punch.mean - -79.0084).abs() < 0.02, "{punch:?}");
        assert!((punch.p95 - -12.8947).abs() < 0.02, "{punch:?}");
        assert!((punch.p95m.unwrap() - 16.3207).abs() < 0.02, "{punch:?}");
        let empty = scores.values.oldest().filter(Option::is_none).count();
        assert_eq!(empty, 106);
    }

    #[test]
    fn onset_time_gives_the_step() {
        let step = |peak: usize| {
            let mut envelope = [0.0; OLD_FINE + FINE];
            envelope[10 + peak] = 1.0;
            envelope[11..10 + peak].fill(0.5);
            onset_step(&envelope)
        };
        // One place is 1.43 ms.
        assert_eq!(
            [2, 5, 10, 20, 45, 60].map(step),
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        );
    }

    /// The gain in dB for a sine tone.
    fn gain(values: &[[f64; 5]], frequency: f64) -> f64 {
        let mut stages: Vec<Biquad> = values.iter().copied().map(Biquad::new).collect();
        let count = RATE as usize;
        let tone = |n: usize| (TAU * frequency * n as f64 / f64::from(RATE)).sin();
        let output: Vec<f64> = (0..2 * count)
            .map(|n| filter(&mut stages, tone(n)))
            .collect();
        let power: f64 = output[count..].iter().map(|y| y * y).sum();
        10.0 * (2.0 * power / count as f64).log10()
    }

    #[test]
    fn filters_have_the_correct_response() {
        let near = |value: f64, expected: f64| {
            assert!((value - expected).abs() < 0.1, "{value} is not {expected}");
        };
        for center in [63.1, 1000.0] {
            let filter = octave(center);
            near(gain(&filter, center), 0.0);
            near(gain(&filter, center * 10_f64.powf(-0.15)), -3.01);
            near(gain(&filter, center * 10_f64.powf(0.15)), -3.01);
            assert!(gain(&filter, center * 2.0) < -18.0);
        }
        let shelf = [high_shelf(1000.0, 10.0)];
        near(gain(&shelf, 50.0), 0.0);
        near(gain(&shelf, 1000.0), 5.0);
        near(gain(&shelf, 10_000.0), 10.0);
        let high_pass = [high_pass(59.0)];
        near(gain(&high_pass, 59.0), -3.01);
        near(gain(&high_pass, 1000.0), 0.0);
    }
}
