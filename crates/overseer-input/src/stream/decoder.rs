// SPDX-License-Identifier: AGPL-3.0-only

//! From the data of a stream to samples.

use std::fmt;

use overseer_aac_sys as aac;
pub use overseer_aac_sys::Position;

use super::format::{adts, loas};
use super::frames::Frames;
use super::{Format, Interruption, Title, flac, ogg, opus};
use crate::mp3;

/// The decoder finds the format in this number of bytes, or not at all.
const SEARCH: usize = 64 * 1024;

/// After an interruption, AAC frames contain the audio of the frames before them.
/// This number of output frames is not correct. The document streams.md
/// describes the test.
const AAC_SETTLING: u32 = 3;

/// With HE-AAC, the decoder must wait for the data of the high frequencies and of
/// the stereo image, which is not in each frame. This is approximately 1 s.
const HE_AAC_SETTLING: u32 = 24;

/// The samples of one frame.
#[derive(Clone, Copy, Debug)]
pub struct Audio<'a> {
    /// The interleaved samples. Full scale is 1.0, and a sample can be above it.
    pub samples: &'a [f32],
    /// The sample rate, in Hz.
    pub sample_rate: u32,
    /// The number of channels. If there are two, the left one is the first.
    pub channels: usize,
    /// The name of the codec, for example `HE-AAC`.
    pub codec: &'static str,
    /// The bit rate that the frame declares, in kbit/s. Only MP3 has it.
    pub bit_rate: Option<u32>,
    /// The number of bits of each sample. Only FLAC has it.
    pub bits: Option<u32>,
    /// If there is a value, do not measure the samples.
    pub interruption: Option<Interruption>,
    pub(super) positions: [Position; 8],
}

impl Audio<'_> {
    /// The position of a channel.
    pub fn position(&self, channel: usize) -> Position {
        self.positions
            .get(channel)
            .copied()
            .unwrap_or(Position::Other)
    }

    /// The duration, in seconds.
    pub fn seconds(&self) -> f64 {
        (self.samples.len() / self.channels) as f64 / f64::from(self.sample_rate)
    }
}

/// The reason why there are no samples. The result of each audio measurement is
/// "Not measured".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotDecoded {
    /// overseer does not support this format.
    Format(Format),
    /// The stream is AAC, and there is no AAC library.
    NoAacLibrary,
    /// The decoder refuses the stream, or it has an internal error.
    Decoder(String),
}

impl fmt::Display for NotDecoded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Format(Format::Unknown) => f.write_str("the data has no known audio format"),
            Self::Format(format) => write!(f, "overseer does not support {format} yet"),
            Self::NoAacLibrary => f.write_str("the stream is AAC, and there is no AAC library"),
            Self::Decoder(reason) => f.write_str(reason),
        }
    }
}

/// A result of the decoder.
#[derive(Clone, Debug)]
pub enum Output<'a> {
    /// The format of the data. It comes at the start of each connection. An Ogg
    /// stream can also change its format later.
    Format(Format),
    /// The title of a song, from an Ogg or FLAC stream. It belongs to the
    /// samples after it. The other formats have their titles in the events of
    /// the reader.
    Title(Title),
    /// Some samples.
    Audio(Audio<'a>),
    /// There are no samples until the next format.
    NotDecoded(NotDecoded),
}

enum State {
    /// The data until the format is known.
    Search(Vec<u8>),
    Mp3(Box<mp3::Decoder>),
    Aac(Aac),
    Flac(Box<flac::Decoder>),
    Ogg(Box<Ogg>),
    /// The data has no use.
    NotDecoded,
}

