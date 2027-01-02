// SPDX-License-Identifier: AGPL-3.0-only

//! The stereo decoder: it changes the MPX signal into the audio of the left and
//! the right channel.
//!
//! It has these steps:
//!
//! 1. Find the phase of the pilot for each 10 ms. The window has a length of
//!    0.21 s, so the audio near the pilot has no effect. There is no control
//!    loop, thus no time to lock and no added phase error.
//! 2. Multiply the MPX signal by the wave of 38 kHz. This wave has two times the
//!    phase of the pilot (Recommendation ITU-R BS.450-4, 2.2.2.5). The result
//!    contains the difference signal S.
//! 3. Keep the audio of the sum signal M and of S, with the de-emphasis. The
//!    filter is the same for the two signals, so it does not decrease the stereo
//!    separation.
//! 4. Calculate left = M + S and right = M - S.
//!
//! Without a pilot, S is zero and the two channels have the same mono audio. The
//! decoder does not mix the channels when the reception is weak, as many radios
//! do. It thus gives the signal of the station, with all its noise.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use overseer_cpu::{Instructions, Kernel};
use overseer_dsp::sums::dot;
use overseer_dsp::window::kaiser;

use crate::pilot::{Detector, Fit, SMALLEST_HZ, fit};

/// The audio has the MPX sample rate divided by this number. It is 48 kS/s for
/// 480 kS/s.
pub const DIVISOR: usize = STEPS[0] * STEPS[1];

/// This deviation gives the level 1, which is 0 dB.
pub const FULL_SCALE_HZ: f64 = 75e3;

/// After the start or a restart, the output sample `n` has the time of the MPX
/// sample `DIVISOR * n + FIRST`.
pub const FIRST: usize = SHORT / 2 + STEPS[0] * (TAIL + LONG / 2);

/// The signal is divided into sections of this length: 10 ms for 480 kS/s.
const SECTION: usize = 4800;
/// The phase of a section comes from this number of sections before and after it.
const AROUND: usize = 10;
const WINDOW: usize = 2 * AROUND + 1;
/// The largest standard deviation of the pilot phase, in radians. At this value,
/// noise is so strong that the pilot is not sure.
const LARGEST_PHASE_NOISE: f64 = 0.1;

/// The wave of 38 kHz has exactly this number of periods in [`PERIOD`] samples.
const TURNS: usize = 19;
const PERIOD: usize = 240;

/// The two filters divide the sample rate by these numbers.
const STEPS: [usize; 2] = [5, 2];
/// The length of the first filter. It removes what the division would move into
/// the audio: from 79.35 kHz.
const SHORT: usize = 47;
/// The middle of its slope, as a part of the MPX rate: 48 kHz.
const SHORT_EDGE: f64 = 48.0 / 480.0;
/// The length of the second filter without the de-emphasis. It keeps the audio up
/// to 15 kHz. It removes the pilot, and RDS, which step 2 moves to 16.6 kHz and
/// above.
const LONG: usize = 301;
/// The middle of its slope, as a part of its sample rate: 15.85 kHz.
const LONG_EDGE: f64 = 15.85 / 96.0;
/// The additional length for the de-emphasis, 1 ms. This is 13 times the time
/// constant of 75 µs.
const TAIL: usize = 96;
/// The shape of the Kaiser windows, for approximately 80 dB.
const KAISER: f64 = 7.9;

/// The frequency error of the carrier is a constant value in the audio. A filter
/// with this limit in Hz removes it. At 20 Hz, its loss is 0.01 dB.
const CONSTANT_HZ: f64 = 1.0;

/// The de-emphasis. It must be the same as the pre-emphasis of the station.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Deemphasis {
    /// The signal of the station without a change.
    None,
    /// 50 µs: Brazil (preferred value, Anatel, Ato nº 8104/2022, Anexo I, 1.1.3)
    /// and Europe.
    #[default]
    Us50,
    /// 75 µs: the United States of America.
    Us75,
}

