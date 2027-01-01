// SPDX-License-Identifier: AGPL-3.0-only

//! The meter for loudness, peaks, levels and the stereo signal.

use overseer_cpu::Instructions;
use overseer_dsp::lowpass::Lowpass;
use overseer_dsp::peak::TruePeak;
use overseer_dsp::sums::{dot, sum_and_peak};

use crate::error::{Error, check_sample_rate};
use crate::k_weighting::{AUDIO_LIMIT, KWeighting};
use crate::loudness::{Blocks, lufs};
use crate::stereo::{Stereo, StereoSums};
use crate::{amplitude_decibels, decibels, valid};

/// The number of steps in one second.
const STEPS_PER_SECOND: u64 = 100;
/// The steps of the momentary loudness (400 ms).
const MOMENTARY: usize = 40;
/// The steps of the short-term loudness (3 s).
const SHORT_TERM: usize = 300;
/// The steps between two blocks for the gates (100 ms).
const BLOCK_DISTANCE: u64 = 10;
/// The fall of the peak in the peak to short-term loudness ratio, in dB for
/// each second.
const PEAK_FALL: f64 = 0.5;
/// A sample is at full scale from here. The largest positive sample of a 16-bit
/// integer is 32767 / 32768.
const FULL_SCALE: f64 = 32_767.0 / 32_768.0;
/// This number of samples at full scale, one after the other, is a clip.
const CLIP_LENGTH: u32 = 3;

/// The position of a channel. It sets the weight of the channel in the
/// loudness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// Left, right, centre, or the only channel. The weight is 1.
    Front,
    /// Left surround or right surround. The weight is 1.41.
    Surround,
    /// The low-frequency effects channel. It is not in the loudness.
    LowFrequency,
    /// The only channel, when the listener hears it from two loudspeakers. The
    /// weight is 2, as for two channels with the same signal.
    DualMono,
}

impl Channel {
    fn weight(self) -> f64 {
        match self {
            Self::Front => 1.0,
            Self::Surround => 1.41,
            Self::LowFrequency => 0.0,
            Self::DualMono => 2.0,
        }
    }
}

/// The results for 10 ms.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// The number of samples in each channel from the start of the measurement
    /// to the end of this step.
    pub end: u64,
    /// The momentary loudness in LUFS, from the last 400 ms.
    pub momentary: Option<f64>,
    /// The short-term loudness in LUFS, from the last 3 s.
    pub short_term: Option<f64>,
    /// The peak to short-term loudness ratio (PSR) in dB.
    ///
    /// The definition is that of AES Engineering Brief 373: the sample peak,
    /// which falls by 0.5 dB each second, minus the short-term loudness. It is
    /// not less than 0. There is no result below -70 LUFS.
    pub peak_to_short_term: Option<f64>,
    /// The stereo signal in the last 400 ms. Only if the first two channels are
    /// [`Channel::Front`].
    pub stereo: Option<Stereo>,
    /// The results for each channel.
    pub channels: Vec<ChannelStep>,
}

/// The results for 10 ms of one channel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChannelStep {
    /// The largest magnitude of a sample, as an amplitude.
    pub sample_peak: f64,
    /// The largest magnitude of the signal also between the samples, as an
    /// amplitude. Between the samples, it has a delay of 32 samples. The first
    /// and the last 32 samples of the signal have only their sample peak.
    pub true_peak: f64,
    /// The mean of the squares of the samples.
    pub power: f64,
}

/// The results from the start of the measurement.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    /// The number of samples in each channel.
    pub samples: u64,
    /// The integrated loudness in LUFS, with the gates of ITU-R BS.1770-6.
    pub integrated: Option<f64>,
    /// The loudness range in LU, as in EBU Tech 3342.
    pub loudness_range: Option<f64>,
    /// The largest momentary loudness in LUFS.
    pub largest_momentary: Option<f64>,
    /// The largest short-term loudness in LUFS.
    pub largest_short_term: Option<f64>,
    /// The peak to loudness ratio (PLR) in dB: the largest true peak of all the
    /// channels minus the integrated loudness.
    pub peak_to_loudness: Option<f64>,
    /// The smallest peak to short-term loudness ratio in dB.
    pub smallest_peak_to_short_term: Option<f64>,
    /// The stereo signal.
    pub stereo: Option<Stereo>,
    /// The results for each channel.
    pub channels: Vec<ChannelSummary>,
}

