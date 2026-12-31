// SPDX-License-Identifier: AGPL-3.0-only

//! The output of sound, for listening only.
//!
//! The source and the output device have different clocks. Thus this module
//! sometimes makes a block of the device one frame shorter or longer. This is not
//! audible, but the samples are not exact. Do not use it for a measurement.
//!
//! [`OutputStream::write`] never waits. If the device is too slow, it discards
//! sound, so that listening never delays a measurement.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize};

use crate::{Device, Error, System};

/// The usual delay between the source and the device, as a part of a second.
const DELAY_DIVISOR: u32 = 5;
const SAMPLE_BYTES: usize = size_of::<f32>();

/// The settings for listening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputRequest {
    /// The name or the longer name of the output device, or `None` for the usual
    /// device of the user.
    pub device: Option<String>,
    /// The sample rate of the source in hertz. The sound system can convert it.
    pub rate_hz: u32,
    /// 1 or 2.
    pub channels: u16,
}

/// A sound system that can play sound.
pub trait SoundOutput {
    /// The output devices that are available now.
    fn outputs(&self) -> Result<Vec<Device>, Error>;

    /// Opens a device for listening.
    fn open_output(&self, request: &OutputRequest) -> Result<OutputStream, Error>;
}

/// An open output device. The device closes when this value goes out of scope.
pub struct OutputStream {
    system: System,
    shared: Arc<Shared>,
    /// Keeps the device open.
    device: Box<dyn OpenOutput>,
}

/// The part of a sound system that keeps an output open. The device must close
/// in `Drop`.
pub(crate) trait OpenOutput: Send {
    /// True if the sound system closed the output. A sound system that drops the
    /// [`Player`] at the end does not need it.
    fn is_ended(&self) -> bool {
        false
    }
}

impl OutputStream {
    /// Puts together a stream from the parts of a sound system.
    pub(crate) fn new(system: System, sender: Sender, device: Box<dyn OpenOutput>) -> Self {
        Self {
            system,
            shared: sender.0,
            device,
        }
    }

    /// The sound system.
    pub fn system(&self) -> System {
        self.system
    }

    /// Gives samples to the device, frame after frame. Full scale is 1.0, and
    /// louder samples are limited to it. The result is the number of frames that
    /// did not have room, and nobody hears them.
    pub fn write(&mut self, samples: &[f32]) -> usize {
        self.shared.write(samples)
    }

    /// True if the device does not play any more, for example after its removal.
    /// Then open the output again.
    pub fn is_ended(&self) -> bool {
        self.shared.ended.load(Relaxed) || self.device.is_ended()
    }
}

impl fmt::Debug for OutputStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutputStream")
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// The memory between the source and the thread of the device. The counters are
/// in frames and never go back to zero.
struct Shared {
    samples: Vec<AtomicU32>,
    channels: usize,
    /// The number of frames that the memory has when the clocks agree. The
    /// memory has room for two times this number.
    usual: usize,
    written: AtomicUsize,
    read: AtomicUsize,
    ended: AtomicBool,
}

impl Shared {
    fn write(&self, samples: &[f32]) -> usize {
        let written = self.written.load(Relaxed);
        let room = 2 * self.usual - (written - self.read.load(Acquire));
        let frames = samples.len() / self.channels;
        let stored = frames.min(room);
        for (frame, values) in samples.chunks_exact(self.channels).take(stored).enumerate() {
            for (place, value) in self.frame(written + frame).iter().zip(values) {
                // A value that is not a number becomes silence.
                let value = if value.is_nan() { 0.0 } else { *value };
                place.store(value.clamp(-1.0, 1.0).to_bits(), Relaxed);
            }
        }
        self.written.store(written + stored, Release);
        frames - stored
    }

    fn frame(&self, position: usize) -> &[AtomicU32] {
        let start = position % (2 * self.usual) * self.channels;
        &self.samples[start..start + self.channels]
    }
}

/// The side for the source, until it is a part of an [`OutputStream`].
pub(crate) struct Sender(Arc<Shared>);

/// The side for the thread of the device. If it goes out of scope, the stream is
/// ended.
pub(crate) struct Player {
    shared: Arc<Shared>,
    /// False at the start and after a pause of the source, until the memory
    /// has the usual number of frames.
    playing: bool,
}

/// Makes the memory for the settings of the request.
pub(crate) fn playback(request: &OutputRequest) -> Result<(Sender, Player), Error> {
    if !(1..=2).contains(&request.channels) {
        return Err(Error::Channels {
            requested: request.channels,
            available: 2,
        });
    }
    let channels = usize::from(request.channels);
    let usual = (request.rate_hz / DELAY_DIVISOR).max(1) as usize;
    let count = usual.checked_mul(2 * channels).ok_or(Error::TooLarge)?;
    let shared = Arc::new(Shared {
        samples: (0..count).map(|_| AtomicU32::new(0)).collect(),
        channels,
        usual,
        written: AtomicUsize::new(0),
        read: AtomicUsize::new(0),
        ended: AtomicBool::new(false),
    });
    let player = Player {
        shared: Arc::clone(&shared),
        playing: false,
    };
    Ok((Sender(shared), player))
}

