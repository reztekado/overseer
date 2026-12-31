// SPDX-License-Identifier: AGPL-3.0-only

//! Calculates the exact frequency and sample rate from the values that the
//! driver wrote to the registers of the dongle.
//!
//! The driver has functions that return the frequency and the sample rate, but
//! they return the frequency that the program asked for, and whole numbers.

/// The registers of the two chips, and the frequencies of their clocks.
#[derive(Clone, Copy, Debug)]
pub struct Registers<'a> {
    /// The registers of an R820T, R820T2, R860 or R828D tuner.
    pub tuner: &'a [u8; 256],
    /// The registers in page 1 of the RTL2832U.
    pub demodulator: &'a [u8; 256],
    pub tuner_clock: f64,
    pub demodulator_clock: f64,
}

impl Registers<'_> {
    /// The centre of the received range in Hz.
    ///
    /// The tuner moves the station to an intermediate frequency, and the
    /// demodulator moves it to zero. The two have steps.
    pub fn centre(&self, wanted: f64) -> f64 {
        self.oscillator(wanted + self.intermediate()) - self.intermediate()
    }

    /// The oscillator of the tuner. It has a high frequency, and a divider
    /// makes the frequency that the mixer uses.
    fn oscillator(&self, wanted: f64) -> f64 {
        let whole = f64::from(self.tuner[0x14] & 0x3f) * 4.0 + f64::from(self.tuner[0x14] >> 6);
        let part = if self.tuner[0x12] & 0x08 == 0 {
            f64::from(u16::from_le_bytes([self.tuner[0x15], self.tuner[0x16]])) / 65536.0
        } else {
            0.0
        };
        let undivided = 2.0 * self.tuner_clock * (whole + 13.0 + part);
        // The driver corrects the register of the divider for differences
        // between tuners, so the register does not show the real divider.
        // The possible results have a ratio of 2, so there is no doubt.
        (1..=6)
            .map(|power| undivided / f64::from(1 << power))
            .min_by(|a, b| (a - wanted).abs().total_cmp(&(b - wanted).abs()))
            .expect("the list has six values")
    }

    /// The intermediate frequency of the demodulator. The register contains
    /// the negative value with 22 bits.
    fn intermediate(&self) -> f64 {
        let [a, b, c] = [0x19, 0x1a, 0x1b].map(|x: usize| u32::from(self.demodulator[x]));
        let value = (a & 0x3f) << 16 | b << 8 | c;
        let signed = f64::from(value) - if a & 0x20 == 0 { 0.0 } else { 4_194_304.0 };
        -signed * self.demodulator_clock / 4_194_304.0
    }

    /// The number of samples in one second.
    pub fn sample_rate(&self) -> f64 {
        let bytes = [0x9f, 0xa0, 0xa1, 0xa2].map(|x: usize| self.demodulator[x]);
        let ratio = u32::from_be_bytes(bytes);
        // The chip copies bit 27 to bit 28.
        let ratio = ratio | (ratio & 0x0800_0000) << 1;
        self.demodulator_clock * 4_194_304.0 / f64::from(ratio)
    }
}

/// The filter in the RTL2832U. The driver always writes these values. The chip
/// uses them a second time in the opposite sequence, so it has 32 values.
const FILTER: [i32; 16] = [
    -54, -36, -41, -40, -32, -14, 14, 53, 101, 156, 215, 273, 327, 372, 404, 421,
];

/// The amplitude of the filter in the demodulator, compared with the centre.
/// `offset_hz` is the distance from the centre of the received range.
///
/// The filter operates at the frequency of the crystal, before the demodulator
/// decreases the sample rate.
#[must_use]
pub fn filter_response(offset_hz: f64) -> f64 {
    let step = std::f64::consts::TAU * offset_hz / 28.8e6;
    let sum: f64 = FILTER
        .iter()
        .enumerate()
        .map(|(n, &x)| f64::from(x) * (step * (15.5 - n as f64)).cos())
        .sum();
    sum / f64::from(FILTER.iter().sum::<i32>())
}

#[cfg(all(test, feature = "simulated"))]
mod tests {
    use super::{FILTER, filter_response};
    use crate::{Device, simulated};

    #[test]
    fn the_driver_writes_this_filter() {
        let _running = simulated::start(simulated::Simulation {
            dongles: 1,
            ..Default::default()
        });
        let device = Device::open(0).unwrap();
        let registers = &device.state().demodulator[0x1c..0x30];
        // 8 values with 8 bits, and then 8 values with 12 bits
        let mut values: Vec<i32> = registers[..8].iter().map(|&x| i32::from(x as i8)).collect();
        for x in registers[8..].as_chunks::<3>().0 {
            let [a, b, c] = x.map(i32::from);
            values.extend([a << 4 | b >> 4, (b & 15) << 8 | c]);
        }
        assert_eq!(values, FILTER);
    }

    #[test]
    fn the_filter_has_a_slope_across_the_channel() {
        let db = |offset| 20.0 * filter_response(offset).log10();
        assert_eq!(db(0.0), 0.0);
        // 200 kHz on each side of a station at 600 kHz
        let slope = db(-400e3) - db(-800e3);
        assert!((0.5..0.65).contains(&slope), "{slope} dB");
    }
}