/// The results for one channel from the start of the measurement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelSummary {
    /// The sample peak in dBFS.
    pub sample_peak_db: f64,
    /// The true peak in dBTP.
    pub true_peak_db: f64,
    /// The level in dBFS, as in AES17: a sine tone with its peak at full scale
    /// has 0 dBFS. Thus the value is 3.01 dB more than the level of the mean
    /// square.
    pub rms_db: f64,
    /// The mean of the samples, as a part of full scale.
    pub dc: f64,
    /// How many times three or more samples one after the other are at full
    /// scale.
    pub clips: u64,
    /// The number of samples that were not a number, or were larger than
    /// +120 dBFS. The meter uses 0 for them.
    pub invalid: u64,
}

/// Measures the loudness, the peaks, the levels and the stereo signal.
///
/// The results do not change with the size of the blocks.
#[derive(Clone, Debug)]
pub struct Meter {
    sample_rate: u32,
    instructions: Instructions,
    channels: Vec<ChannelState>,
    stereo: bool,
    /// All the complete steps.
    steps: u64,
    /// The position where the samples in `ChannelState::samples` start.
    position: u64,
    /// The length of the current step in samples.
    length: usize,
    /// The last 3 s, with the number of steps since the last gap.
    history: Vec<History>,
    next: usize,
    continuous: u64,
    momentary_blocks: Blocks,
    short_term_blocks: Blocks,
    largest_momentary: Option<f64>,
    largest_short_term: Option<f64>,
    smallest_peak_to_short_term: Option<f64>,
    falling_peak: f64,
    stereo_sums: StereoSums,
    /// The memory for the filtered samples.
    filtered: Vec<f64>,
    step: Step,
}

#[derive(Clone, Copy, Debug, Default)]
struct History {
    /// The weighted energy of all the channels.
    energy: f64,
    count: u64,
    stereo: StereoSums,
}

#[derive(Clone, Debug)]
struct ChannelState {
    weight: f64,
    /// The samples of the step that is not complete.
    samples: Vec<f64>,
    lowpass: Option<Lowpass>,
    k_weighting: KWeighting,
    true_peak: TruePeak,
    largest_sample: f64,
    largest_true_peak: f64,
    sum: f64,
    energy: f64,
    full_scale_run: u32,
    clips: u64,
    invalid: u64,
}

impl Meter {
    /// Prepares the measurement for a sample rate in Hz, with one or more
    /// channels.
    pub fn new(sample_rate: u32, channels: &[Channel]) -> Result<Self, Error> {
        check_sample_rate(sample_rate)?;
        if channels.is_empty() {
            return Err(Error::NoChannels);
        }
        let rate = f64::from(sample_rate);
        // The result has 48 kHz or a little more, and no audio above 24 kHz.
        let divisor = (sample_rate / 48_000).max(1);
        let lowpass =
            (sample_rate > 48_000).then(|| Lowpass::new(AUDIO_LIMIT / rate, divisor as usize));
        let longest = sample_rate as usize / STEPS_PER_SECOND as usize + 1;
        let channel = |channel: &Channel| ChannelState {
            weight: channel.weight(),
            samples: Vec::with_capacity(longest),
            lowpass: lowpass.clone(),
            k_weighting: KWeighting::new(rate / f64::from(divisor)),
            true_peak: TruePeak::new(sample_rate),
            largest_sample: 0.0,
            largest_true_peak: 0.0,
            sum: 0.0,
            energy: 0.0,
            full_scale_run: 0,
            clips: 0,
            invalid: 0,
        };
        let mut meter = Self {
            sample_rate,
            instructions: Instructions::best(),
            channels: channels.iter().map(channel).collect(),
            stereo: channels.starts_with(&[Channel::Front; 2]),
            steps: 0,
            position: 0,
            length: 0,
            history: vec![History::default(); SHORT_TERM],
            next: 0,
            continuous: 0,
            momentary_blocks: Blocks::new(),
            short_term_blocks: Blocks::new(),
            largest_momentary: None,
            largest_short_term: None,
            smallest_peak_to_short_term: None,
            falling_peak: 0.0,
            stereo_sums: StereoSums::default(),
            filtered: Vec::with_capacity(longest),
            step: Step {
                end: 0,
                momentary: None,
                short_term: None,
                peak_to_short_term: None,
                stereo: None,
                channels: vec![ChannelStep::default(); channels.len()],
            },
        };
        meter.length = meter.next_length();
        for channel in &mut meter.channels {
            channel.true_peak.reserve(longest);
            if let Some(lowpass) = &mut channel.lowpass {
                lowpass.reserve(longest);
            }
        }
        Ok(meter)
    }

