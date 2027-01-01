// SPDX-License-Identifier: AGPL-3.0-only

//! The spectrum of a stereo signal.

use std::ops::Range;

use overseer_cpu::{Instructions, Kernel};
use overseer_dsp::fft::Fft;
use overseer_dsp::window::{blackman_harris, flat_top, hann};

use crate::error::{Error, check_sample_rate};
use crate::{Stereo, decibels, valid};

/// The window of a spectrum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// For music and speech. The level of a tone between two lines can be up to
    /// 1.4 dB too low.
    Hann,
    /// To find a weak tone near a strong tone. Errors of the window are below
    /// -92 dB.
    BlackmanHarris,
    /// To measure the level of a tone. The error is not more than 0.01 dB.
    FlatTop,
}

impl Window {
    fn function(self) -> fn(f64) -> f64 {
        match self {
            Self::Hann => hann,
            Self::BlackmanHarris => blackman_harris,
            Self::FlatTop => flat_top,
        }
    }

    /// The part of a frame between the start of a frame and the next start. Each
    /// sample then has approximately the same weight in the mean.
    fn distance(self, length: usize) -> usize {
        match self {
            Self::Hann => length / 2,
            Self::BlackmanHarris | Self::FlatTop => length / 4,
        }
    }
}

/// Measures the mean spectrum of a stereo signal (the method of Welch).
///
/// One transform calculates the two channels together. For a signal with one
/// channel, use the same samples for the left and the right channel.
#[derive(Clone, Debug)]
pub struct Spectrum {
    sample_rate: u32,
    instructions: Instructions,
    fft: Fft,
    window: Vec<f64>,
    /// The sum of the window values, and the sum of their squares.
    window_sums: [f64; 2],
    distance: usize,
    left: Vec<f64>,
    right: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    sums: Sums,
    frames: u64,
}

/// The sums of the powers for each line.
#[derive(Clone, Debug)]
struct Sums {
    left: Vec<f64>,
    right: Vec<f64>,
    cross: Vec<f64>,
}

impl Spectrum {
    /// Prepares the measurement. The distance between the lines is
    /// `sample_rate / (2 * lines)`. `lines` must be a power of two.
    pub fn new(sample_rate: u32, lines: usize, window: Window) -> Result<Self, Error> {
        check_sample_rate(sample_rate)?;
        if !lines.is_power_of_two() || !(8..=1 << 20).contains(&lines) {
            return Err(Error::Lines(lines));
        }
        let length = 2 * lines;
        let values: Vec<f64> = (0..length)
            .map(|n| window.function()(n as f64 / lines as f64 - 1.0))
            .collect();
        Ok(Self {
            sample_rate,
            instructions: Instructions::best(),
            fft: Fft::new(length),
            window_sums: [values.iter().sum(), values.iter().map(|x| x * x).sum()],
            window: values,
            distance: window.distance(length),
            left: Vec::with_capacity(length),
            right: Vec::with_capacity(length),
            re: vec![0.0; length],
            im: vec![0.0; length],
            sums: Sums {
                left: vec![0.0; lines + 1],
                right: vec![0.0; lines + 1],
                cross: vec![0.0; lines + 1],
            },
            frames: 0,
        })
    }

    /// Adds samples. The spectrum uses 0 for a sample that is not valid. The
    /// field [`crate::ChannelSummary::invalid`] of the meter shows their number.
    ///
    /// # Panics
    ///
    /// If the channels have different lengths.
    pub fn process(&mut self, left: &[f64], right: &[f64]) {
        assert_eq!(left.len(), right.len(), "the channels are different");
        let valid = |&x: &f64| valid(x).unwrap_or(0.0);
        let length = self.window.len();
        let mut start = 0;
        while start < left.len() {
            let end = left.len().min(start + length - self.left.len());
            self.left.extend(left[start..end].iter().map(valid));
            self.right.extend(right[start..end].iter().map(valid));
            start = end;
            if self.left.len() == length {
                self.transform();
                for samples in [&mut self.left, &mut self.right] {
                    samples.copy_within(self.distance.., 0);
                    samples.truncate(length - self.distance);
                }
            }
        }
    }