impl Player {
    /// Fills a block of the device with 32-bit floating point samples, frame after
    /// frame. If the source has no samples, it gives silence.
    ///
    /// The thread of the sound system can call it, because it does not wait or
    /// reserve memory.
    pub(crate) fn fill(&mut self, bytes: &mut [u8]) {
        let shared = &*self.shared;
        let frame_bytes = shared.channels * SAMPLE_BYTES;
        let frames = bytes.len() / frame_bytes;
        let read = shared.read.load(Relaxed);
        let level = shared.written.load(Acquire) - read;
        self.playing |= level >= shared.usual;

        // The clocks are different, so change the length by one frame if the level
        // is far from the usual one.
        let taken = if level > shared.usual + shared.usual / 2 {
            frames + 1
        } else if level < shared.usual / 2 && frames > 2 {
            frames - 1
        } else {
            frames
        };
        if level < taken {
            self.playing = false;
        }
        if !self.playing || frames == 0 {
            bytes.fill(0);
            return;
        }

        for (number, places) in bytes.chunks_exact_mut(frame_bytes).enumerate() {
            // The position between two frames of the source. The first and the
            // last frame of the block are always exact.
            let numerator = number * (taken - 1);
            let divisor = (frames - 1).max(1);
            let first = shared.frame(read + numerator / divisor);
            let rest = numerator % divisor;
            let second = shared.frame(read + numerator / divisor + usize::from(rest != 0));
            let part = rest as f32 / divisor as f32;
            let places = places.as_chunks_mut::<SAMPLE_BYTES>().0;
            for (place, (a, b)) in places.iter_mut().zip(first.iter().zip(second)) {
                let a = f32::from_bits(a.load(Relaxed));
                let b = f32::from_bits(b.load(Relaxed));
                *place = (a + (b - a) * part).to_le_bytes();
            }
        }
        shared.read.store(read + taken, Release);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.ended.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: usize = 200;

    struct NoDevice;

    impl OpenOutput for NoDevice {}

    fn pair(channels: u16) -> (OutputStream, Player) {
        let request = OutputRequest {
            device: None,
            rate_hz: 1000,
            channels,
        };
        let (sender, player) = playback(&request).unwrap();
        (
            OutputStream::new(System::Simulated, sender, Box::new(NoDevice)),
            player,
        )
    }

    fn fill(player: &mut Player, frames: usize) -> Vec<f32> {
        let mut bytes = vec![0xFF; frames * player.shared.channels * SAMPLE_BYTES];
        player.fill(&mut bytes);
        let samples = bytes.as_chunks().0.iter();
        samples.map(|bytes| f32::from_le_bytes(*bytes)).collect()
    }

    /// The value of each frame is its number, as a part of full scale.
    fn ramp(first: usize, frames: usize) -> Vec<f32> {
        (first..first + frames)
            .map(|frame| frame as f32 / 65_536.0)
            .collect()
    }

    #[test]
    fn gives_exact_samples_while_the_level_is_usual() {
        let (mut stream, mut player) = pair(2);
        assert_eq!(fill(&mut player, 10), [0.0; 20]);
        // The two values of a frame are different.
        let samples = ramp(1, 2 * 5000);
        let mut played = Vec::new();
        let (first, rest) = samples.split_at(2 * USUAL);
        assert_eq!(stream.write(first), 0);
        for block in rest.chunks(2 * 50) {
            played.extend(fill(&mut player, 50));
            assert_eq!(stream.write(block), 0);
        }
        assert_eq!(played, samples[..played.len()]);
    }

    #[test]
    fn starts_with_a_reserve_and_gives_silence_after_a_pause() {
        let (mut stream, mut player) = pair(1);
        stream.write(&ramp(1, USUAL - 1));
        assert_eq!(fill(&mut player, 10), [0.0; 10]);
        stream.write(&ramp(USUAL, 1));
        assert_eq!(fill(&mut player, 10), ramp(1, 10));
        // The source stops. After the last samples, there is only silence.
        while fill(&mut player, 50) != [0.0; 50] {}
        stream.write(&ramp(1, 10));
        assert_eq!(fill(&mut player, 10), [0.0; 10]);
    }

    #[test]
    fn a_slow_device_never_delays_the_source() {
        let (mut stream, _player) = pair(1);
        assert_eq!(stream.write(&ramp(0, 150)), 0);
        assert_eq!(stream.write(&ramp(0, 300)), 50);
        assert_eq!(stream.write(&ramp(0, 10)), 10);
    }

    /// The source has a clock with an error of 1 %. This is much more than usual.
    #[test]
    fn follows_a_different_clock_without_a_pause_or_a_jump() {
        for source_frames in [99, 101] {
            let (mut stream, mut player) = pair(1);
            stream.write(&ramp(1, USUAL));
            let mut position = 1 + USUAL;
            let mut last = 0.0;
            for _ in 0..500 {
                assert_eq!(stream.write(&ramp(position, source_frames)), 0);
                position += source_frames;
                for sample in fill(&mut player, 100) {
                    let step = (sample - last) * 65_536.0;
                    assert!((0.9..1.1).contains(&step), "{step}");
                    last = sample;
                }
            }
        }
    }

    #[test]
    fn limits_the_level() {
        let (mut stream, mut player) = pair(1);
        let mut samples = vec![0.0; USUAL];
        samples[..5].copy_from_slice(&[f32::NAN, f32::INFINITY, -3.0, 0.5, -1.0]);
        stream.write(&samples);
        assert_eq!(fill(&mut player, 5), [0.0, 1.0, -1.0, 0.5, -1.0]);
    }

    #[test]
    fn tells_the_end_and_refuses_too_many_channels() {
        let (stream, player) = pair(1);
        assert!(!stream.is_ended());
        drop(player);
        assert!(stream.is_ended());
        let request = OutputRequest {
            device: None,
            rate_hz: 48_000,
            channels: 3,
        };
        assert!(playback(&request).is_err());
    }
}
