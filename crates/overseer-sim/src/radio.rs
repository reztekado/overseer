// SPDX-License-Identifier: AGPL-3.0-only

//! The samples that a radio receiver with 8 bits gives for calculated FM stations.
//!
//! The phase of each station comes from an exact equation and not from a sum of
//! frequency values. Thus the frequency and the deviation do not drift, and the
//! only errors are those that you ask for and the steps of the 8-bit converter.

use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};
use std::io::{self, Read};

use crate::rds::{Rds, RdsSamples};

/// One sine tone in the multiplex signal of a station.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// The frequency in Hz, for example 19 000 for the pilot.
    pub frequency_hz: f64,
    /// The peak deviation that this tone causes, in Hz.
    pub deviation_hz: f64,
}

/// A reflected wave. It is a copy of the complete signal of the station.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Echo {
    /// The delay in samples of the receiver. At 2.4 MS/s, 12 samples are 5 µs.
    pub delay: usize,
    /// The amplitude, compared with that of the direct wave.
    pub amplitude: f64,
    /// The phase, compared with the direct wave, at the frequency of the carrier.
    /// The unit is one turn.
    pub turns: f64,
}

/// One FM station.
#[derive(Clone, Debug, PartialEq)]
pub struct Station {
    /// The frequency of the carrier in Hz.
    pub carrier_hz: f64,
    /// The level in dB. At 0 dB, the I and Q values just reach the limits of
    /// the converter.
    pub level_db: f64,
    /// The multiplex signal. A station without tones is a clean carrier.
    pub tones: Vec<Tone>,
    /// The RDS signal, and the other streams of RDS2. They are also a part of the
    /// multiplex signal.
    pub rds: Vec<Rds>,
    /// The reflected waves. They start when the first sample arrives.
    pub echoes: Vec<Echo>,
}

/// A receiver, its errors, and the stations that it receives.
#[derive(Clone, Debug, PartialEq)]
pub struct Radio {
    /// The centre that the receiver reports, in Hz.
    pub centre_hz: f64,
    /// The sample rate that the receiver reports, in Hz.
    pub sample_rate: f64,
    /// The error of the crystal in ppm. It changes the real centre and the real
    /// sample rate, but not the reported values.
    pub crystal_ppm: f64,
    /// Noise in I and in Q, as an rms value in steps of the converter.
    pub noise_steps: f64,
    /// A constant value that the receiver adds to I and Q, in steps.
    pub dc_steps: [f64; 2],
    /// The stations.
    pub stations: Vec<Station>,
    /// The start of the noise. The same number gives the same noise.
    pub seed: u64,
}

impl Radio {
    /// A source with `samples` samples, I and Q in turn, with 8 bits each.
    #[must_use]
    pub fn samples(&self, samples: u64) -> RadioSamples {
        let factor = 1.0 + self.crystal_ppm * 1e-6;
        let centre = self.centre_hz * factor;
        let rate = self.sample_rate * factor;
        RadioSamples {
            stations: self
                .stations
                .iter()
                .map(|station| StationState {
                    amplitude: 127.5 * 10_f64.powf(station.level_db / 20.0),
                    carrier: Turn::new((station.carrier_hz - centre) / rate),
                    tones: station
                        .tones
                        .iter()
                        .map(|tone| {
                            let index = tone.deviation_hz / tone.frequency_hz;
                            (index, Turn::new(tone.frequency_hz / rate))
                        })
                        .collect(),
                    rds: station
                        .rds
                        .iter()
                        .map(|rds| RdsPhase::new(rds, rate))
                        .collect(),
                    echoes: station
                        .echoes
                        .iter()
                        .map(|echo| {
                            // The delay also turns the carrier. This corrects it.
                            let turns = (station.carrier_hz - centre) / rate * echo.delay as f64;
                            Echo {
                                turns: (echo.turns + turns).fract(),
                                ..*echo
                            }
                        })
                        .collect(),
                    phases: VecDeque::new(),
                })
                .collect(),
            noise_steps: self.noise_steps,
            dc_steps: self.dc_steps,
            random: Random(self.seed),
            remaining: samples,
            half: None,
        }
    }
}

