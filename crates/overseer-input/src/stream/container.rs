// SPDX-License-Identifier: AGPL-3.0-only

//! What the readers of MPEG-TS and MP4 find.

/// The type of the audio in a container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Coding {
    /// Each frame has a header, and the format comes from the data.
    Framed,
    /// AAC frames without headers. The value is the AudioSpecificConfig.
    Aac(Vec<u8>),
    /// FLAC frames. The value is the block STREAMINFO.
    Flac([u8; flac_sys::INFO]),
    /// Opus packets. The value is the header that Opus has in Ogg.
    Opus(Vec<u8>),
    /// A codec that overseer does not support. The value is its name.
    Other(String),
}

/// A part of a container.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// The audio starts, or its type changed.
    Codec(Coding),
    /// The time of the next data, in seconds.
    Time(f64),
    /// Audio data. For a codec without headers, this is one full frame.
    Data(Vec<u8>),
    /// An ID3 tag.
    Tag(Vec<u8>),
    /// Data is missing, or it is damaged.
    Lost,
}

/// The largest permitted difference between the time in the container and the
/// duration of the audio, in seconds. It must be longer than one frame, because
/// the decoder gives a frame some time after its data.
const DIFFERENCE: f64 = 0.1;

/// Compares the times in the container with the duration of the decoded audio.
/// Without this, the loss of full frames stays hidden.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    /// The last time, minus the duration of the audio before it.
    start: Option<f64>,
    audio: f64,
}

impl Clock {
    /// Adds decoded audio, in seconds.
    pub fn add(&mut self, seconds: f64) {
        self.audio += seconds;
    }

    /// Examines the next time. Gives `true` if audio is missing before it, or if
    /// the same audio comes two times.
    pub fn step(&mut self, time: f64) -> bool {
        if self.audio == 0.0 {
            return false;
        }
        // Only the last step counts, because two clocks are never the same.
        let start = time - self.audio;
        let last = self.start.replace(start);
        last.is_some_and(|last| (start - last).abs() > DIFFERENCE)
    }

    /// The next time has no relation to the last one.
    pub fn restart(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::Clock;

    #[test]
    fn finds_missing_audio() {
        let mut clock = Clock::default();
        // The decoder gives the first audio later.
        assert!(!clock.step(1000.0));
        assert!(!clock.step(1000.5));
        clock.add(0.96);
        // A difference of 50 parts in a million, for one day.
        for second in 1..86_400 {
            assert!(!clock.step(1000.0 + f64::from(second) * 1.000_05));
            clock.add(1.0);
        }
        assert!(clock.step(90_000.0));
        clock.add(1.0);
        assert!(!clock.step(90_001.0));
        clock.add(1.0);
        assert!(clock.step(90_001.0));
    }
}
