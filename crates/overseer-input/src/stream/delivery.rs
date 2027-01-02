// SPDX-License-Identifier: AGPL-3.0-only

//! The speed of the server.

use std::time::{Duration, Instant};

/// Compares the audio that arrived with the time that passed, for one
/// connection.
///
/// A player starts to play some time after the first data. If it waits for
/// [`Delivery::necessary_wait`], it plays without a stop.
#[derive(Clone, Copy, Debug, Default)]
pub struct Delivery {
    first: Option<Instant>,
    last: Option<Instant>,
    /// The seconds of audio that arrived.
    audio: f64,
    /// The smallest difference between the audio and the time.
    smallest: f64,
    longest_gap: Duration,
}

impl Delivery {
    /// Adds the data that arrived at this moment, with its audio in seconds. Call
    /// it also with 0 at the end of the connection, so that a stop of the data
    /// has an effect.
    pub fn add(&mut self, at: Instant, seconds: f64) {
        let first = *self.first.get_or_insert(at);
        let played = at.saturating_duration_since(first).as_secs_f64();
        // Immediately before this data, the player needs all the time until now.
        self.smallest = self.smallest.min(self.audio - played);
        if let Some(last) = self.last.replace(at) {
            self.longest_gap = self.longest_gap.max(at.saturating_duration_since(last));
        }
        self.audio += seconds;
    }

    /// The audio that arrived, in seconds.
    pub fn audio(&self) -> f64 {
        self.audio
    }

    /// The time from the first to the last data.
    pub fn time(&self) -> Duration {
        match (self.first, self.last) {
            (Some(first), Some(last)) => last.saturating_duration_since(first),
            _ => Duration::ZERO,
        }
    }

    /// How much more audio than time there is now, in seconds. Many servers send
    /// some seconds of audio at the start of a connection. If the value
    /// decreases all the time, the server is too slow.
    pub fn ahead(&self) -> f64 {
        self.audio - self.time().as_secs_f64()
    }

    /// The time that a player must wait after the first data, so that it does not
    /// stop later. The resolution is one block of the network.
    pub fn necessary_wait(&self) -> f64 {
        // The start value is 0, so that the result is not negative.
        0.0 - self.smallest
    }

    /// The longest time between two blocks of data.
    pub fn longest_gap(&self) -> Duration {
        self.longest_gap
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::Delivery;

    #[test]
    fn finds_a_slow_server() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut delivery = Delivery::default();
        assert_eq!(delivery.ahead(), 0.0);
        for (time, audio) in [(0, 2.0), (1, 1.0), (2, 1.0), (7, 1.0), (8, 1.0)] {
            delivery.add(at(time), audio);
        }
        // At 7 s, 4 s of audio were there.
        assert_eq!(delivery.necessary_wait(), 3.0);
        assert_eq!(delivery.longest_gap(), Duration::from_secs(5));
        assert_eq!((delivery.audio(), delivery.ahead()), (6.0, -2.0));
        delivery.add(at(20), 0.0);
        assert_eq!(delivery.necessary_wait(), 14.0);
        assert_eq!(delivery.time(), Duration::from_secs(20));
    }
}
