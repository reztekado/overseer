// SPDX-License-Identifier: AGPL-3.0-only

//! The state of an 8-bit converter: level, constant value and overload.

use overseer_cpu::{Instructions, Kernel};

/// The sums of many samples. They are whole numbers, so they have no rounding
/// error. You can add the sums of different blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Converter {
    /// The number of I and Q values.
    pub values: u64,
    /// The number of values at the limits 0 and 255. If there are many, the
    /// signal is too strong for the converter.
    pub limited: u64,
    /// The sums for I and for Q.
    sums: [u64; 2],
    sum_of_squares: u64,
}

impl Converter {
    /// Adds samples with 8 bits, I and Q in turn.
    pub fn add(&mut self, bytes: &[u8]) {
        let sums = Instructions::best().run(Sums(bytes));
        self.values += bytes.len() as u64;
        self.limited += sums.limited;
        self.sums[0] += sums.sums[0];
        self.sums[1] += sums.sums[1];
        self.sum_of_squares += sums.sum_of_squares;
    }

    /// The part of the values that are at the limits, from 0 to 1.
    #[must_use]
    pub fn limited_part(&self) -> f64 {
        self.limited as f64 / self.values as f64
    }

    /// The constant value of I and of Q, in steps of the converter.
    #[must_use]
    pub fn constant(&self) -> [f64; 2] {
        self.sums
            .map(|sum| sum as f64 / (self.values as f64 / 2.0) - 127.5)
    }

    /// The level of all the signals together in dB, with the noise and the
    /// constant value. At 0 dB, one carrier just reaches the limits.
    #[must_use]
    pub fn level_db(&self) -> f64 {
        let values = self.values as f64;
        let sum = (self.sums[0] + self.sums[1]) as f64;
        // The mean of (x - 127.5)^2 for I or Q
        let power = (self.sum_of_squares as f64 - 255.0 * sum) / values + 127.5 * 127.5;
        10.0 * (2.0 * power / (127.5 * 127.5)).log10()
    }
}

struct Sums<'a>(&'a [u8]);

impl Kernel for Sums<'_> {
    type Output = Converter;
    const AVX: bool = false;
    const AVX512: bool = true;

    #[inline(always)]
    fn run(self) -> Converter {
        let mut total = Converter::default();
        // The sums of one part must not be too large for 32 bits. The largest is
        // that of the squares: 4096 * 255^2 is less than 2^29.
        for part in self.0.chunks(4096) {
            let (mut limited, mut i, mut q, mut squares) = (0_u32, 0_u32, 0_u32, 0_u32);
            for &[a, b] in part.as_chunks::<2>().0 {
                limited += u32::from(a == 0 || a == 255) + u32::from(b == 0 || b == 255);
                let (a, b) = (u32::from(a), u32::from(b));
                i += a;
                q += b;
                squares += a * a + b * b;
            }
            total.limited += u64::from(limited);
            total.sums[0] += u64::from(i);
            total.sums[1] += u64::from(q);
            total.sum_of_squares += u64::from(squares);
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::{Converter, Sums};
    use overseer_cpu::Instructions;
    use overseer_sim::radio::{Radio, Station};
    use std::io::Read;

    fn converter(level_db: f64, dc_steps: [f64; 2]) -> (Vec<u8>, Converter) {
        let radio = Radio {
            centre_hz: 105.1e6,
            sample_rate: 2.4e6,
            crystal_ppm: 0.0,
            noise_steps: 0.5,
            dc_steps,
            stations: vec![Station {
                carrier_hz: 104.456_789e6,
                level_db,
                tones: vec![],
                rds: vec![],
                echoes: vec![],
            }],
            seed: 3,
        };
        let mut bytes = Vec::new();
        radio.samples(240_000).read_to_end(&mut bytes).unwrap();
        let mut converter = Converter::default();
        // Blocks of different lengths must give the same sums.
        for part in bytes.chunks(10_002) {
            converter.add(part);
        }
        (bytes, converter)
    }

    #[test]
    fn measures_the_level_and_the_constant_value() {
        let (_, converter) = converter(-13.7, [0.25, -1.5]);
        assert_eq!((converter.values, converter.limited), (480_000, 0));
        let [i, q] = converter.constant();
        assert!((i - 0.25).abs() < 0.01 && (q + 1.5).abs() < 0.01);
        // Carrier, noise, steps of the converter and constant value
        let carrier = (127.5 * 10_f64.powf(-13.7 / 20.0)).powi(2);
        let power = carrier + 2.0 * (0.25 + 1.0 / 12.0) + 0.25 * 0.25 + 1.5 * 1.5;
        let expected = 10.0 * (power / 127.5_f64.powi(2)).log10();
        assert!((converter.level_db() - expected).abs() < 0.002);
    }

    #[test]
    fn agrees_with_a_simple_calculation() {
        let (bytes, converter) = converter(3.0, [0.0; 2]);
        let limited = bytes.iter().filter(|&&x| x == 0 || x == 255).count();
        assert!(converter.limited_part() > 0.4);
        assert_eq!(converter.limited, limited as u64);
        let squares: u64 = bytes.iter().map(|&x| u64::from(x).pow(2)).sum();
        assert_eq!(converter.sum_of_squares, squares);
        for instructions in Instructions::available() {
            let sums = instructions.run(Sums(&bytes));
            assert_eq!(sums.sum_of_squares, squares);
            assert_eq!((sums.sums, sums.limited), (converter.sums, limited as u64));
        }
    }
}