impl Deemphasis {
    /// The time constant in seconds.
    #[must_use]
    pub fn seconds(self) -> f64 {
        match self {
            Self::None => 0.0,
            Self::Us50 => 50e-6,
            Self::Us75 => 75e-6,
        }
    }
}

/// The stereo decoder. Refer to the description of the module.
#[derive(Clone, Debug)]
pub struct Decoder {
    sample_rate: f64,
    detector: Detector,
    weights: Vec<f64>,
    /// The pilot in the last sections.
    vectors: VecDeque<[f64; 2]>,
    /// The MPX signal that has no audio yet.
    mpx: Vec<f64>,
    /// The number of samples in the section that is not full.
    filled: usize,
    /// The pilot at the start of `mpx`.
    last: Option<Pilot>,
    subcarrier: Subcarrier,
    /// The part of `mpx` that step 2 calculated.
    difference: Vec<f64>,
    /// The filters for M and for S.
    channels: [Channel; 2],
    /// The constant value in the left and in the right channel.
    constants: [f64; 2],
}

/// The pilot in the middle of a section.
#[derive(Clone, Copy, Debug)]
struct Pilot {
    /// The phase in radians, compared with a cosine of 19 kHz.
    phase: f64,
    /// The change of the phase in one section.
    turn: f64,
    is_present: bool,
}

impl Decoder {
    /// Makes the decoder. `sample_rate` is that of the [tuner](crate::tuner), in
    /// Hz. It must be approximately 480 kS/s.
    #[must_use]
    pub fn new(sample_rate: f64, deemphasis: Deemphasis) -> Self {
        let weight = |n: usize| (PI * (n + 1) as f64 / (WINDOW + 1) as f64).sin().powi(2);
        let sum: f64 = (0..WINDOW).map(weight).sum();
        let filters = [
            lowpass(SHORT, SHORT_EDGE, 1).collect(),
            audio_filter(deemphasis.seconds() * sample_rate / STEPS[0] as f64),
        ];
        let channel = Channel(std::array::from_fn(|n| {
            Filter::new(&filters[n], STEPS[n], Instructions::best())
        }));
        Self {
            sample_rate,
            detector: Detector::new(SECTION),
            weights: (0..WINDOW).map(|n| weight(n) / sum).collect(),
            vectors: VecDeque::with_capacity(WINDOW + 1),
            mpx: Vec::with_capacity(WINDOW * SECTION),
            filled: 0,
            last: None,
            subcarrier: Subcarrier::new(),
            difference: Vec::with_capacity(WINDOW * SECTION),
            channels: [channel.clone(), channel],
            constants: [0.0; 2],
        }
    }

    /// The sample rate of the audio in Hz.
    #[must_use]
    pub fn sample_rate(&self) -> f64 {
        self.sample_rate / DIVISOR as f64
    }

    /// `true` if the last audio is stereo. `false` if it is mono, or if there was
    /// no audio.
    #[must_use]
    pub fn is_stereo(&self) -> bool {
        self.last.is_some_and(|pilot| pilot.is_present)
    }

    /// Discards the stored signal. Call this before the first block after a gap.
    pub fn restart(&mut self) {
        self.vectors.clear();
        self.mpx.clear();
        self.filled = 0;
        self.last = None;
        for Channel(filters) in &mut self.channels {
            for filter in filters {
                filter.samples.clear();
            }
        }
    }

    /// Adds the output of the tuner in Hz, and writes the audio at the end of
    /// `left` and `right`.
    ///
    /// The level 1 is a deviation of 75 kHz ([`FULL_SCALE_HZ`]), measured before
    /// the de-emphasis. The audio comes approximately 0.12 s after the signal.
    pub fn process(&mut self, mut mpx: &[f64], left: &mut Vec<f64>, right: &mut Vec<f64>) {
        while !mpx.is_empty() {
            let count = (SECTION - self.filled).min(mpx.len());
            self.mpx.extend_from_slice(&mpx[..count]);
            mpx = &mpx[count..];
            self.filled += count;
            if self.filled == SECTION {
                self.filled = 0;
                self.section(left, right);
            }
        }
    }

