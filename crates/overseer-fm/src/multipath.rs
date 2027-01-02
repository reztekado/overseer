// SPDX-License-Identifier: AGPL-3.0-only

//! Multipath reception: the effect of reflected waves on the level of a station.
//!
//! An FM transmitter has a constant amplitude. A reflected wave adds to the
//! direct wave or decreases it, and this changes with the frequency. Thus the
//! amplitude changes when the modulation moves the frequency. Noise and other
//! stations also change the amplitude.
//!
//! The methods are those of Recommendation ITU-R SM.1268-5, Annex 2, § 1.1, § 2.2
//! and § 3.1. This module gives the values and does not compare them with limits.
//!
//! The recommendation asks for 1 MS/s or more. The samples of the station have a
//! rate of 480 kS/s, but the filter of the [tuner](crate::tuner) keeps nothing
//! above 240 kHz. Thus they contain the full signal, and this module calculates
//! the samples between them for three times the rate.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

use overseer_cpu::{Instructions, Kernel};
use overseer_dsp::sums::dot;
use overseer_dsp::window::kaiser;

use crate::demodulator::{TERMS, angle, arctangent_terms};

/// The sample rate is multiplied by this number: 1.44 MS/s for 480 kS/s.
const FACTOR: usize = 3;

/// The number of samples that make one new sample between them.
const LENGTH: usize = 24;

/// The shape of the Kaiser window of the new samples, for approximately 60 dB.
const KAISER: f64 = 5.7;

/// The number of samples that one step calculates.
const STEP: usize = 960;

/// The number of original samples that one step of the loop uses.
const GROUP: usize = 32;

/// The time for one value of the AM depth: 0.1 s for 480 kS/s. It contains at
/// least two periods of all the audio frequencies.
const SECTION: usize = 48_000;

/// The sections in one second.
const SECOND: usize = 10;

/// The recommendation asks for the mean of 10 s or more.
pub const SECONDS: usize = 10;

/// The width of one class of the frequency in Hz.
const CLASS_HZ: f64 = 1000.0;

/// The classes are between this frequency and its opposite. This is 75 kHz, the
/// largest distance of the station in the tuner, and a margin.
const LIMIT_HZ: f64 = 100e3;

const CLASSES: usize = (2.0 * LIMIT_HZ / CLASS_HZ) as usize;

/// A small number plus this one is a whole number, and its last bits contain the
/// number. On processors without AVX-512, this is faster than a conversion.
const ROUND: f64 = (3_u64 << 51) as f64;

/// The curve contains the frequencies up to this distance from the carrier. The
/// recommendation asks for a width of 150 kHz.
const RANGE_HZ: f64 = 75e3;

/// The curve does not use a class with fewer samples in one second, because the
/// noise has too much effect. This is 0.5 ms.
const FEWEST: u32 = 720;

/// The gradient is that of a line through this number of classes. A reflection
/// with a delay of 10 µs then has an error of approximately 1 %.
const LINE: usize = 10;

/// The classes up to this distance from the carrier give the level of the carrier.
const CENTRE_HZ: f64 = 2500.0;

/// The length of the filter for the noise.
const NOISE_LENGTH: usize = 128;

/// The noise filter calculates one result for this number of samples.
const NOISE_STEP: usize = 32;

/// The frequencies of the amplitude that contain only noise, as parts of the sample
/// rate: 165 to 200 kHz for 480 kS/s.
const NOISE_BAND: [f64; 2] = [165.0 / 480.0, 200.0 / 480.0];

/// The largest values of normal noise in one section, in units of its rms value.
/// The mean value is 4.3 to 4.45 in the tests.
const NOISE_PEAK: f64 = 4.5;