    fn transform(&mut self) {
        for (output, input) in [(&mut self.re, &self.left), (&mut self.im, &self.right)] {
            for ((output, x), window) in output.iter_mut().zip(input).zip(&self.window) {
                *output = x * window;
            }
        }
        self.fft.transform(&mut self.re, &mut self.im);
        self.instructions.run(Add {
            re: &self.re,
            im: &self.im,
            sums: &mut self.sums,
        });
        self.frames += 1;
    }

    /// The number of frames in the mean.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Starts a new mean. The stored samples continue, so no sample is lost
    /// between two means.
    pub fn clear(&mut self) {
        for sums in [
            &mut self.sums.left,
            &mut self.sums.right,
            &mut self.sums.cross,
        ] {
            sums.fill(0.0);
        }
        self.frames = 0;
    }

    /// Call this after a gap in the signal, before the next samples. The mean
    /// continues, but no frame contains samples from before and after the gap.
    pub fn restart(&mut self) {
        self.left.clear();
        self.right.clear();
    }

    /// The mean spectrum, or `None` before the first complete frame.
    #[must_use]
    pub fn lines(&self) -> Option<Lines<'_>> {
        (self.frames > 0).then_some(Lines { spectrum: self })
    }
}

/// The transform of `left + j right` contains the two spectra. This separates
/// them and adds their powers.
struct Add<'a> {
    re: &'a [f64],
    im: &'a [f64],
    sums: &'a mut Sums,
}

impl Kernel for Add<'_> {
    type Output = ();

    #[inline(always)]
    fn run(self) {
        let length = self.re.len();
        for line in 0..self.sums.left.len() {
            let mirror = (length - line) % length;
            let (a, b) = (self.re[line], self.im[line]);
            let (c, d) = (self.re[mirror], self.im[mirror]);
            let (left_re, left_im) = ((a + c) / 2.0, (b - d) / 2.0);
            let (right_re, right_im) = ((b + d) / 2.0, (c - a) / 2.0);
            self.sums.left[line] += left_re * left_re + left_im * left_im;
            self.sums.right[line] += right_re * right_re + right_im * right_im;
            // The real part of the product shows the correlation.
            self.sums.cross[line] += left_re * right_re + left_im * right_im;
        }
    }
}

/// The lines of a mean spectrum.
#[derive(Clone, Copy, Debug)]
pub struct Lines<'a> {
    spectrum: &'a Spectrum,
}

impl Lines<'_> {
    /// The number of lines. The first line is at 0 Hz, and the last line is at
    /// one half of the sample rate.
    #[must_use]
    pub fn count(&self) -> usize {
        self.spectrum.sums.left.len()
    }

    /// The frequency of a line in Hz.
    #[must_use]
    pub fn frequency(&self, line: usize) -> f64 {
        line as f64 * self.distance()
    }

    /// The distance between two lines in Hz.
    fn distance(&self) -> f64 {
        f64::from(self.spectrum.sample_rate) / self.spectrum.window.len() as f64
    }

    /// The level of a tone at this line, for each channel, in dBFS. A sine tone
    /// with its peak at full scale has 0 dBFS.
    #[must_use]
    pub fn tone_db(&self, line: usize) -> [f64; 2] {
        let [sum, _] = self.spectrum.window_sums;
        let power = self.powers(line..line + 1, 1.0 / (sum * sum));
        // The power of a sine at full scale is 0.5.
        [power.left, power.right].map(|power| decibels(2.0 * power))
    }

    /// The mean powers of the two channels in a range of lines, and the relation
    /// between them. The sum for all the lines is the power of the signal. Use
    /// [`Stereo::mid`] and [`Stereo::side`] for the spectra of these signals.
    ///
    /// # Panics
    ///
    /// If the spectrum does not have these lines.
    #[must_use]
    pub fn power(&self, lines: Range<usize>) -> Stereo {
        let length = self.spectrum.window.len() as f64;
        let [_, squares] = self.spectrum.window_sums;
        self.powers(lines, 1.0 / (length * squares))
    }

    fn powers(&self, lines: Range<usize>, factor: f64) -> Stereo {
        let sums = &self.spectrum.sums;
        let last = self.count() - 1;
        let sum = |values: &[f64]| -> f64 {
            let total: f64 = values[lines.clone()]
                .iter()
                .zip(lines.clone())
                // All the lines but the first and the last also contain the
                // power of the negative frequencies.
                .map(|(value, line)| {
                    if line == 0 || line == last {
                        *value
                    } else {
                        2.0 * value
                    }
                })
                .sum();
            total * factor / self.spectrum.frames as f64
        };
        Stereo {
            left: sum(&sums.left),
            right: sum(&sums.right),
            cross: sum(&sums.cross),
        }
    }

    /// The highest frequency where a channel has more than `density_db`, in
    /// dBFS for 1 Hz. This shows the bandwidth of the audio. A full-scale sine
    /// has 0 dBFS. There is no result if all the lines are lower.
    #[must_use]
    pub fn bandwidth(&self, density_db: f64) -> Option<f64> {
        let limit = 0.5 * 10_f64.powf(density_db / 10.0) * self.distance();
        (0..self.count())
            .rev()
            .find(|&line| {
                let power = self.power(line..line + 1);
                power.left.max(power.right) > limit
            })
            .map(|line| self.frequency(line))
    }
}