    /// Adds samples. `channels` contains the samples of each channel. The meter
    /// calls `on_step` for each complete step of 10 ms.
    ///
    /// # Panics
    ///
    /// If the number of channels is not correct, or if the channels have
    /// different lengths.
    pub fn process(&mut self, channels: &[&[f64]], mut on_step: impl FnMut(&Step)) {
        assert_eq!(channels.len(), self.channels.len(), "incorrect channels");
        let samples = channels[0].len();
        assert!(
            channels.iter().all(|channel| channel.len() == samples),
            "the channels have different lengths"
        );
        let mut start = 0;
        while start < samples {
            let missing = self.length - self.channels[0].samples.len();
            let end = samples.min(start + missing);
            for (state, input) in self.channels.iter_mut().zip(channels) {
                state.add(&input[start..end]);
            }
            start = end;
            if self.channels[0].samples.len() == self.length {
                self.complete_step();
                on_step(&self.step);
            }
        }
    }

    /// Call this after a gap in the signal, before the next samples.
    ///
    /// The momentary and the short-term loudness start again, so that they never
    /// contain samples from before and after the gap. The other results
    /// continue. The meter does not use the samples of a step that is not
    /// complete, but the peaks and the levels include them.
    pub fn restart(&mut self) {
        self.end_signal();
        for channel in &mut self.channels {
            if let Some(lowpass) = &mut channel.lowpass {
                lowpass.restart();
            }
            channel.k_weighting.restart();
            channel.full_scale_run = 0;
        }
        self.continuous = 0;
        self.falling_peak = 0.0;
    }

    /// The results from the start to this moment.
    ///
    /// The loudness contains only complete blocks, as the standards specify.
    /// Before the last call, use [`Meter::restart`], so that the peaks and the
    /// levels contain all the samples.
    ///
    /// For a file, EBU Tech 3342 adds 1.5 s of silence before the result of the
    /// loudness range. Add these samples if you need the same result.
    #[must_use]
    pub fn summary(&self) -> Summary {
        let integrated = self.momentary_blocks.integrated();
        let largest_peak = self.channels.iter().fold(0.0, |peak: f64, channel| {
            peak.max(channel.largest_true_peak)
        });
        Summary {
            samples: self.position,
            integrated,
            loudness_range: self.short_term_blocks.range(),
            largest_momentary: self.largest_momentary,
            largest_short_term: self.largest_short_term,
            peak_to_loudness: integrated
                .map(|loudness| amplitude_decibels(largest_peak) - loudness),
            smallest_peak_to_short_term: self.smallest_peak_to_short_term,
            stereo: self.stereo_sums.mean(),
            channels: self
                .channels
                .iter()
                .map(|channel| channel.summary(self.position))
                .collect(),
        }
    }

    /// The sample rate in Hz.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The length of the step after all the complete steps. At 11 025 Hz, the
    /// steps have 110 or 111 samples.
    fn next_length(&self) -> usize {
        let rate = u64::from(self.sample_rate);
        let start = |step: u64| step * rate / STEPS_PER_SECOND;
        (start(self.steps + 1) - start(self.steps)) as usize
    }

    fn complete_step(&mut self) {
        let mut entry = History::default();
        for (channel, step) in self.channels.iter_mut().zip(&mut self.step.channels) {
            *step = channel.measure(self.instructions);
            let samples = match &mut channel.lowpass {
                Some(lowpass) => {
                    self.filtered.clear();
                    lowpass.process(&channel.samples, &mut self.filtered);
                    &self.filtered
                }
                None => &channel.samples,
            };
            // All the channels have the same number of samples here.
            entry.count = samples.len() as u64;
            if channel.weight > 0.0 {
                entry.energy += channel.weight * channel.k_weighting.energy(samples);
            }
        }
        if self.stereo {
            let [left, right] = [0, 1].map(|n| self.channels[n].samples.as_slice());
            entry.stereo = StereoSums::of(self.instructions, left, right);
            self.stereo_sums.add(&entry.stereo);
        }
        self.history[self.next] = entry;
        self.next = (self.next + 1) % SHORT_TERM;
        self.position += self.length as u64;
        self.steps += 1;
        self.continuous += 1;
        self.length = self.next_length();
        self.channels
            .iter_mut()
            .for_each(|channel| channel.samples.clear());
        self.calculate_step();
    }