/// Measures the multipath reception of one station.
///
/// The results start after one second. They are mean values of the last 10 s.
#[derive(Clone, Debug)]
pub struct Meter {
    hz_per_radian: f64,
    filter: [f64; LENGTH],
    noise_filter: Vec<f64>,
    /// The sum of the squares of the noise filter.
    noise_gain: f64,
    arctangent: [f64; TERMS],
    instructions: Instructions,
    /// I and Q of the samples for the next step.
    input: [Vec<f64>; 2],
    points: Vec<Points>,
    /// The amplitudes of the original samples in a section.
    section: Vec<f64>,
    totals: Totals,
    classes: Classes,
    /// The complete sections of this second.
    depths: Vec<Depth>,
    seconds: VecDeque<Second>,
}

/// The results. They are mean values of the last 10 s, or of a shorter time at the
/// start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Multipath {
    /// The time in seconds, not more than [`SECONDS`].
    pub seconds: usize,
    /// The AM depth in percent: one half of the difference between the largest and
    /// the smallest amplitude, compared with the mean amplitude. It contains the
    /// noise.
    pub am_depth: f64,
    /// The largest part of `am_depth` that noise can cause, in percent. Without
    /// noise, the AM depth is between `am_depth - noise` and `am_depth`.
    pub noise: f64,
    /// The level for each frequency, if there was sufficient modulation.
    pub curve: Option<Curve>,
}

/// The values of the curve that shows the level for each frequency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    /// The channel response in percent: one half of the difference between the
    /// highest and the lowest level, compared with the level at the carrier.
    pub response: f64,
    /// The largest slope of the curve in percent for each kHz, without the sign.
    pub gradient: f64,
    /// The lowest and the highest frequency that the modulation reached for a
    /// sufficient time, in Hz from the carrier. Each one occurred in one of the
    /// seconds.
    pub range_hz: [f64; 2],
}

#[derive(Clone, Copy, Debug)]
struct Depth {
    am_depth: f64,
    noise: f64,
}

#[derive(Clone, Copy, Debug)]
struct Second {
    /// The mean values of the sections.
    depth: Depth,
    /// `None` if the modulation was too low.
    curve: Option<Curve>,
}

impl Depth {
    fn mean(values: impl ExactSizeIterator<Item = Self>) -> Self {
        let count = values.len() as f64;
        let (am_depth, noise) = values.fold((0.0, 0.0), |(am_depth, noise), x| {
            (am_depth + x.am_depth, noise + x.noise)
        });
        Self {
            am_depth: am_depth / count,
            noise: noise / count,
        }
    }
}

/// Pairs of neighbours at the high rate. Their sequence is not that of the time,
/// because it has no effect on the results.
#[derive(Clone, Copy, Debug)]
struct Points {
    /// The class of the frequency between the two samples, or `CLASSES`.
    classes: [u32; GROUP],
    /// The sum of the two amplitudes.
    sums: [f64; GROUP],
}

impl Points {
    const EMPTY: Self = Self {
        classes: [0; GROUP],
        sums: [0.0; GROUP],
    };
}

/// The values of all the samples in one section.
#[derive(Clone, Copy, Debug)]
struct Totals {
    lowest: f64,
    highest: f64,
    amplitude: f64,
    /// The sum of the frequencies in Hz.
    frequency: f64,
}

impl Totals {
    const EMPTY: Self = Self {
        lowest: f64::INFINITY,
        highest: 0.0,
        amplitude: 0.0,
        frequency: 0.0,
    };
}

/// The number of pairs and the sum of their amplitudes for each frequency. The
/// last class is for all the frequencies above and below the limits.
#[derive(Clone, Debug)]
struct Classes {
    counts: [u32; CLASSES + 1],
    sums: [f64; CLASSES + 1],
    /// The sum of all the frequencies in Hz.
    frequency: f64,
}

impl Classes {
    const EMPTY: Self = Self {
        counts: [0; CLASSES + 1],
        sums: [0.0; CLASSES + 1],
        frequency: 0.0,
    };

    fn add(&mut self, points: &[Points]) {
        for points in points {
            for (&class, sum) in points.classes.iter().zip(points.sums) {
                self.counts[class as usize] += 1;
                self.sums[class as usize] += sum;
            }
        }
    }