#[cfg(test)]
mod tests {
    use super::{Spectrum, Window};
    use crate::Error;
    use overseer_sim::audio::{noise, tones};

    const WINDOWS: [Window; 3] = [Window::Hann, Window::BlackmanHarris, Window::FlatTop];

    #[test]
    fn a_tone_has_the_correct_level_in_its_channel() {
        for window in WINDOWS {
            let mut spectrum = Spectrum::new(48_000, 1024, window).unwrap();
            // Line 100, and line 200.5, which is between two lines.
            let distance = 48_000.0 / 2048.0;
            let left = tones(48_000, 100.0 * distance, &[(-20.0, 1.0)]);
            let right = tones(48_000, 200.5 * distance, &[(-6.0, 1.0)]);
            spectrum.process(&left, &right);
            let lines = spectrum.lines().unwrap();
            assert_eq!(lines.frequency(100), 100.0 * distance);
            assert!((lines.tone_db(100)[0] + 20.0).abs() < 1e-6);
            assert!(lines.tone_db(100)[1] < -80.0);
            let error = lines.tone_db(200)[1] + 6.0;
            let limit = match window {
                Window::Hann => 1.43,
                Window::BlackmanHarris => 0.83,
                Window::FlatTop => 0.01,
            };
            assert!(error.abs() < limit, "{window:?} {error}");
            assert!(lines.tone_db(200)[0] < -200.0);
        }
    }

    #[test]
    fn the_sum_of_the_lines_is_the_power_of_the_signal() {
        for window in WINDOWS {
            let mut spectrum = Spectrum::new(48_000, 512, window).unwrap();
            let left = noise(0.5, 400_000, 1);
            let right: Vec<f64> = left.iter().map(|x| -0.5 * x).collect();
            for (left, right) in left.chunks(777).zip(right.chunks(777)) {
                spectrum.process(left, right);
            }
            let lines = spectrum.lines().unwrap();
            let power = lines.power(0..lines.count());
            assert!((power.left / (0.25 / 3.0) - 1.0).abs() < 0.01);
            assert!((power.right / power.left - 0.25).abs() < 1e-9);
            assert!((power.correlation().unwrap() + 1.0).abs() < 1e-9);
            assert!((power.side() / power.mid() - 9.0).abs() < 1e-6);
        }
    }

    #[test]
    fn shows_the_bandwidth() {
        let mut spectrum = Spectrum::new(48_000, 2048, Window::BlackmanHarris).unwrap();
        // Many tones up to 15 kHz make a signal with a known bandwidth.
        let mut signal = vec![0.0; 48_000];
        for frequency in (500..=15_000).step_by(500) {
            let tone = tones(48_000, f64::from(frequency), &[(-40.0, 1.0)]);
            signal.iter_mut().zip(tone).for_each(|(a, b)| *a += b);
        }
        spectrum.process(&signal, &signal);
        let bandwidth = spectrum.lines().unwrap().bandwidth(-100.0).unwrap();
        assert!((bandwidth - 15_000.0).abs() < 50.0, "{bandwidth}");
        spectrum.clear();
        assert!(spectrum.lines().is_none());
        spectrum.restart();
        spectrum.process(&[0.0; 4096], &[f64::NAN; 4096]);
        assert_eq!(spectrum.lines().unwrap().bandwidth(-100.0), None);
    }

    #[test]
    fn refuses_incorrect_settings() {
        for lines in [0, 4, 1000, 1 << 21] {
            let result = Spectrum::new(48_000, lines, Window::Hann);
            assert_eq!(result.err(), Some(Error::Lines(lines)));
        }
    }
}