/// The AAC decoder, and its state after an interruption.
struct Aac {
    library: aac::Library,
    format: aac::Format<'static>,
    decoder: aac::Decoder,
    /// Finds the complete frames. The library does not tell if it ignores data.
    frames: Frames,
    interruption: Option<Interruption>,
    /// The remaining frames that are not correct.
    settling: u32,
    /// The codec, the sample rates and the numbers of channels.
    last: Option<(&'static str, [u32; 4])>,
}

impl Aac {
    fn open(library: aac::Library, format: aac::Format<'static>) -> Result<Self, String> {
        Ok(Self {
            decoder: library.decoder(format).map_err(|error| error.to_string())?,
            library,
            format,
            frames: Frames::new(match format {
                aac::Format::Loas => loas,
                _ => adts,
            }),
            interruption: Some(Interruption::Start),
            settling: AAC_SETTLING,
            last: None,
        })
    }

    fn interrupt(&mut self, reason: Interruption) {
        // Before the first correct frame, the reason stays the start.
        if self.interruption != Some(Interruption::Start) {
            self.interruption = Some(reason);
        }
        self.settling = self.settling.max(AAC_SETTLING);
    }

    fn decode(&mut self, data: &[u8], give: &mut impl FnMut(Audio<'_>)) -> Result<(), String> {
        self.frames.add(data);
        while let Some((frame, lost)) = self.frames.next() {
            if lost {
                self.interrupt(Interruption::Lost);
            }
            self.decode_frame(&frame, give)?;
        }
        Ok(())
    }

    fn decode_frame(
        &mut self,
        mut data: &[u8],
        give: &mut impl FnMut(Audio<'_>),
    ) -> Result<(), String> {
        loop {
            let (output, used) = match self.decoder.decode(data) {
                Ok(result) => result,
                // Damaged data can look like a type that the decoder refuses.
                Err(_) => {
                    self.decoder = self
                        .library
                        .decoder(self.format)
                        .map_err(|error| error.to_string())?;
                    self.interrupt(Interruption::Damaged);
                    self.last = None;
                    return Ok(());
                }
            };
            data = &data[used..];
            let frame = match output {
                aac::Output::NeedData => return Ok(()),
                aac::Output::NoSync => {
                    self.interrupt(Interruption::Damaged);
                    continue;
                }
                aac::Output::Frame(frame) => frame,
            };
            let format = (
                frame.codec(),
                [
                    frame.sample_rate(),
                    frame.channels() as u32,
                    frame.core_sample_rate(),
                    frame.core_channels(),
                ],
            );
            let (change, replaced) = (self.last != Some(format), frame.replaced);
            if change || replaced {
                // The same as in `interrupt`, which cannot operate here, because
                // the frame belongs to the decoder.
                let high = self.last.is_none() && frame.codec().starts_with("HE-AAC");
                let settling = if high { HE_AAC_SETTLING } else { AAC_SETTLING };
                self.settling = self.settling.max(settling);
                self.last = Some(format);
                if replaced && self.interruption != Some(Interruption::Start) {
                    self.interruption = Some(Interruption::Damaged);
                } else if self.interruption.is_none() {
                    self.interruption = Some(Interruption::NewFormat);
                }
            }
            if self.settling == 0 {
                self.interruption = None;
            } else if !replaced {
                self.settling -= 1;
            }
            give(Audio {
                samples: frame.samples,
                sample_rate: frame.sample_rate(),
                channels: frame.channels(),
                codec: frame.codec(),
                bit_rate: None,
                bits: None,
                interruption: self.interruption,
                positions: std::array::from_fn(|channel| frame.position(channel)),
            });
        }
    }
}

/// The reason after one more interruption. Before the first correct samples, the
/// start stays the reason. Damaged data is the reason of the loss after it.
pub(super) fn later(before: Option<Interruption>, reason: Interruption) -> Option<Interruption> {
    match before {
        Some(Interruption::Start | Interruption::Damaged) => before,
        _ => Some(reason),
    }
}

/// The codec of the current Ogg stream.
#[derive(Debug)]
enum Codec {
    /// There was no start of a stream, or its codec is not known.
    None,
    Opus(opus::Decoder),
    Flac(flac::OggDecoder),
    /// The reason is already known to the program.
    NotDecoded,
}

/// The streams in Ogg data. Many stations start a new one for each song.
#[derive(Debug)]
struct Ogg {
    reader: ogg::Reader,
    format: Format,
    codec: Codec,
    /// The last stream had a correct end, so that the next one continues it.
    ended: bool,
}

impl Ogg {
    /// `format` is the format that the program already knows.
    fn new(format: Format) -> Self {
        Self {
            reader: ogg::Reader::new(|packet| {
                matches!(Format::ogg_codec(packet), Format::OggOpus | Format::OggFlac)
            }),
            format,
            codec: Codec::None,
            ended: false,
        }
    }

    fn decode(&mut self, data: &[u8], give: &mut impl FnMut(Output<'_>)) {
        self.reader.add(data);
        while let Some(page) = self.reader.next() {
            if let Err(reason) = self.page(&page, give) {
                self.codec = Codec::NotDecoded;
                give(Output::NotDecoded(reason));
            }
        }
    }

    fn page(
        &mut self,
        page: &ogg::Page,
        give: &mut impl FnMut(Output<'_>),
    ) -> Result<(), NotDecoded> {
        if page.start {
            self.start(page.packets.first().map_or(&[], Vec::as_slice), give)?;
        }
        self.ended = page.end;
        for packet in &page.packets {
            let tags = match &self.codec {
                Codec::Opus(opus) => opus.tags(packet),
                Codec::Flac(flac) => flac.tags(packet),
                Codec::None | Codec::NotDecoded => None,
            };
            if let Some(title) = tags.and_then(Title::from_tags) {
                give(Output::Title(title));
            }
        }
        let mut audio = |audio: Audio<'_>| give(Output::Audio(audio));
        match &mut self.codec {
            Codec::Opus(opus) => opus.decode(page, &mut audio),
            Codec::Flac(flac) => flac.decode(page, &mut audio),
            // The first page can belong to a stream without audio.
            Codec::None if !page.start => return Err(NotDecoded::Format(self.format)),
            Codec::None | Codec::NotDecoded => Ok(()),
        }
        .map_err(NotDecoded::Decoder)
    }

    /// Opens the decoder for a new stream.
    fn start(
        &mut self,
        packet: &[u8],
        give: &mut impl FnMut(Output<'_>),
    ) -> Result<(), NotDecoded> {
        let interruption = match self.codec {
            Codec::None | Codec::NotDecoded => Some(Interruption::Start),
            // Samples can be missing at the end of the stream before.
            _ if !self.ended => Some(Interruption::Lost),
            _ => None,
        };
        let format = Format::ogg_codec(packet);
        if format != self.format {
            self.format = format;
            give(Output::Format(format));
        }
        self.codec = match format {
            Format::OggOpus => opus::Decoder::new(packet, interruption).map(Codec::Opus),
            Format::OggFlac => flac::OggDecoder::new(packet, interruption).map(Codec::Flac),
            _ => Ok(Codec::None),
        }
        .map_err(NotDecoded::Decoder)?;
        Ok(())
    }
}

/// Decodes one stream.
pub struct Decoder {
    library: Option<aac::Library>,
    declared: Option<Format>,
    state: State,
    /// The sample rate and the channels of the last samples.
    last: Option<(u32, usize)>,
    /// This connection gave no correct samples yet, but an earlier one did.
    continues: bool,
}

impl fmt::Debug for Decoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Decoder").finish_non_exhaustive()
    }
}

impl Decoder {
    /// Prepares the decoder. The AAC library is optional, and only the user can
    /// supply it. Test a new library file in a separate process first.
    pub fn new(library: Option<aac::Library>) -> Self {
        Self {
            library,
            declared: None,
            state: State::Search(Vec::new()),
            last: None,
            continues: false,
        }
    }

    /// Call this for each new connection, before its data. `declared` is the
    /// type that the server declares.
    pub fn connected(&mut self, declared: Option<&str>) {
        self.declared = declared.and_then(Format::declared);
        self.state = State::Search(Vec::new());
        self.continues = self.last.is_some();
    }

    /// Decodes the audio data, and gives each result to `on_output`.
    pub fn decode(&mut self, data: &[u8], mut on_output: impl FnMut(Output<'_>)) {
        let found;
        let mut data = data;
        if let State::Search(buffer) = &mut self.state {
            buffer.extend_from_slice(data);
            let format = match Format::find(buffer) {
                Some(format) => format,
                None if buffer.len() < SEARCH => return,
                // The decoders can find some frames that this search does not
                // find, for example MP3 with a free bit rate.
                None => self.declared.unwrap_or(Format::Unknown),
            };
            found = std::mem::take(buffer);
            data = &found;
            on_output(Output::Format(format));
            self.state = match self.open(format) {
                Ok(state) => state,
                Err(reason) => {
                    on_output(Output::NotDecoded(reason));
                    State::NotDecoded
                }
            };
        }
        let (last, continues) = (&mut self.last, &mut self.continues);
        let mut give = |output: Output<'_>| {
            let Output::Audio(mut audio) = output else {
                on_output(output);
                return;
            };
            let format = (audio.sample_rate, audio.channels);
            if *continues {
                match audio.interruption {
                    // For this connection it is the start, but not for the stream.
                    Some(Interruption::Start) if *last == Some(format) => {
                        audio.interruption = Some(Interruption::Lost);
                    }
                    Some(Interruption::Start) => {
                        audio.interruption = Some(Interruption::NewFormat);
                    }
                    _ => *continues = false,
                }
            }
            if !*continues {
                *last = Some(format);
            }
            on_output(Output::Audio(audio));
        };
        let result = match &mut self.state {
            State::Search(_) | State::NotDecoded => Ok(()),
            State::Mp3(decoder) => {
                decode_mp3(decoder, data, &mut |audio| give(Output::Audio(audio)))
            }
            State::Aac(aac) => aac.decode(data, &mut |audio| give(Output::Audio(audio))),
            State::Flac(flac) => flac.decode(data, |found| match found {
                flac::Found::Audio(audio) => give(Output::Audio(audio)),
                flac::Found::Tags(tags) => {
                    if let Some(title) = Title::from_tags(tags) {
                        give(Output::Title(title));
                    }
                }
            }),
            State::Ogg(ogg) => {
                ogg.decode(data, &mut give);
                Ok(())
            }
        };
        if let Err(reason) = result {
            self.state = State::NotDecoded;
            on_output(Output::NotDecoded(NotDecoded::Decoder(reason)));
        }
    }

    fn open(&self, format: Format) -> Result<State, NotDecoded> {
        let format = match format {
            Format::Mp3 => {
                return mp3::Decoder::new()
                    .map(|decoder| State::Mp3(Box::new(decoder)))
                    .map_err(|error| NotDecoded::Decoder(error.to_string()));
            }
            Format::Adts => aac::Format::Adts,
            Format::Loas => aac::Format::Loas,
            Format::Flac => return Ok(State::Flac(Box::new(flac::Decoder::new()))),
            Format::OggOpus | Format::OggFlac | Format::OggVorbis | Format::Ogg => {
                return Ok(State::Ogg(Box::new(Ogg::new(format))));
            }
            format => return Err(NotDecoded::Format(format)),
        };
        let library = self.library.clone().ok_or(NotDecoded::NoAacLibrary)?;
        Aac::open(library, format)
            .map(State::Aac)
            .map_err(NotDecoded::Decoder)
    }
}

fn decode_mp3(
    decoder: &mut mp3::Decoder,
    mut data: &[u8],
    give: &mut impl FnMut(Audio<'_>),
) -> Result<(), String> {
    loop {
        let (output, used) = decoder.decode(data).map_err(|error| error.to_string())?;
        data = &data[used..];
        match output {
            mp3::Output::Frame(frame) => give(Audio {
                samples: frame.samples,
                sample_rate: frame.sample_rate(),
                channels: frame.channels(),
                codec: "MP3",
                bit_rate: frame.bit_rate(),
                bits: None,
                interruption: frame.interruption,
                positions: [Position::Front; 8],
            }),
            mp3::Output::NoSync => {}
            mp3::Output::NeedData => return Ok(()),
        }
    }
}