/// The samples of a [`Radio`]. Read the bytes with [`Read`].
#[derive(Clone, Debug)]
pub struct RadioSamples {
    stations: Vec<StationState>,
    noise_steps: f64,
    dc_steps: [f64; 2],
    random: Random,
    remaining: u64,
    /// The Q value, if the last read operation stopped after the I value.
    half: Option<u8>,
}

#[derive(Clone, Debug)]
struct StationState {
    amplitude: f64,
    carrier: Turn,
    /// The modulation index and the phase of each tone.
    tones: Vec<(f64, Turn)>,
    rds: Vec<RdsPhase>,
    echoes: Vec<Echo>,
    /// The phases that the echoes need. The first one is the newest.
    phases: VecDeque<f64>,
}

/// The sum of the RDS signal. It has the phase of the carrier that this signal
/// causes.
#[derive(Clone, Debug)]
struct RdsPhase {
    samples: RdsSamples,
    factor: f64,
    sum: f64,
}

impl RdsPhase {
    fn new(rds: &Rds, rate: f64) -> Self {
        // A sum of samples is not the exact integral. For a narrow band, one
        // factor corrects this.
        let angle = PI * rds.subcarrier_hz / rate;
        Self {
            samples: RdsSamples::new(rds, rate),
            factor: TAU / rate * angle.sin() / angle,
            sum: 0.0,
        }
    }

    fn next(&mut self) -> f64 {
        // The mean of the sums before and after the sample has its exact time.
        let half = self.samples.next_sample() * self.factor / 2.0;
        self.sum += half;
        let phase = self.sum;
        self.sum += half;
        phase
    }
}

impl RadioSamples {
    fn next_sample(&mut self) -> [u8; 2] {
        let [mut i, mut q] = self.dc_steps;
        for station in &mut self.stations {
            let mut phase = station.carrier.next();
            for (index, tone) in &mut station.tones {
                // The integral of a deviation of cos(x) is sin(x).
                phase += *index * tone.next().sin();
            }
            for rds in &mut station.rds {
                phase += rds.next();
            }
            let (sin, cos) = phase.sin_cos();
            i += station.amplitude * cos;
            q += station.amplitude * sin;
            if let Some(longest) = station.echoes.iter().map(|echo| echo.delay).max() {
                station.phases.truncate(longest);
                station.phases.push_front(phase);
            }
            for echo in &station.echoes {
                if let Some(phase) = station.phases.get(echo.delay) {
                    let (sin, cos) = (phase + TAU * echo.turns).sin_cos();
                    i += station.amplitude * echo.amplitude * cos;
                    q += station.amplitude * echo.amplitude * sin;
                }
            }
        }
        if self.noise_steps > 0.0 {
            let [a, b] = self.random.normal_pair();
            i += self.noise_steps * a;
            q += self.noise_steps * b;
        }
        // The conversion to u8 also applies the limits 0 and 255.
        [i, q].map(|value| (value + 127.5).round() as u8)
    }
}

impl Read for RadioSamples {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut length = 0;
        while length < buffer.len() {
            if let Some(q) = self.half.take() {
                buffer[length] = q;
            } else if self.remaining > 0 {
                self.remaining -= 1;
                let [i, q] = self.next_sample();
                buffer[length] = i;
                self.half = Some(q);
            } else {
                break;
            }
            length += 1;
        }
        Ok(length)
    }
}

/// A phase as a whole number, where 2^64 is one full turn.
///
/// The sum has no rounding error, so it does not drift in a long signal. The
/// step of the frequency is less than 0.001 Hz at 2.4 MS/s.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turn {
    phase: u64,
    step: u64,
}

impl Turn {
    fn new(turns_per_sample: f64) -> Self {
        Self::with_phase(turns_per_sample, 0.0)
    }

    /// Starts with a phase in turns.
    pub(crate) fn with_phase(turns_per_sample: f64, phase: f64) -> Self {
        let whole = |turns: f64| ((turns - turns.floor()) * 2_f64.powi(64)) as u64;
        Self {
            phase: whole(phase),
            step: whole(turns_per_sample),
        }
    }

