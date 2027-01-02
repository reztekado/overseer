// SPDX-License-Identifier: AGPL-3.0-only

//! Carrier frequency, peak deviation, MPX power and pilot of a station.
//!
//! The methods are those of Recommendation ITU-R SM.1268-5, Annex 2. This module
//! gives the values and does not compare them with limits.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use overseer_cpu::{Instructions, Kernel};
use overseer_dsp::sums::dot;

use crate::peak::{Curve, MARGIN};
use crate::pilot::{Detector, Pilot, pilot};

/// The signal is divided into sections of this length: 10 ms for 480 kS/s.
const SECTION: usize = 4800;

/// The sections in one second.
const SECOND: usize = 100;

/// The sections for one value of the MPX power, 0.1 s.
const POWER_STEP: usize = 10;

/// The number of values in 60 s.
const MINUTE: usize = 60 * SECOND / POWER_STEP;

/// In one minute, more peaks than this are frequent. This is the rule of Anatel.
const RARE_PEAKS: usize = 15;

/// A sine with this peak deviation has the MPX power 0 dBr.
const REFERENCE_HZ: f64 = 19e3;

/// The width of one class of the distribution in Hz.
const CLASS_HZ: f64 = 1000.0;

/// The number of classes. The last one also contains all the higher values.
const CLASSES: usize = 151;

/// The largest error of [`Meter::carrier_hz`] in the tests, in Hz, without the
/// error of the receiver clock: 2.4 Hz from a tone of 20 Hz with the deviation
/// 75 kHz, and 1 Hz from the receiver noise. The sum is rounded up.
pub const CARRIER_UNCERTAINTY_HZ: f64 = 4.0;

/// The largest error of [`Pilot::frequency_hz`] in the tests, in Hz, without
/// the error of the receiver clock.
pub const PILOT_UNCERTAINTY_HZ: f64 = 0.005;

/// Measures the MPX signal of the [tuner](crate::tuner). The sample rate must be
/// approximately 480 kS/s.
///
/// The results start after one second, because the deviation needs the
/// frequency of the carrier.
#[derive(Clone, Debug)]
pub struct Meter {
    sample_rate: f64,
    /// The samples of a section, with the margins for the curve.
    samples: Vec<f64>,
    curve: Curve,
    detector: Detector,
    instructions: Instructions,
    /// The cosine and the sine of the Hann window in the first section. The
    /// window has a length of one second.
    window: [Vec<f64>; 2],
    /// The weights of the sections in one second. The sum is 1.
    weights: Vec<f64>,
    /// The last second.
    sections: VecDeque<Section>,
    peaks: VecDeque<Peaks>,
    /// The mean squares of the deviation for the next value of the power.
    squares: Vec<f64>,
    powers: VecDeque<f64>,
    largest_power: Option<f64>,
    /// The largest deviation in each section of the last 60 s.
    minute: VecDeque<f64>,
    frequent_peak: Option<f64>,
    largest_frequent_peak: Option<f64>,
    statistics: Statistics,
}

/// The values of a section that do not need the carrier frequency.
#[derive(Clone, Copy, Debug)]
struct Section {
    mean: f64,
    /// The means of the products with `window`.
    window: [f64; 2],
    pilot: [f64; 2],
}

/// The peak deviations in Hz. The two values are positive.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peaks {
    /// The largest deviation above the carrier frequency.
    pub positive_hz: f64,
    /// The largest deviation below the carrier frequency.
    pub negative_hz: f64,
}

impl Peaks {
    /// The larger one of the two values.
    #[must_use]
    pub fn largest_hz(self) -> f64 {
        self.positive_hz.max(self.negative_hz)
    }

    fn join(self, other: Self) -> Self {
        Self {
            positive_hz: self.positive_hz.max(other.positive_hz),
            negative_hz: self.negative_hz.max(other.negative_hz),
        }
    }
}

/// The distribution of the deviation since the start or the last reset.
#[derive(Clone, Debug)]
pub struct Statistics {
    samples: u64,
    /// The number of samples for each 1 kHz of deviation.
    classes: [u64; CLASSES],
    /// The largest deviations, also between the samples.
    pub peaks: Peaks,
}

impl Statistics {
    fn new() -> Self {
        Self {
            samples: 0,
            classes: [0; CLASSES],
            peaks: Peaks::default(),
        }
    }

    /// The number of samples. Recommendation ITU-R SM.1268-5 asks for 15
    /// minutes or more.
    #[must_use]
    pub fn samples(&self) -> u64 {
        self.samples
    }