    /// The curve of one second, or `None` if there are not sufficient frequencies.
    fn curve(&self) -> Option<Curve> {
        let carrier = self.frequency / (FACTOR * SECTION * SECOND) as f64;
        let hz = |class: usize| (class as f64 + 0.5) * CLASS_HZ - LIMIT_HZ - carrier;
        let levels: [Option<f64>; CLASSES] = std::array::from_fn(|class| {
            (self.counts[class] >= FEWEST && hz(class).abs() <= RANGE_HZ)
                .then(|| self.sums[class] / (2.0 * f64::from(self.counts[class])))
        });
        let used = || (0..CLASSES).filter_map(|class| Some((hz(class), levels[class]?)));
        let mean = |values: &mut dyn Iterator<Item = f64>| {
            let (sum, count) = values.fold((0.0, 0.0), |(sum, count), x| (sum + x, count + 1.0));
            (count > 0.0).then_some(sum / count)
        };
        let mut centre = used()
            .filter(|(hz, _)| hz.abs() <= CENTRE_HZ)
            .map(|(_, level)| level);
        let centre = mean(&mut centre)?;
        let reference = mean(&mut used().map(|(_, level)| level))?;
        let highest = used().map(|(_, level)| level).fold(0.0, f64::max);
        let lowest = used().map(|(_, level)| level).fold(f64::INFINITY, f64::min);

        let middle = (LINE - 1) as f64 / 2.0;
        let squares: f64 = (0..LINE).map(|n| (n as f64 - middle).powi(2)).sum();
        let slopes = levels.array_windows::<LINE>().filter_map(|levels| {
            let mut sum = 0.0;
            for (n, level) in levels.iter().enumerate() {
                sum += (n as f64 - middle) * (*level)?;
            }
            Some((sum / squares).abs())
        });
        let slope = slopes.reduce(f64::max)?;
        Some(Curve {
            response: 100.0 * (highest - lowest) / (2.0 * centre),
            gradient: 100.0 * slope / reference / (CLASS_HZ / 1e3),
            range_hz: [used().next()?.0, used().next_back()?.0],
        })
    }
}