    fn calculate_step(&mut self) {
        let momentary = self.power(MOMENTARY);
        let short_term = self.power(SHORT_TERM);
        // The blocks for the gates start at the start of the signal, and their
        // distance is 100 ms.
        if self.continuous.is_multiple_of(BLOCK_DISTANCE) {
            if let Some(power) = momentary {
                self.momentary_blocks.add(power);
            }
            if let Some(power) = short_term {
                self.short_term_blocks.add(power);
            }
        }
        let fall = 10_f64.powf(-PEAK_FALL / 20.0 / STEPS_PER_SECOND as f64);
        self.falling_peak = self
            .step
            .channels
            .iter()
            .fold(self.falling_peak * fall, |peak, x| peak.max(x.sample_peak));

        let step = &mut self.step;
        step.end = self.position;
        step.momentary = momentary.map(lufs);
        step.short_term = short_term.map(lufs);
        step.peak_to_short_term = step
            .short_term
            .filter(|&loudness| loudness > -70.0)
            .map(|loudness| (amplitude_decibels(self.falling_peak) - loudness).max(0.0));
        self.step.stereo = self.stereo_now();
        larger(&mut self.largest_momentary, self.step.momentary);
        larger(&mut self.largest_short_term, self.step.short_term);
        if let Some(ratio) = self.step.peak_to_short_term {
            let smallest = self.smallest_peak_to_short_term.get_or_insert(ratio);
            *smallest = smallest.min(ratio);
        }
    }

    /// The last steps, if there are sufficient steps after the last gap.
    fn last(&self, steps: usize) -> Option<impl Iterator<Item = &History>> {
        let start = self.next + SHORT_TERM - steps;
        (self.continuous >= steps as u64)
            .then(|| (start..start + steps).map(|n| &self.history[n % SHORT_TERM]))
    }

    /// The mean weighted power of the last steps. A new sum for each step is
    /// fast, and its rounding errors do not add up.
    fn power(&self, steps: usize) -> Option<f64> {
        let (energy, count) = self.last(steps)?.fold((0.0, 0), |(energy, count), entry| {
            (energy + entry.energy, count + entry.count)
        });
        Some(energy / count as f64)
    }

    fn stereo_now(&self) -> Option<Stereo> {
        let mut sums = StereoSums::default();
        self.last(MOMENTARY)?
            .for_each(|entry| sums.add(&entry.stereo));
        sums.mean()
    }

    /// Adds the rest of the samples to the peaks and the levels.
    fn end_signal(&mut self) {
        if self.stereo {
            let [left, right] = [0, 1].map(|n| self.channels[n].samples.as_slice());
            self.stereo_sums
                .add(&StereoSums::of(self.instructions, left, right));
        }
        self.position += self.channels[0].samples.len() as u64;
        for channel in &mut self.channels {
            channel.measure(self.instructions);
            channel.samples.clear();
            channel.true_peak.restart();
        }
    }
}

fn larger(largest: &mut Option<f64>, value: Option<f64>) {
    // `None` is less than each value.
    if value > *largest {
        *largest = value;
    }
}

impl ChannelState {
    fn add(&mut self, input: &[f64]) {
        let start = self.samples.len();
        self.samples.extend_from_slice(input);
        for sample in &mut self.samples[start..] {
            if valid(*sample).is_none() {
                *sample = 0.0;
                self.invalid += 1;
            }
        }
    }

    fn measure(&mut self, instructions: Instructions) -> ChannelStep {
        if self.samples.is_empty() {
            return ChannelStep::default();
        }
        let (sum, sample_peak) = sum_and_peak(instructions, &self.samples);
        let energy = dot(instructions, &self.samples, &self.samples);
        let true_peak = self.true_peak.process(&self.samples).max(sample_peak);
        self.sum += sum;
        self.energy += energy;
        self.largest_sample = self.largest_sample.max(sample_peak);
        self.largest_true_peak = self.largest_true_peak.max(true_peak);
        if sample_peak >= FULL_SCALE {
            self.count_clips();
        } else {
            self.full_scale_run = 0;
        }
        ChannelStep {
            sample_peak,
            true_peak,
            power: energy / self.samples.len() as f64,
        }
    }

    fn count_clips(&mut self) {
        for sample in &self.samples {
            if sample.abs() >= FULL_SCALE {
                self.full_scale_run = self.full_scale_run.saturating_add(1);
                if self.full_scale_run == CLIP_LENGTH {
                    self.clips += 1;
                }
            } else {
                self.full_scale_run = 0;
            }
        }
    }

    fn summary(&self, samples: u64) -> ChannelSummary {
        // Without samples, the sums are 0.
        let count = samples.max(1) as f64;
        ChannelSummary {
            sample_peak_db: amplitude_decibels(self.largest_sample),
            true_peak_db: amplitude_decibels(self.largest_true_peak),
            rms_db: decibels(2.0 * self.energy / count),
            dc: self.sum / count,
            clips: self.clips,
            invalid: self.invalid,
        }
    }
}