    /// Calculates the audio up to the middle of the section that is `AROUND`
    /// sections older than the last one.
    fn section(&mut self, left: &mut Vec<f64>, right: &mut Vec<f64>) {
        let newest = &self.mpx[self.mpx.len() - SECTION..];
        self.vectors.push_back(self.detector.section(newest));
        if self.vectors.len() < WINDOW {
            return;
        }
        let now = Pilot::new(fit(self.vectors.make_contiguous(), &self.weights));
        self.vectors.pop_front();
        let (wave, length) = if let Some(last) = self.last {
            (Wave::between(last, now), SECTION)
        } else {
            let mean = self.mpx.iter().sum::<f64>() / self.mpx.len() as f64;
            self.constants = [mean / FULL_SCALE_HZ; 2];
            // The first value also applies to the time before it.
            let sections = AROUND as f64 + 0.5;
            let before = Pilot {
                phase: now.phase - now.turn * sections,
                ..now
            };
            let length = AROUND * SECTION + SECTION / 2;
            (Wave::new(before, now, now.phase), length)
        };
        self.last = Some(now);

        let factor = 1.0 - (-TAU * CONSTANT_HZ / self.sample_rate()).exp();
        let mpx = &self.mpx[..length];
        self.difference.clear();
        self.difference.resize(length, 0.0);
        if wave.gains != [0.0; 2] {
            self.subcarrier.multiply(mpx, wave, &mut self.difference);
        }
        let [main, difference] = &mut self.channels;
        main.process(mpx);
        difference.process(&self.difference);
        self.mpx.drain(..length);

        let mut constants = self.constants;
        for (m, s) in main.output().iter().zip(difference.output()) {
            for (n, (sample, output)) in [(m + s, &mut *left), (m - s, &mut *right)]
                .into_iter()
                .enumerate()
            {
                let sample = sample / FULL_SCALE_HZ - constants[n];
                constants[n] += factor * sample;
                output.push(sample);
            }
        }
        self.constants = constants;
    }
}

impl Pilot {
    fn new(fit: Fit) -> Self {
        Self {
            phase: fit.phase + fit.turn * AROUND as f64,
            turn: fit.turn,
            is_present: fit.deviation_hz >= SMALLEST_HZ && fit.phase_noise <= LARGEST_PHASE_NOISE,
        }
    }
}

/// The change of the phase and of the level of the subcarrier in one part of the
/// signal. The two changes are lines.
#[derive(Clone, Copy, Debug)]
struct Wave {
    phases: [f64; 2],
    gains: [f64; 2],
}

impl Wave {
    fn new(start: Pilot, end: Pilot, end_phase: f64) -> Self {
        Self {
            phases: [start.phase, end_phase],
            gains: [start, end].map(|x| f64::from(u8::from(x.is_present))),
        }
    }

    /// From the middle of a section to the middle of the next one. If the pilot
    /// starts or stops, the level changes slowly, so there is no click.
    fn between(last: Pilot, now: Pilot) -> Self {
        // Without a pilot, a phase is only noise. Calculate it from the other one.
        if !last.is_present {
            let phase = now.phase - now.turn;
            return Self::new(Pilot { phase, ..last }, now, now.phase);
        }
        let expected = last.phase + (last.turn + now.turn) / 2.0;
        if !now.is_present {
            return Self::new(last, now, last.phase + last.turn);
        }
        // The phase is known except for full turns.
        let turns = ((expected - now.phase) / TAU).round();
        Self::new(last, now, now.phase + TAU * turns)
    }
}

/// The nominal wave of 38 kHz.
#[derive(Clone, Debug)]
struct Subcarrier {
    cos: [f64; PERIOD],
    sin: [f64; PERIOD],
    instructions: Instructions,
}