    /// The phase in turns. It is less than 1.
    pub(crate) fn turns(self) -> f64 {
        // Only 53 bits, so that the result is never rounded up to 1.
        (self.phase >> 11) as f64 / 2_f64.powi(53)
    }

    /// One step.
    pub(crate) fn advance(&mut self) {
        self.phase = self.phase.wrapping_add(self.step);
    }

    /// The phase in radians, and then one step.
    fn next(&mut self) -> f64 {
        let phase = self.phase as f64 * (TAU / 2_f64.powi(64));
        self.advance();
        phase
    }
}

/// The SplitMix64 generator. It is only for tests, not for security.
#[derive(Clone, Copy, Debug)]
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    }

    /// A value from 0 to 1, but never 0.
    fn unit(&mut self) -> f64 {
        ((self.next() >> 11) + 1) as f64 / 2_f64.powi(53)
    }

    /// Two independent values with a normal distribution and an rms value of 1
    /// (the Box-Muller method).
    fn normal_pair(&mut self) -> [f64; 2] {
        let radius = (-2.0 * self.unit().ln()).sqrt();
        let (sin, cos) = (TAU * self.unit()).sin_cos();
        [radius * cos, radius * sin]
    }
}

#[cfg(test)]
mod tests {
    use super::{Echo, Radio, Station, Tone};
    use std::f64::consts::TAU;
    use std::io::Read;

    const RATE: f64 = 2.4e6;

    fn radio(stations: Vec<Station>) -> Radio {
        Radio {
            centre_hz: 105.1e6,
            sample_rate: RATE,
            crystal_ppm: 0.0,
            noise_steps: 0.0,
            dc_steps: [0.0; 2],
            stations,
            seed: 1,
        }
    }

    fn station(level_db: f64, tones: Vec<Tone>) -> Station {
        Station {
            carrier_hz: 104.5e6,
            level_db,
            tones,
            rds: vec![],
            echoes: vec![],
        }
    }

    /// A carrier that uses all the values of the converter. At exactly one
    /// quarter of the sample rate, it would use only four points.
    fn off_grid(level_db: f64) -> Station {
        Station {
            carrier_hz: 104.456_789e6,
            ..station(level_db, vec![])
        }
    }

    fn read(radio: &Radio, samples: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        radio.samples(samples).read_to_end(&mut bytes).unwrap();
        bytes
    }

