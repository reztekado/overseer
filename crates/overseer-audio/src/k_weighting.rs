// SPDX-License-Identifier: AGPL-3.0-only

//! The K-weighting filter of Recommendation ITU-R BS.1770-6, Annex 1.

use std::f64::consts::PI;

use overseer_dsp::lowpass::Lowpass;

use crate::biquad::{Biquad, Values};

/// The limit for the audio in the loudness measurement, in Hz.
pub const AUDIO_LIMIT: f64 = 24_000.0;

/// The Recommendation gives these values for 48 kHz in Tables 1 and 2.
const SHELF_48_KHZ: Values = [
    1.535_124_859_586_97,
    -2.691_696_189_406_38,
    1.198_392_810_852_85,
    -1.690_659_293_182_41,
    0.732_480_774_215_85,
];
const HIGH_PASS_48_KHZ: Values = [1.0, -2.0, 1.0, -1.990_047_454_833_98, 0.990_072_250_366_21];

/// The filter for one channel.
#[derive(Clone, Debug)]
pub struct KWeighting {
    shelf: Biquad,
    high_pass: Biquad,
}

impl KWeighting {
    /// Makes the filter for a sample rate in Hz.
    pub fn new(sample_rate: f64) -> Self {
        let (shelf, high_pass) = if sample_rate == 48_000.0 {
            (SHELF_48_KHZ, HIGH_PASS_48_KHZ)
        } else {
            (shelf(sample_rate), high_pass(sample_rate))
        };
        Self {
            shelf: Biquad::new(shelf),
            high_pass: Biquad::new(high_pass),
        }
    }

    /// Filters the samples, and gives the sum of the squares of the results.
    pub fn energy(&mut self, samples: &[f64]) -> f64 {
        // Local copies, so that the processor can keep them in registers.
        let (mut shelf, mut high_pass) = (self.shelf, self.high_pass);
        let mut energy = 0.0;
        for &sample in samples {
            let x = high_pass.next(shelf.next(sample));
            energy += x * x;
        }
        shelf.remove_tiny_values();
        high_pass.remove_tiny_values();
        (self.shelf, self.high_pass) = (shelf, high_pass);
        energy
    }

    /// Removes the stored samples. The next samples start after silence.
    pub fn restart(&mut self) {
        self.shelf.restart();
        self.high_pass.restart();
    }
}

/// The weighted power of one channel, as in [`Meter`](crate::Meter).
#[derive(Clone, Debug)]
pub struct ChannelLoudness {
    lowpass: Option<Lowpass>,
    k_weighting: KWeighting,
}

impl ChannelLoudness {
    pub fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate);
        let divisor = (sample_rate / 48_000).max(1);
        Self {
            lowpass: (sample_rate > 48_000)
                .then(|| Lowpass::new(AUDIO_LIMIT / rate, divisor as usize)),
            k_weighting: KWeighting::new(rate / f64::from(divisor)),
        }
    }

    pub fn restart(&mut self) {
        if let Some(lowpass) = &mut self.lowpass {
            lowpass.restart();
        }
        self.k_weighting.restart();
    }

    pub fn power(&mut self, samples: &[f64]) -> f64 {
        let mut filtered = Vec::new();
        let samples = match &mut self.lowpass {
            Some(lowpass) => {
                lowpass.process(samples, &mut filtered);
                &filtered
            }
            None => samples,
        };
        self.k_weighting.energy(samples) / samples.len() as f64
    }
}

/// The first stage for other sample rates.
///
/// The frequency, the gain and the quality factor describe the analog filter
/// that the bilinear transform changes to the values for 48 kHz. The response
/// is then the same as at 48 kHz, with an error of less than 0.02 dB from
/// 32 kHz upwards, and less than 0.07 dB at 16 kHz.
fn shelf(rate: f64) -> Values {
    const FREQUENCY: f64 = 1_681.974_450_955_533;
    const GAIN_DB: f64 = 3.999_843_853_973_347;
    const QUALITY: f64 = 0.707_175_236_955_419_6;
    let k = (PI * FREQUENCY / rate).tan();
    let high = 10_f64.powf(GAIN_DB / 20.0);
    let middle = high.powf(0.499_666_774_154_541_6);
    let a0 = 1.0 + k / QUALITY + k * k;
    [
        (high + middle * k / QUALITY + k * k) / a0,
        2.0 * (k * k - high) / a0,
        (high - middle * k / QUALITY + k * k) / a0,
        2.0 * (k * k - 1.0) / a0,
        (1.0 - k / QUALITY + k * k) / a0,
    ]
}