impl Meter {
    /// Makes the meter. `sample_rate` is that of the tuner, in Hz. It must be
    /// approximately 480 kS/s.
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let noise_filter = noise_filter();
        Self {
            hz_per_radian: sample_rate * FACTOR as f64 / TAU,
            filter: third(),
            noise_gain: noise_filter.iter().map(|x| x * x).sum(),
            noise_filter,
            arctangent: arctangent_terms(),
            instructions: Instructions::best(),
            input: [0, 1].map(|_| Vec::with_capacity(LENGTH - 1 + STEP)),
            points: vec![Points::EMPTY; FACTOR * STEP / GROUP],
            section: Vec::with_capacity(SECTION),
            totals: Totals::EMPTY,
            classes: Classes::EMPTY,
            depths: Vec::with_capacity(SECOND),
            seconds: VecDeque::with_capacity(SECONDS),
        }
    }

    /// Discards the second that is not complete. Call this before the first block
    /// after a gap. The complete seconds before the gap stay in the results.
    pub fn restart(&mut self) {
        self.input.iter_mut().for_each(Vec::clear);
        self.start_second();
    }

    fn start_second(&mut self) {
        self.section.clear();
        self.totals = Totals::EMPTY;
        self.classes = Classes::EMPTY;
        self.depths.clear();
    }

    /// Adds the samples of the station, which
    /// [`Tuner::station`](crate::tuner::Tuner::station) gives. Their level has no
    /// effect.
    pub fn process(&mut self, mut station: &[[i32; 2]]) {
        const FULL: usize = LENGTH - 1 + STEP;
        while !station.is_empty() {
            let count = (FULL - self.input[0].len()).min(station.len());
            for (part, input) in self.input.iter_mut().enumerate() {
                input.extend(station[..count].iter().map(|x| f64::from(x[part])));
            }
            station = &station[count..];
            if self.input[0].len() == FULL {
                self.step();
                for input in &mut self.input {
                    input.copy_within(STEP.., 0);
                    input.truncate(LENGTH - 1);
                }
            }
        }
    }

    fn step(&mut self) {
        self.instructions.run(Step {
            filter: &self.filter,
            input: [&self.input[0], &self.input[1]],
            hz_per_radian: self.hz_per_radian,
            arctangent: &self.arctangent,
            totals: &mut self.totals,
            points: &mut self.points,
            amplitudes: &mut self.section,
        });
        self.classes.add(&self.points);
        if self.section.len() == SECTION {
            self.section();
        }
    }

    fn section(&mut self) {
        let Totals {
            lowest,
            highest,
            amplitude,
            frequency,
        } = std::mem::replace(&mut self.totals, Totals::EMPTY);
        let mean = amplitude / (FACTOR * SECTION) as f64;
        self.classes.frequency += frequency;
        if mean == 0.0 {
            // There is no signal.
            self.start_second();
            return;
        }
        let results = self.section.windows(NOISE_LENGTH).step_by(NOISE_STEP);
        let count = results.len() as f64;
        let power: f64 = results
            .map(|samples| dot(self.instructions, samples, &self.noise_filter).powi(2))
            .sum();
        let noise = (power / count / self.noise_gain).sqrt();
        self.section.clear();
        self.depths.push(Depth {
            am_depth: 100.0 * (highest - lowest) / (2.0 * mean),
            noise: 100.0 * NOISE_PEAK * noise / mean,
        });
        if self.depths.len() == SECOND {
            if self.seconds.len() == SECONDS {
                self.seconds.pop_front();
            }
            self.seconds.push_back(Second {
                depth: Depth::mean(self.depths.iter().copied()),
                curve: self.classes.curve(),
            });
            self.start_second();
        }
    }

    /// The mean values of the last complete seconds.
    #[must_use]
    pub fn result(&self) -> Option<Multipath> {
        if self.seconds.is_empty() {
            return None;
        }
        let Depth { am_depth, noise } = Depth::mean(self.seconds.iter().map(|x| x.depth));
        let curves = self.seconds.iter().filter_map(|x| x.curve);
        let count = curves.clone().count() as f64;
        let sum = curves.reduce(|a, b| Curve {
            response: a.response + b.response,
            gradient: a.gradient + b.gradient,
            range_hz: [
                a.range_hz[0].min(b.range_hz[0]),
                a.range_hz[1].max(b.range_hz[1]),
            ],
        });
        Some(Multipath {
            seconds: self.seconds.len(),
            am_depth,
            noise: noise.min(am_depth),
            curve: sum.map(|sum| Curve {
                response: sum.response / count,
                gradient: sum.gradient / count,
                ..sum
            }),
        })
    }
}

/// Calculates the samples at the high rate, their amplitudes, and the frequency
/// between each two.
struct Step<'a> {
    filter: &'a [f64; LENGTH],
    input: [&'a [f64]; 2],
    hz_per_radian: f64,
    arctangent: &'a [f64; TERMS],
    totals: &'a mut Totals,
    points: &'a mut [Points],
    amplitudes: &'a mut Vec<f64>,
}