impl Subcarrier {
    fn new() -> Self {
        // The whole numbers remove the rounding errors of a long signal.
        let angle = |n: usize| TAU * (n * TURNS % PERIOD) as f64 / PERIOD as f64;
        Self {
            cos: std::array::from_fn(|n| angle(n).cos()),
            sin: std::array::from_fn(|n| angle(n).sin()),
            instructions: Instructions::best(),
        }
    }

    /// The length must be a multiple of [`PERIOD`], and `mpx` must start with the
    /// phase zero of the nominal wave.
    fn multiply(&self, mpx: &[f64], wave: Wave, output: &mut [f64]) {
        self.instructions.run(Multiply {
            subcarrier: self,
            mpx: mpx.as_chunks().0,
            wave,
            output: output.as_chunks_mut().0,
        });
    }
}

struct Multiply<'a> {
    subcarrier: &'a Subcarrier,
    mpx: &'a [[f64; PERIOD]],
    wave: Wave,
    output: &'a mut [[f64; PERIOD]],
}

impl Kernel for Multiply<'_> {
    type Output = ();

    #[inline(always)]
    fn run(self) {
        let Subcarrier { cos, sin, .. } = self.subcarrier;
        let parts = self.mpx.len() as f64;
        let line = |[start, end]: [f64; 2], part: usize| {
            let slope = (end - start) / parts;
            (start + slope * (part as f64 + 0.5), slope / PERIOD as f64)
        };
        for (part, (mpx, output)) in self.mpx.iter().zip(self.output).enumerate() {
            let (phase, slope) = line(self.wave.phases, part);
            let (gain, rise) = line(self.wave.gains, part);
            let (s, c) = (2.0 * phase).sin_cos();
            for n in 0..PERIOD {
                let time = n as f64 - (PERIOD - 1) as f64 / 2.0;
                // The angle is less than 0.02, so the series has an error of less
                // than 1e-8.
                let x = 2.0 * slope * time;
                let (small_sin, small_cos) = (x - x * x * x / 6.0, 1.0 - x * x / 2.0);
                let (turn_sin, turn_cos) =
                    (s * small_cos + c * small_sin, c * small_cos - s * small_sin);
                // The pilot is sin(a), and the phase is that of a cosine. Thus
                // sin(2 a) is the negative sine of two times the phase. The factor
                // 2 corrects the mean of the squared sine.
                let wave = -2.0 * (sin[n] * turn_cos + cos[n] * turn_sin);
                output[n] = mpx[n] * wave * (gain + rise * time);
            }
        }
    }
}

/// The two filters of one signal.
#[derive(Clone, Debug)]
struct Channel([Filter; 2]);

impl Channel {
    fn process(&mut self, input: &[f64]) {
        let [first, second] = &mut self.0;
        first.process(input);
        second.process(&first.output);
    }

    fn output(&self) -> &[f64] {
        &self.0[1].output
    }
}

/// A filter that also divides the sample rate. It gives no output before it has
/// all the samples that it needs.
#[derive(Clone, Debug)]
struct Filter {
    /// The filter values. The first one is for the oldest sample.
    values: Vec<f64>,
    divisor: usize,
    samples: Vec<f64>,
    output: Vec<f64>,
    instructions: Instructions,
}

impl Filter {
    /// The first one of `values` is for the newest sample.
    fn new(values: &[f64], divisor: usize, instructions: Instructions) -> Self {
        Self {
            values: values.iter().rev().copied().collect(),
            divisor,
            samples: Vec::new(),
            output: Vec::new(),
            instructions,
        }
    }

    fn process(&mut self, input: &[f64]) {
        self.samples.extend_from_slice(input);
        self.output.clear();
        let windows = self.samples.windows(self.values.len());
        self.output.extend(
            windows
                .step_by(self.divisor)
                .map(|samples| dot(self.instructions, samples, &self.values)),
        );
        self.samples.drain(..self.output.len() * self.divisor);
    }
}

