// SPDX-License-Identifier: AGPL-3.0-only

//! Compares the number of samples with the clock of the computer.

use std::time::{Duration, Instant};

/// The smallest loss that this check reports. Smaller values can come from the
/// time differences of the computer and from the crystal: 100 ppm are 2 ms
/// between the first and the last sample of two windows.
const SMALLEST_LOSS: f64 = 5e-3;

/// The shortest delay in this time shows the real position of the samples,
/// because the computer is not busy all the time.
const WINDOW: Duration = Duration::from_secs(10);

/// Finds a loss that nobody reported.
///
/// A block can come late, but never early. After a loss, all the blocks are
/// late. This check thus compares the shortest delay of each window with that
/// of the window before. It reports a loss up to 20 s after it occurred.
#[derive(Debug)]
pub struct SampleClock {
    sample_rate: f64,
    /// The time of the first block, and the number of samples after it.
    start: Option<Instant>,
    samples: u64,
    window: Option<Window>,
    /// The shortest delay of the last complete window.
    before: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct Window {
    start: Instant,
    shortest: f64,
}

impl SampleClock {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            sample_rate,
            start: None,
            samples: 0,
            window: None,
            before: None,
        }
    }

    /// Starts again after a loss with a known position.
    pub fn restart(&mut self) {
        *self = Self::new(self.sample_rate);
    }

    /// Adds one block. Returns true if samples were lost before now.
    pub fn finds_loss(&mut self, samples: usize, now: Instant) -> bool {
        let Some(start) = self.start else {
            // The time of a block is that of its last sample.
            self.start = Some(now);
            return false;
        };
        self.samples += samples as u64;
        let expected = self.samples as f64 / self.sample_rate;
        let delay = (now - start).as_secs_f64() - expected;
        let window = self.window.get_or_insert(Window {
            start: now,
            shortest: delay,
        });
        window.shortest = window.shortest.min(delay);
        if now - window.start < WINDOW {
            return false;
        }
        let shortest = window.shortest;
        self.window = None;
        let before = self.before.replace(shortest);
        before.is_some_and(|before| shortest - before > SMALLEST_LOSS)
    }
}

#[cfg(test)]
mod tests {
    use super::SampleClock;
    use std::time::{Duration, Instant};

    const RATE: f64 = 2.4e6;
    const BLOCK: usize = 65_536;

    /// Gives the blocks of 100 s. The dongle loses `loss` samples after 45 s.
    /// Returns the times of the reports in seconds.
    fn reports(ppm: f64, loss: f64) -> Vec<f64> {
        let mut clock = SampleClock::new(RATE);
        let start = Instant::now();
        let real_rate = RATE * (1.0 + ppm * 1e-6);
        let mut random = 1_u32;
        let mut reports = Vec::new();
        for block in 1..3600 {
            let mut time = f64::from(block) * BLOCK as f64 / real_rate;
            if time > 45.0 {
                time += loss / real_rate;
            }
            // Each block is late by up to 20 ms, and some by 300 ms.
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let mut late = f64::from(random >> 16) / 65536.0 * 0.02;
            if block % 100 == 0 {
                late += 0.3;
            }
            let now = start + Duration::from_secs_f64(time + late);
            if clock.finds_loss(BLOCK, now) {
                reports.push(time);
            }
        }
        reports
    }

    #[test]
    fn late_blocks_and_a_bad_crystal_are_not_a_loss() {
        for ppm in [-100.0, 0.0, 100.0] {
            assert!(reports(ppm, 0.0).is_empty());
        }
    }

    #[test]
    fn finds_a_loss_one_time() {
        for ppm in [-100.0, 0.0, 100.0] {
            // 24 000 samples are 10 ms.
            let found = reports(ppm, 24_000.0);
            assert_eq!(found.len(), 1, "{ppm} ppm: {found:?}");
            assert!((45.0..66.0).contains(&found[0]));
        }
    }
}