impl Kernel for Step<'_> {
    type Output = ();
    const AVX512: bool = true;

    #[inline(always)]
    fn run(self) {
        let mut lowest = [self.totals.lowest; GROUP];
        let mut highest = [self.totals.highest; GROUP];
        let (mut amplitude, mut frequency) = ([0.0; GROUP], [0.0; GROUP]);
        let (groups, _) = self.points.as_chunks_mut::<FACTOR>();
        for (n, points) in groups.iter_mut().enumerate() {
            let [i, q] = self
                .input
                .map(|input| between(&input[n * GROUP..], self.filter));
            let mut levels = [[0.0; GROUP]; FACTOR + 1];
            for (levels, (i, q)) in levels.iter_mut().zip(i.iter().zip(&q)) {
                for lane in 0..GROUP {
                    levels[lane] = (i[lane] * i[lane] + q[lane] * q[lane]).sqrt();
                }
            }
            self.amplitudes.extend_from_slice(&levels[0]);
            for (part, points) in points.iter_mut().enumerate() {
                let (i_a, q_a, i_b, q_b) = (&i[part], &q[part], &i[part + 1], &q[part + 1]);
                let (a, b) = (&levels[part], &levels[part + 1]);
                for lane in 0..GROUP {
                    let x = a[lane];
                    lowest[lane] = if x < lowest[lane] { x } else { lowest[lane] };
                    highest[lane] = if x > highest[lane] { x } else { highest[lane] };
                    amplitude[lane] += x;
                    points.sums[lane] = x + b[lane];
                }
                for lane in 0..GROUP {
                    // The second sample, multiplied by the conjugate of the first one.
                    let re = i_b[lane] * i_a[lane] + q_b[lane] * q_a[lane];
                    let im = q_b[lane] * i_a[lane] - i_b[lane] * q_a[lane];
                    let hz = angle(im, re, self.arctangent) * self.hz_per_radian;
                    frequency[lane] += hz;
                    // The distance from the middle of the first class
                    let class = (hz + LIMIT_HZ) * (1.0 / CLASS_HZ) - 0.5;
                    let inside = class > -0.5 && class < CLASSES as f64 - 0.5;
                    let class = if inside { class } else { CLASSES as f64 };
                    points.classes[lane] = (class + ROUND).to_bits() as u32;
                }
            }
        }
        *self.totals = Totals {
            lowest: lowest.into_iter().fold(f64::INFINITY, f64::min),
            highest: highest.into_iter().fold(0.0, f64::max),
            amplitude: self.totals.amplitude + amplitude.iter().sum::<f64>(),
            frequency: self.totals.frequency + frequency.iter().sum::<f64>(),
        };
    }
}

/// Calculates the samples at one third and at two thirds after each original
/// sample. The results are the original samples, these two, and the next original
/// samples.
#[inline(always)]
fn between(input: &[f64], filter: &[f64; LENGTH]) -> [[f64; GROUP]; FACTOR + 1] {
    let input = &input[..LENGTH + GROUP - 1];
    let mut output = [[0.0; GROUP]; FACTOR + 1];
    let [original, one, two, next] = &mut output;
    original.copy_from_slice(&input[LENGTH / 2 - 1..][..GROUP]);
    next.copy_from_slice(&input[LENGTH / 2..][..GROUP]);
    for k in 0..LENGTH {
        let samples = &input[k..][..GROUP];
        // The filters for one third and for two thirds are mirror images.
        let (a, b) = (filter[k], filter[LENGTH - 1 - k]);
        for lane in 0..GROUP {
            one[lane] += samples[lane] * a;
            two[lane] += samples[lane] * b;
        }
    }
    output
}

/// The filter for the position one third after the sample `LENGTH / 2 - 1`. It
/// keeps the frequencies up to one half of the low rate.
fn third() -> [f64; LENGTH] {
    let half = (LENGTH / 2) as f64;
    let filter: [f64; LENGTH] = std::array::from_fn(|n| {
        let time = n as f64 - (half - 1.0) - 1.0 / FACTOR as f64;
        (PI * time).sin() / (PI * time) * kaiser(KAISER, time / half)
    });
    let gain: f64 = filter.iter().sum();
    filter.map(|value| value / gain)
}