/// A low-pass filter with a gain of 1 at 0 Hz. `edge` is the middle of the slope,
/// as a part of the sample rate. `fine` is the number of values for each sample.
fn lowpass(length: usize, edge: f64, fine: usize) -> impl Iterator<Item = f64> {
    let middle = (length / 2 * fine) as i32;
    let value = move |n: i32| {
        let time = f64::from(n) / fine as f64;
        let x = TAU * edge * time;
        let sinc = if n == 0 { 1.0 } else { x.sin() / x };
        sinc * kaiser(KAISER, time / (length / 2 + 1) as f64)
    };
    let sum: f64 = (-middle..=middle).map(value).sum::<f64>() / fine as f64;
    (-middle..=middle).map(move |n| value(n) / sum)
}

/// The second filter. `constant` is the time constant of the de-emphasis in
/// samples.
///
/// The de-emphasis of a radio is an analog filter. Its usual digital version is
/// not exact at 15 kHz. Here it is a part of the low-pass filter: the result of
/// the analog filter for the continuous low-pass filter, calculated with small
/// steps.
fn audio_filter(constant: f64) -> Vec<f64> {
    /// The steps for each sample.
    const FINE: usize = 64;
    let decay = if constant > 0.0 {
        (-1.0 / (constant * FINE as f64)).exp()
    } else {
        0.0
    };
    let (mut before, mut state) = (0.0, 0.0);
    let fine = lowpass(LONG, LONG_EDGE, FINE).chain(std::iter::repeat_n(0.0, TAIL * FINE));
    let filter = fine.map(|now| {
        let input = if constant > 0.0 {
            (before + now) / 2.0
        } else {
            now
        };
        before = now;
        state = decay * state + (1.0 - decay) * input;
        state
    });
    let values: Vec<f64> = filter.step_by(FINE).collect();
    let sum: f64 = values.iter().sum();
    values.iter().map(|value| value / sum).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        DIVISOR, Decoder, Deemphasis, FIRST, SECTION, SHORT, SHORT_EDGE, STEPS, audio_filter,
        lowpass,
    };
    use overseer_cpu::Instructions;
    use std::f64::consts::TAU;

    const RATE: f64 = 480e3;
    const PILOT_HZ: f64 = 6750.0;

    /// A tone in the audio of the station: frequency in Hz, and the peak deviation
    /// that it causes in the left and in the right channel before the pre-emphasis.
    type Tone = (f64, [f64; 2]);

    /// The sine of a tone after an ideal pre-emphasis.
    fn emphasized(deemphasis: Deemphasis, frequency: f64, time: f64) -> f64 {
        let angle = TAU * frequency * time;
        angle.sin() + TAU * frequency * deemphasis.seconds() * angle.cos()
    }

    /// The MPX signal from the equation in BS.450-4. `pilot_error` is the error of
    /// its frequency in Hz.
    fn station(tones: &[Tone], deemphasis: Deemphasis, pilot_error: f64, seconds: f64) -> Vec<f64> {
        (0..(seconds * RATE) as usize)
            .map(|n| {
                let time = n as f64 / RATE;
                let angle = TAU * ((19e3 + pilot_error) * time).fract() + 0.7;
                let mut channels = [0.0; 2];
                for (frequency, deviation) in tones {
                    let x = emphasized(deemphasis, *frequency, time);
                    channels[0] += deviation[0] * x;
                    channels[1] += deviation[1] * x;
                }
                let [left, right] = channels;
                let rds = 2000.0 * (3.0 * angle).sin();
                (left + right) / 2.0
                    + (left - right) / 2.0 * (2.0 * angle).sin()
                    + PILOT_HZ * angle.sin()
                    + rds
            })
            .collect()
    }

    fn decode(mpx: &[f64], deemphasis: Deemphasis) -> [Vec<f64>; 2] {
        let mut decoder = Decoder::new(RATE, deemphasis);
        let [mut left, mut right] = [Vec::new(), Vec::new()];
        decoder.process(mpx, &mut left, &mut right);
        [left, right]
    }

    /// The largest errors in the two channels after 1.5 s, in dB. The filter for
    /// the constant value is then stable. It changes the level and the phase of a
    /// tone, so the expected value includes it.
    fn errors(audio: &[Vec<f64>; 2], tones: &[Tone]) -> [f64; 2] {
        [0, 1].map(|channel| {
            let samples = audio[channel].iter().enumerate().skip(72_000);
            let error = samples.map(|(n, x)| {
                let time = (DIVISOR * n + FIRST) as f64 / RATE;
                let expected: f64 = tones
                    .iter()
                    .map(|(frequency, deviation)| {
                        let (sin, cos) = (TAU * frequency * time).sin_cos();
                        // The high-pass filter: 1 / (1 + 1 / j f)
                        let ratio = 1.0 / frequency;
                        deviation[channel] * (sin + ratio * cos) / (1.0 + ratio * ratio)
                    })
                    .sum();
                (x - expected / 75e3).abs()
            });
            20.0 * error.fold(0.0, f64::max).log10()
        })
    }

    #[test]
    fn separates_the_channels_at_each_frequency() {
        for deemphasis in [Deemphasis::None, Deemphasis::Us50, Deemphasis::Us75] {
            for frequency in [30.0, 400.0, 1000.0, 5000.0, 10_000.0, 14_987.0] {
                // The high tones have the same deviation after the pre-emphasis.
                let constant = TAU * frequency * deemphasis.seconds();
                let level = 60e3 / constant.hypot(1.0);
                for deviation in [[level, 0.0], [0.0, level], [level, level], [level, -level]] {
                    let tones = [(frequency, deviation)];
                    let mpx = station(&tones, deemphasis, -1.3, 2.0);
                    let errors = errors(&decode(&mpx, deemphasis), &tones);
                    println!("{deemphasis:?} {frequency} {deviation:?}: {errors:.1?} dB");
                    for error in errors {
                        assert!(error < -70.0, "{deemphasis:?} {tones:?}: {error} dB");
                    }
                }
            }
        }
    }

    #[test]
    fn follows_the_largest_errors_of_the_pilot_and_of_the_carrier() {
        let tones = [(1000.0, [40e3, 0.0]), (5300.0, [0.0, 20e3])];
        for error in [-4.0, 0.0, 4.0] {
            let mut mpx = station(&tones, Deemphasis::Us50, error, 2.0);
            for hz in &mut mpx {
                *hz += 2000.0;
            }
            let errors = errors(&decode(&mpx, Deemphasis::Us50), &tones);
            println!("{error} Hz: {errors:.1?} dB");
            assert!(errors.iter().all(|&x| x < -70.0), "{error}: {errors:?}");
        }
    }

    #[test]
    fn a_station_without_a_pilot_is_mono() {
        let mpx: Vec<f64> = (0..960_000)
            .map(|n| 50e3 * (TAU * 1000.0 / RATE * f64::from(n)).sin())
            .collect();
        let audio = decode(&mpx, Deemphasis::None);
        assert!(audio[0] == audio[1]);
        let errors = errors(&audio, &[(1000.0, [50e3; 2])]);
        assert!(errors[0] < -70.0, "{errors:?}");
    }

    #[test]
    fn noise_is_not_a_pilot() {
        // The noise of a free channel, much stronger than a pilot.
        let mut state = 1_u32;
        let mpx: Vec<f64> = (0..4_800_000)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (f64::from(state >> 8) / f64::from(1 << 23) - 1.0) * 150e3
            })
            .collect();
        let mut decoder = Decoder::new(RATE, Deemphasis::Us50);
        for section in mpx.chunks(SECTION) {
            decoder.process(section, &mut Vec::new(), &mut Vec::new());
            assert!(!decoder.is_stereo());
        }
    }

    #[test]
    fn a_change_between_stereo_and_mono_has_no_click() {
        let tones = [(100.0, [30e3, -30e3])];
        let stereo = station(&tones, Deemphasis::None, 0.5, 1.0);
        let mut mpx = stereo.clone();
        mpx.extend(vec![0.0; 480_000]);
        mpx.extend(&stereo);
        let [left, right] = decode(&mpx, Deemphasis::None);
        // The tone is only in the difference signal, so mono is silent.
        assert!(left[80_000..92_000].iter().all(|x| x.abs() < 1e-4));
        for channel in [left, right] {
            let peak = |range: std::ops::Range<usize>| {
                let samples = channel[range].iter();
                samples.fold(0.0, |peak: f64, x| peak.max(x.abs()))
            };
            assert!((peak(4800..40_000) - 0.4).abs() < 1e-3);
            assert!((peak(110_000..130_000) - 0.4).abs() < 1e-3);
            // The filter for the constant value can add 1 % at the start of a tone
            // of 100 Hz.
            assert!(peak(0..channel.len()) < 0.4 * 1.01);
        }
    }

    #[test]
    fn the_filters_keep_the_audio_and_remove_the_other_signals() {
        let gain = |filter: &[f64], f: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (n, value) in filter.iter().enumerate() {
                let (sin, cos) = (TAU * f * n as f64).sin_cos();
                re += value * cos;
                im += value * sin;
            }
            re.hypot(im)
        };
        let first: Vec<f64> = lowpass(SHORT, SHORT_EDGE, 1).collect();
        let rate = RATE / STEPS[0] as f64;
        for deemphasis in [Deemphasis::None, Deemphasis::Us50, Deemphasis::Us75] {
            let second = audio_filter(deemphasis.seconds() * rate);
            let (mut error, mut leak) = (0.0_f64, 0.0_f64);
            for hz in (0..240_000).step_by(50).map(f64::from) {
                let gain = gain(&first, hz / RATE) * gain(&second, hz / rate);
                if hz <= 15e3 {
                    let ideal = 1.0 / (TAU * hz * deemphasis.seconds()).hypot(1.0);
                    error = error.max((20.0 * (gain / ideal).log10()).abs());
                } else if hz >= 16_650.0 {
                    leak = leak.max(gain);
                }
            }
            let leak = 20.0 * leak.log10();
            println!("{deemphasis:?}: {error:.5} dB, {leak:.1} dB");
            assert!(error < 0.003, "{error} dB");
            assert!(leak < -79.0, "{leak} dB");
        }
    }

    #[test]
    fn block_sizes_instructions_and_a_restart_do_not_change_a_bit() {
        let tones = [(1000.0, [40e3, 0.0]), (5300.0, [0.0, 20e3])];
        let mpx = station(&tones, Deemphasis::Us50, 0.3, 0.5);
        let expected = decode(&mpx, Deemphasis::Us50);
        // The filters and the last sections do not give audio.
        assert!(expected[0].len() > 17_000, "{}", expected[0].len());
        for instructions in Instructions::available() {
            let mut decoder = Decoder::new(RATE, Deemphasis::Us50);
            decoder.subcarrier.instructions = instructions;
            for filter in decoder.channels.iter_mut().flat_map(|x| &mut x.0) {
                filter.instructions = instructions;
            }
            for size in [997, SECTION, 100_000] {
                let [mut left, mut right] = [Vec::new(), Vec::new()];
                for block in mpx.chunks(size) {
                    decoder.process(block, &mut left, &mut right);
                }
                assert!(
                    [left, right] == expected,
                    "{instructions:?}, {size} samples"
                );
                assert!(decoder.is_stereo());
                decoder.restart();
                assert!(!decoder.is_stereo());
            }
        }
    }
}