    /// The part of the samples with this deviation or more, from 0 to 1. The
    /// limit is in kHz and can be 0 to 150.
    ///
    /// # Panics
    ///
    /// If the limit is larger than 150.
    #[must_use]
    pub fn part_above(&self, limit_khz: usize) -> f64 {
        let above: u64 = self.classes[limit_khz..].iter().sum();
        above as f64 / self.samples.max(1) as f64
    }
}

impl Meter {
    /// Makes the meter. `sample_rate` is that of the tuner, in Hz.
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let weight = |n: usize| (PI * (n as f64 + 0.5) / SECOND as f64).sin().powi(2);
        let sum: f64 = (0..SECOND).map(weight).sum();
        Self {
            sample_rate,
            samples: Vec::with_capacity(SECTION + 2 * MARGIN),
            curve: Curve::new(),
            detector: Detector::new(SECTION),
            instructions: Instructions::best(),
            window: [f64::cos, f64::sin].map(|function| {
                (0..SECTION)
                    .map(|n| TAU * (n as f64 + 0.5) / (SECTION * SECOND) as f64)
                    .map(function)
                    .collect()
            }),
            weights: (0..SECOND).map(|n| weight(n) / sum).collect(),
            sections: VecDeque::with_capacity(SECOND + 1),
            peaks: VecDeque::with_capacity(SECOND + 1),
            squares: Vec::with_capacity(POWER_STEP),
            powers: VecDeque::with_capacity(MINUTE + 1),
            largest_power: None,
            minute: VecDeque::with_capacity(60 * SECOND),
            frequent_peak: None,
            largest_frequent_peak: None,
            statistics: Statistics::new(),
        }
    }

    /// Discards the stored signal, but not the statistics and the largest
    /// values. Call this before the first block after a gap.
    pub fn restart(&mut self) {
        self.samples.clear();
        self.sections.clear();
        self.peaks.clear();
        self.clear_minute();
    }

    /// Starts the statistics and the largest values again.
    pub fn reset(&mut self) {
        self.statistics = Statistics::new();
        self.largest_power = None;
        self.largest_frequent_peak = None;
        // The next values must not contain the time before the reset.
        self.clear_minute();
    }

    fn clear_minute(&mut self) {
        self.squares.clear();
        self.powers.clear();
        self.minute.clear();
        self.frequent_peak = None;
    }

    /// Adds the output of the tuner, in Hz.
    pub fn process(&mut self, mut mpx: &[f64]) {
        const FULL: usize = SECTION + 2 * MARGIN;
        while !mpx.is_empty() {
            let count = (FULL - self.samples.len()).min(mpx.len());
            self.samples.extend_from_slice(&mpx[..count]);
            mpx = &mpx[count..];
            if self.samples.len() == FULL {
                self.section();
                self.samples.copy_within(SECTION.., 0);
                self.samples.truncate(2 * MARGIN);
            }
        }
    }

    fn section(&mut self) {
        let samples = &self.samples[MARGIN..][..SECTION];
        let values = self.instructions.run(Values(samples));
        let mean = values.sum / SECTION as f64;
        push(
            &mut self.sections,
            SECOND,
            Section {
                mean,
                window: [0, 1]
                    .map(|n| dot(self.instructions, samples, &self.window[n]) / SECTION as f64),
                pilot: self.detector.section(samples),
            },
        );
        let Some(carrier) = self.carrier_hz() else {
            return;
        };
        let peak = |sign, best| self.curve.peak(&self.samples, carrier, sign, best);
        let peaks = Peaks {
            positive_hz: peak(1.0, (values.highest - carrier).max(0.0)),
            negative_hz: peak(-1.0, (carrier - values.lowest).max(0.0)),
        };
        push(&mut self.peaks, SECOND, peaks);
        push(&mut self.minute, 60 * SECOND, peaks.largest_hz());

        let statistics = &mut self.statistics;
        statistics.peaks = statistics.peaks.join(peaks);
        statistics.samples += SECTION as u64;
        for hz in samples {
            let class = ((hz - carrier).abs() * (1.0 / CLASS_HZ)) as usize;
            statistics.classes[class.min(CLASSES - 1)] += 1;
        }

        // The mean of (x - carrier)^2
        let square = values.squares / SECTION as f64 - carrier * (2.0 * mean - carrier);
        self.squares.push(square);
        if self.squares.len() == POWER_STEP {
            let power = self.squares.iter().sum::<f64>() / POWER_STEP as f64;
            self.squares.clear();
            push(&mut self.powers, MINUTE, power);
            if let Some(power) = self.power_dbr() {
                self.largest_power = Some(self.largest_power.map_or(power, |x| x.max(power)));
            }
            if self.minute.len() == 60 * SECOND {
                let mut peaks: Vec<f64> = self.minute.iter().copied().collect();
                let (_, peak, _) = peaks.select_nth_unstable_by(RARE_PEAKS, |a, b| b.total_cmp(a));
                let largest = self.largest_frequent_peak.map_or(*peak, |x| x.max(*peak));
                self.frequent_peak = Some(*peak);
                self.largest_frequent_peak = Some(largest);
            }
        }
    }

    /// The mean frequency of the carrier in the last second, in Hz. The
    /// frequency zero is that of the tuner.
    #[must_use]
    pub fn carrier_hz(&self) -> Option<f64> {
        // The Hann window removes the bass. It is 1 - cos(a + b), where `a` is the
        // angle at the start of the section, and `b` is the angle in it.
        (self.sections.len() == SECOND).then(|| {
            let parts = self.sections.iter().enumerate().map(|(n, section)| {
                let (sin, cos) = (TAU * n as f64 / SECOND as f64).sin_cos();
                let [b_cos, b_sin] = section.window;
                section.mean - (cos * b_cos - sin * b_sin)
            });
            parts.sum::<f64>() / SECOND as f64
        })
    }

    /// The pilot in the last second.
    #[must_use]
    pub fn pilot(&self) -> Option<Pilot> {
        (self.sections.len() == SECOND).then(|| {
            let vectors: Vec<_> = self.sections.iter().map(|section| section.pilot).collect();
            pilot(&vectors, &self.weights, self.sample_rate, SECTION)
        })
    }

    /// The largest deviations in the last second, also between the samples.
    #[must_use]
    pub fn peaks(&self) -> Option<Peaks> {
        (self.peaks.len() == SECOND).then(|| {
            self.peaks
                .iter()
                .copied()
                .fold(Peaks::default(), Peaks::join)
        })
    }

    /// The MPX power of the last 60 s in dBr. 0 dBr is the power of a sine with
    /// a peak deviation of 19 kHz. The value changes each 0.1 s.
    #[must_use]
    pub fn power_dbr(&self) -> Option<f64> {
        (self.powers.len() == MINUTE).then(|| self.mean_power(MINUTE))
    }

    /// The MPX power of the last second in dBr. Use it only as information,
    /// because the limits apply to 60 s.
    #[must_use]
    pub fn short_power_dbr(&self) -> Option<f64> {
        const VALUES: usize = SECOND / POWER_STEP;
        (self.powers.len() >= VALUES).then(|| self.mean_power(VALUES))
    }

    /// The largest value of [`power_dbr`](Self::power_dbr) since the start or
    /// the last reset.
    #[must_use]
    pub fn largest_power_dbr(&self) -> Option<f64> {
        self.largest_power
    }

    /// The deviation in Hz that more than 15 peaks reached in the last 60 s. The
    /// value changes each 0.1 s.
    ///
    /// The meter counts not more than one peak in 10 ms. Thus the 15 largest
    /// peaks have no effect.
    #[must_use]
    pub fn frequent_peak_hz(&self) -> Option<f64> {
        self.frequent_peak
    }

    /// The largest value of [`frequent_peak_hz`](Self::frequent_peak_hz) since
    /// the start or the last reset.
    #[must_use]
    pub fn largest_frequent_peak_hz(&self) -> Option<f64> {
        self.largest_frequent_peak
    }

    /// The distribution of the deviation.
    #[must_use]
    pub fn statistics(&self) -> &Statistics {
        &self.statistics
    }

    fn mean_power(&self, values: usize) -> f64 {
        let sum: f64 = self.powers.iter().rev().take(values).sum();
        10.0 * (2.0 * sum / values as f64 / REFERENCE_HZ.powi(2)).log10()
    }
}