/// A filter that keeps only [`NOISE_BAND`].
fn noise_filter() -> Vec<f64> {
    let half = NOISE_LENGTH as f64 / 2.0;
    let [from, to] = NOISE_BAND;
    (0..NOISE_LENGTH)
        .map(|n| {
            let time = n as f64 + 0.5 - half;
            let ideal = ((TAU * to * time).sin() - (TAU * from * time).sin()) / (PI * time);
            ideal * kaiser(8.0, time / half)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{FACTOR, LENGTH, Meter, SECTION, STEP, between, third};
    use overseer_cpu::Instructions;
    use std::f64::consts::TAU;

    const RATE: f64 = 480e3;

    /// A station with a tone of 1 kHz, a deviation of 60 kHz and a level that
    /// changes with the frequency: `slope` in percent for each kHz.
    fn station(samples: usize, slope: f64) -> Vec<[i32; 2]> {
        (0..samples)
            .map(|n| {
                let (sin, cos) = (TAU * (n % 480) as f64 / 480.0).sin_cos();
                let level = 1e9 * (1.0 + slope / 100.0 * 60.0 * cos);
                let (y, x) = (60.0 * sin).sin_cos();
                [x, y].map(|x| (x * level) as i32)
            })
            .collect()
    }

    #[test]
    fn the_samples_between_are_exact() {
        let filter = third();
        for khz in [0.0, 10.0, 75.0, 150.0, 200.0] {
            let tone = |time: f64| (TAU * khz * 1e3 / RATE * time + 0.3).cos();
            let input: Vec<f64> = (0..STEP).map(|n| tone(n as f64)).collect();
            for (part, samples) in between(&input, &filter).iter().enumerate() {
                for (n, x) in samples.iter().enumerate() {
                    let time = (n + LENGTH / 2 - 1) as f64 + part as f64 / FACTOR as f64;
                    let error = x - tone(time);
                    assert!(error.abs() < 2e-3, "{khz} kHz, {part}: {error}");
                }
            }
        }
    }

    #[test]
    fn a_slope_has_the_correct_gradient() {
        for slope in [0.0, 0.1, -0.4] {
            let mut meter = Meter::new(RATE);
            meter.process(&station(490_000, slope));
            let result = meter.result().unwrap();
            let curve = result.curve.unwrap();
            let expected = 60.0 * slope.abs();
            assert!((result.am_depth - expected).abs() < 0.05, "{result:?}");
            assert!((curve.response - expected).abs() < 0.5, "{result:?}");
            // The samples are not in the middle of their class, mainly at the two ends.
            let limit = 0.005 + 0.025 * slope.abs();
            let error = curve.gradient - slope.abs();
            assert!(error.abs() < limit, "{result:?}");
        }
    }

    #[test]
    fn the_results_are_mean_values_of_10_seconds() {
        let mut meter = Meter::new(RATE);
        meter.process(&station(479_040, 0.1));
        assert_eq!(meter.result(), None);
        // The last second is not complete, and has no effect.
        meter.process(&station(960_000, 0.1));
        let result = meter.result().unwrap();
        assert_eq!(result.seconds, 2);
        meter.restart();
        assert_eq!(meter.result(), Some(result));
        for _ in 0..5 {
            meter.restart();
            meter.process(&station(480_100, 0.3));
        }
        let result = meter.result().unwrap();
        assert_eq!(result.seconds, 7);
        let expected = 60.0 * (2.0 * 0.1 + 5.0 * 0.3) / 7.0;
        assert!((result.am_depth - expected).abs() < 0.05, "{result:?}");
        for _ in 0..10 {
            meter.process(&station(480_000, 0.0));
        }
        let result = meter.result().unwrap();
        assert_eq!(result.seconds, 10);
        // One of the steps between the stations is in the results.
        assert!(result.curve.unwrap().response < 0.5, "{result:?}");
    }

    #[test]
    fn a_missing_signal_gives_no_result() {
        let mut meter = Meter::new(RATE);
        meter.process(&vec![[0; 2]; 700_000]);
        assert_eq!(meter.result(), None);
        meter.process(&station(600_000, 0.1));
        assert!(meter.result().is_some());
    }

    #[test]
    fn block_sizes_and_instructions_do_not_change_a_bit() {
        let samples = station(490_000, 0.2);
        let mut expected = Meter::new(RATE);
        expected.process(&samples);
        for instructions in Instructions::available() {
            for size in [1, 997, STEP, SECTION + 1] {
                let mut meter = Meter::new(RATE);
                meter.instructions = instructions;
                for block in samples.chunks(size) {
                    meter.process(block);
                }
                assert!(meter.result().is_some());
                assert_eq!(meter.result(), expected.result(), "{instructions:?} {size}");
            }
        }
    }
}