/// The second stage for other sample rates.
fn high_pass(rate: f64) -> Values {
    const FREQUENCY: f64 = 38.135_470_876_024_44;
    const QUALITY: f64 = 0.500_327_037_323_877_3;
    let a0 = |rate: f64| {
        let k = (PI * FREQUENCY / rate).tan();
        1.0 + k / QUALITY + k * k
    };
    let k = (PI * FREQUENCY / rate).tan();
    // At 48 kHz, b0 is exactly 1 in the Recommendation. Thus the gain at high
    // frequencies is a little more than 1, and it must be the same at all rates.
    let b0 = a0(48_000.0) / a0(rate);
    [
        b0,
        -2.0 * b0,
        b0,
        2.0 * (k * k - 1.0) / a0(rate),
        (1.0 - k / QUALITY + k * k) / a0(rate),
    ]
}

#[cfg(test)]
mod tests {
    use super::{Biquad, HIGH_PASS_48_KHZ, KWeighting, SHELF_48_KHZ, Values, high_pass, shelf};
    use std::f64::consts::TAU;

    fn compare(calculated: Values, table: Values) {
        for (a, b) in calculated.iter().zip(table) {
            assert!((a - b).abs() < 1e-7, "{calculated:?} {table:?}");
        }
    }

    #[test]
    fn has_the_values_of_the_itu_tables() {
        compare(shelf(48_000.0), SHELF_48_KHZ);
        compare(high_pass(48_000.0), HIGH_PASS_48_KHZ);
    }

    #[test]
    fn has_the_response_of_the_itu_tables_for_96_khz() {
        // Recommendation ITU-R BS.1770-6, Tables 4 and 5.
        let table = KWeighting {
            shelf: Biquad::new([
                1.559_783_971_667_62,
                -2.926_618_473_637_08,
                1.378_136_383_335_08,
                -1.844_549_025_168_84,
                0.855_850_906_534_456,
            ]),
            high_pass: Biquad::new([
                1.002_492_781_227_33,
                -2.004_985_562_454_65,
                1.002_492_781_227_33,
                -1.995_017_529_264_50,
                0.995_023_743_619_322,
            ]),
        };
        let difference = largest_difference(&KWeighting::new(96_000.0), &table, [96_000.0; 2]);
        assert!(difference < 0.01, "{difference} dB");
    }

    fn gain_db(filter: &KWeighting, turn: f64) -> f64 {
        [filter.shelf, filter.high_pass]
            .iter()
            .map(|stage| {
                let [b0, b1, b2, a1, a2] = stage.values;
                let value = |x: [f64; 3]| {
                    let re = x[0] + x[1] * (TAU * turn).cos() + x[2] * (2.0 * TAU * turn).cos();
                    let im = x[1] * (TAU * turn).sin() + x[2] * (2.0 * TAU * turn).sin();
                    re.hypot(im)
                };
                20.0 * (value([b0, b1, b2]) / value([1.0, a1, a2])).log10()
            })
            .sum()
    }

    /// The largest difference in dB between 20 Hz and 20 kHz.
    fn largest_difference(a: &KWeighting, b: &KWeighting, rates: [f64; 2]) -> f64 {
        let mut largest = 0.0_f64;
        let mut frequency = 20.0;
        while frequency < 20_000.0 && frequency < rates[0] * 0.45 {
            let difference = gain_db(a, frequency / rates[0]) - gain_db(b, frequency / rates[1]);
            largest = largest.max(difference.abs());
            frequency *= 1.02;
        }
        largest
    }

    #[test]
    fn has_the_same_response_at_each_sample_rate() {
        let reference = KWeighting::new(48_000.0);
        for (rate, limit_db) in [
            (16_000.0, 0.07),
            (32_000.0, 0.02),
            (44_100.0, 0.002),
            (58_800.0, 0.01),
            (88_200.0, 0.01),
        ] {
            let difference =
                largest_difference(&KWeighting::new(rate), &reference, [rate, 48_000.0]);
            assert!(difference < limit_db, "{rate} Hz: {difference} dB");
        }
    }
}