/// Adds a value, and removes the oldest one if there are more than `length`.
fn push<T>(values: &mut VecDeque<T>, length: usize, value: T) {
    if values.len() == length {
        values.pop_front();
    }
    values.push_back(value);
}

/// The sums and the limits of a section.
struct Values<'a>(&'a [f64]);

struct Result {
    highest: f64,
    lowest: f64,
    sum: f64,
    squares: f64,
}

impl Kernel for Values<'_> {
    type Output = Result;

    #[inline(always)]
    fn run(self) -> Result {
        const LANES: usize = 16;
        let (groups, rest) = self.0.as_chunks::<LANES>();
        debug_assert!(rest.is_empty());
        let mut highest = [f64::NEG_INFINITY; LANES];
        let mut lowest = [f64::INFINITY; LANES];
        let (mut sums, mut squares) = ([0.0; LANES], [0.0; LANES]);
        for group in groups {
            for lane in 0..LANES {
                let x = group[lane];
                highest[lane] = if x > highest[lane] { x } else { highest[lane] };
                lowest[lane] = if x < lowest[lane] { x } else { lowest[lane] };
                sums[lane] += x;
                squares[lane] += x * x;
            }
        }
        Result {
            highest: highest.into_iter().fold(f64::NEG_INFINITY, f64::max),
            lowest: lowest.into_iter().fold(f64::INFINITY, f64::min),
            sum: sums.iter().sum(),
            squares: squares.iter().sum(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Meter, SECTION};
    use overseer_cpu::Instructions;
    use std::f64::consts::TAU;

    const RATE: f64 = 480e3;

    /// A signal with tones: frequency, peak deviation and phase in turns.
    fn signal(seconds: f64, offset: f64, tones: &[(f64, f64, f64)]) -> Vec<f64> {
        (0..(seconds * RATE) as usize)
            .map(|n| {
                tones.iter().fold(offset, |sum, (f, deviation, phase)| {
                    sum + deviation * (TAU * ((f / RATE * n as f64).fract() + phase)).cos()
                })
            })
            .collect()
    }

    fn measure(mpx: &[f64]) -> Meter {
        let mut meter = Meter::new(RATE);
        meter.process(mpx);
        meter
    }

    #[test]
    fn the_bass_does_not_change_the_carrier() {
        for frequency in [20.3, 30.0, 47.7, 101.3, 1000.0] {
            let meter = measure(&signal(1.1, 321.0, &[(frequency, 75e3, 0.2)]));
            let error = meter.carrier_hz().unwrap() - 321.0;
            // The Hann window leaves not more than 2.4 Hz of these tones.
            assert!(error.abs() < 2.4, "{frequency} Hz: {error}");
        }
    }

    #[test]
    fn finds_the_peaks_in_the_two_directions() {
        // The second harmonic makes the positive peak larger than the negative one.
        let tones = [(9500.0, 40e3, 0.0), (19_000.0, 10e3, 0.0)];
        let meter = measure(&signal(2.1, -700.0, &tones));
        let peaks = meter.peaks().unwrap();
        assert!((peaks.positive_hz - 50e3).abs() < 1.0, "{peaks:?}");
        // At 120 degrees and more, cos(x) + cos(2 x) / 4 has its minimum -3/4.
        assert!((peaks.negative_hz - 30e3).abs() < 1.0, "{peaks:?}");
        assert_eq!(peaks.largest_hz(), peaks.positive_hz);
    }

    #[test]
    fn the_pilot_is_correct_with_audio_and_a_frequency_error() {
        for error in [-2.0, -0.13, 0.0, 2.0] {
            let tones = [
                (14_987.0, 20e3, 0.1),
                (19_000.0 + error, 6750.0, 0.3),
                (23_041.0, 20e3, 0.0),
            ];
            let pilot = measure(&signal(1.1, 50.0, &tones)).pilot().unwrap();
            assert!((pilot.deviation_hz - 6750.0).abs() < 1.0, "{pilot:?}");
            let frequency = pilot.frequency_hz.unwrap();
            assert!((frequency - 19e3 - error).abs() < 0.001, "{pilot:?}");
        }
        let pilot = measure(&signal(1.1, 0.0, &[(14_987.0, 50e3, 0.0)])).pilot();
        let pilot = pilot.unwrap();
        assert!(pilot.deviation_hz < 5.0, "{pilot:?}");
        assert_eq!(pilot.frequency_hz, None);
    }

    #[test]
    fn the_power_uses_60_seconds() {
        let loud = signal(1.0, 200.0, &[(1000.0, 19e3, 0.0)]);
        let mut meter = Meter::new(RATE);
        // The first second only gives the carrier.
        for second in 0..61 {
            assert_eq!(meter.power_dbr(), None, "{second}");
            meter.process(&loud);
        }
        meter.process(&loud);
        assert!(meter.power_dbr().unwrap().abs() < 1e-3);
        // 30 s with one half of the deviation: the mean power is 5/8.
        let low = signal(1.0, 200.0, &[(1000.0, 9.5e3, 0.0)]);
        for _ in 0..30 {
            meter.process(&low);
        }
        let expected = 10.0 * 0.625_f64.log10();
        assert!((meter.power_dbr().unwrap() - expected).abs() < 0.02);
        assert!((meter.short_power_dbr().unwrap() + 6.0206).abs() < 1e-3);
        assert!(meter.largest_power_dbr().unwrap().abs() < 1e-3);
        meter.reset();
        assert_eq!(meter.power_dbr(), None);
        assert_eq!(meter.largest_power_dbr(), None);
    }

    #[test]
    fn rare_peaks_are_not_frequent() {
        let quiet = signal(1.0, 0.0, &[(1000.0, 40e3, 0.0)]);
        // One period of 1 kHz has higher peaks. It starts and stops at a zero.
        let mut loud = quiet.clone();
        for x in &mut loud[2520..3000] {
            *x *= 2.0;
        }
        // The first second only gives the carrier.
        for (count, expected) in [(15, 40e3), (16, 80e3)] {
            let mut meter = Meter::new(RATE);
            for second in 0..61 {
                assert_eq!(meter.frequent_peak_hz(), None, "{second}");
                let is_loud = (10..10 + count).contains(&second);
                meter.process(if is_loud { &loud } else { &quiet });
            }
            meter.process(&quiet);
            let peak = meter.frequent_peak_hz().unwrap();
            assert!((peak - expected).abs() < 1.0, "{count}: {peak}");
            // The peaks are now older than 60 s.
            for _ in 0..30 {
                meter.process(&quiet);
            }
            assert!((meter.frequent_peak_hz().unwrap() - 40e3).abs() < 1.0);
            let largest = meter.largest_frequent_peak_hz().unwrap();
            assert!((largest - expected).abs() < 1.0, "{count}: {largest}");
            meter.restart();
            assert_eq!(meter.frequent_peak_hz(), None);
            assert_eq!(meter.largest_frequent_peak_hz(), Some(largest));
            meter.reset();
            assert_eq!(meter.largest_frequent_peak_hz(), None);
        }
    }

    #[test]
    fn the_distribution_is_that_of_a_sine() {
        let meter = measure(&signal(3.0, 100.0, &[(997.0, 80e3, 0.0)]));
        let statistics = meter.statistics();
        for limit in [0, 10, 40, 75, 77, 79] {
            let part = limit as f64 / 80.0;
            let expected = 1.0 - part.asin() / (TAU / 4.0);
            let result = statistics.part_above(limit);
            assert!((result - expected).abs() < 1e-3, "{limit}: {result}");
        }
        assert_eq!(statistics.part_above(81), 0.0);
        assert!((statistics.peaks.largest_hz() - 80e3).abs() < 1.0);
    }

    #[test]
    fn a_gap_keeps_the_statistics() {
        let mpx = signal(1.5, 0.0, &[(1000.0, 30e3, 0.0)]);
        let mut meter = measure(&mpx);
        let samples = meter.statistics().samples();
        assert!(samples > 0);
        meter.restart();
        assert_eq!((meter.carrier_hz(), meter.peaks()), (None, None));
        meter.process(&mpx);
        assert_eq!(meter.statistics().samples(), 2 * samples);
        // A step in a gap would have a much higher peak.
        assert!((meter.statistics().peaks.largest_hz() - 30e3).abs() < 1.0);
    }

    #[test]
    fn block_sizes_and_instructions_do_not_change_a_bit() {
        let mpx = signal(2.2, 10.0, &[(1013.0, 40e3, 0.0), (19e3, 7e3, 0.3)]);
        let values = |meter: &Meter| {
            let statistics = (meter.statistics().peaks, meter.statistics().samples());
            let pilot = meter.pilot();
            (
                meter.carrier_hz(),
                meter.peaks(),
                pilot,
                meter.short_power_dbr(),
                statistics,
            )
        };
        let expected = values(&measure(&mpx));
        for instructions in Instructions::available() {
            for size in [997, SECTION, 100_000] {
                let mut meter = Meter::new(RATE);
                meter.instructions = instructions;
                for block in mpx.chunks(size) {
                    meter.process(block);
                }
                assert_eq!(values(&meter), expected, "{instructions:?} {size}");
            }
        }
    }
}