    fn centred(bytes: &[u8]) -> Vec<[f64; 2]> {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| [f64::from(pair[0]) - 127.5, f64::from(pair[1]) - 127.5])
            .collect()
    }

    /// The frequency between each two samples, in Hz.
    fn demodulate(samples: &[[f64; 2]]) -> Vec<f64> {
        samples
            .windows(2)
            .map(|pair| {
                let ([a, b], [c, d]) = (pair[0], pair[1]);
                (a * d - b * c).atan2(a * c + b * d) / TAU * RATE
            })
            .collect()
    }

    fn mean(values: impl ExactSizeIterator<Item = f64>) -> f64 {
        let length = values.len() as f64;
        values.sum::<f64>() / length
    }

    #[test]
    fn the_carrier_and_the_deviation_are_correct() {
        let tone = Tone {
            frequency_hz: 10e3,
            deviation_hz: 75e3,
        };
        // 100 full periods of the tone.
        let bytes = read(&radio(vec![station(-1.0, vec![tone])]), 24_001);
        let frequency = demodulate(&centred(&bytes));
        assert!((mean(frequency.iter().copied()) + 600e3).abs() < 2.0);
        // The part of the frequency that follows the tone.
        let cos = frequency.iter().enumerate().map(|(n, f)| {
            let phase = TAU * 10e3 * (n as f64 + 0.5) / RATE;
            2.0 * f * phase.cos()
        });
        assert!((mean(cos) - 75e3).abs() < 20.0);
    }

    #[test]
    fn a_slow_crystal_makes_the_station_too_high() {
        let mut radio = radio(vec![station(-1.0, vec![])]);
        radio.crystal_ppm = -100.0;
        let frequency = demodulate(&centred(&read(&radio, 240_001)));
        // The real offset, seen with the reported sample rate.
        let expected = (104.5e6 - 105.1e6 * 0.9999) / 0.9999;
        assert!((mean(frequency.iter().copied()) - expected).abs() < 1.0);
    }

    #[test]
    fn the_level_the_noise_and_the_constant_value_are_correct() {
        // Without noise, the steps of the converter change the level a little.
        let mut weak = radio(vec![off_grid(-13.7)]);
        weak.noise_steps = 0.5;
        let samples = centred(&read(&weak, 240_000));
        // The noise and the steps of the converter in I and Q.
        let added = 2.0 * (0.25 + 1.0 / 12.0);
        let power = mean(samples.iter().map(|[i, q]| i * i + q * q)) - added;
        let level = 10.0 * (power / 127.5_f64.powi(2)).log10();
        assert!((level + 13.7).abs() < 0.002, "{level}");

        let mut radio = radio(vec![]);
        radio.noise_steps = 3.0;
        radio.dc_steps = [0.25, -1.5];
        let samples = centred(&read(&radio, 240_000));
        for (part, dc) in radio.dc_steps.into_iter().enumerate() {
            let average = mean(samples.iter().map(|s| s[part]));
            assert!((average - dc).abs() < 0.03, "{average}");
            let variance = mean(samples.iter().map(|s| (s[part] - average).powi(2)));
            // The steps of the converter add 1/12.
            assert!((variance - 9.0 - 1.0 / 12.0).abs() < 0.15, "{variance}");
        }
    }

    #[test]
    fn an_echo_changes_the_level_of_each_frequency() {
        let echo = Echo {
            delay: 12,
            amplitude: 0.1,
            turns: 0.15,
        };
        for distance_hz in [0.0, 43_211.0, -70e3] {
            let mut station = station(-3.0, vec![]);
            // The phase is that of the carrier, and not that of this frequency.
            station.carrier_hz += distance_hz;
            station.echoes = vec![Echo {
                turns: echo.turns - distance_hz / RATE * echo.delay as f64,
                ..echo
            }];
            let mut radio = radio(vec![station]);
            radio.noise_steps = 0.5;
            let samples = &centred(&read(&radio, 240_000))[12..];
            let power =
                mean(samples.iter().map(|[i, q]| i * i + q * q)) - 2.0 * (0.25 + 1.0 / 12.0);
            let level = (power / 127.5_f64.powi(2)).sqrt() / 10_f64.powf(-3.0 / 20.0);
            // The direct wave has the amplitude 1.
            let angle = TAU * (0.15 - distance_hz * 5e-6);
            let expected = (1.0 + 0.1 * angle.cos()).hypot(0.1 * angle.sin());
            assert!(
                (level - expected).abs() < 2e-4,
                "{distance_hz}: {level} {expected}"
            );
        }
    }

    #[test]
    fn a_strong_station_reaches_the_limits() {
        let bytes = read(&radio(vec![off_grid(20.0 * 2_f64.log10())]), 24_000);
        let limited = bytes.iter().filter(|&&x| x == 0 || x == 255).count();
        // At twice the level, two thirds of a sine are over the limit.
        let part = limited as f64 / bytes.len() as f64;
        assert!((part - 2.0 / 3.0).abs() < 0.01, "{part}");
    }

    #[test]
    fn small_reads_give_the_same_bytes() {
        let mut radio = radio(vec![station(-3.0, vec![])]);
        radio.noise_steps = 0.5;
        let expected = read(&radio, 1000);
        assert_eq!(expected.len(), 2000);
        let mut source = radio.samples(1000);
        let mut bytes = Vec::new();
        let mut part = [0; 7];
        loop {
            let length = source.read(&mut part).unwrap();
            if length == 0 {
                break;
            }
            bytes.extend_from_slice(&part[..length]);
        }
        assert_eq!(bytes, expected);
    }
}
