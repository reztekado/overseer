// SPDX-License-Identifier: AGPL-3.0-only

//! From the data of a stream to samples.

use std::fmt;

use overseer_aac_sys as aac;
pub use overseer_aac_sys::Position;

use super::container::{Clock, Coding, Part};
use super::format::{adts, loas};
use super::frames::Frames;
use super::mp4::Mp4;
use super::ts::Ts;
use super::{Format, Interruption, Segment, Title, flac, id3, ogg, opus};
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
    /// overseer does not support this codec in a container. The value is its
    /// name.
    Codec(String),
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
            Self::Codec(name) => write!(f, "overseer does not support {name} in this stream"),
            Self::NoAacLibrary => f.write_str("the stream is AAC, and there is no AAC library"),
            Self::Decoder(reason) => f.write_str(reason),
        }
    }
}

/// A result of the decoder.
#[derive(Clone, Debug)]
pub enum Output<'a> {
    /// The format of the data. It comes at the start of each connection, and after
    /// each interruption between two HLS segments. An Ogg stream can also change
    /// its format later. In MPEG-TS, the format of the audio comes after that of
    /// the container.
    Format(Format),
    /// The title of a song, from Ogg, FLAC, MPEG-TS or MP4. It belongs to the
    /// samples after it. The other formats have their titles in the events of
    /// the reader.
    Title(Title),
    /// Some samples.
    Audio(Audio<'a>),
    /// There are no samples until the next format, or until the next HLS segment
    /// that is correct.
    NotDecoded(NotDecoded),
}

enum State {
    /// The data until the format is known.
    Search(Vec<u8>),
    Mp3(Box<mp3::Decoder>),
    Aac(Aac),
    Flac(Box<flac::Decoder>),
    /// FLAC frames from MP4.
    FlacFrames(Box<flac::Frames>),
    Ogg(Box<Ogg>),
    /// Opus packets from MP4.
    Opus(Box<opus::Decoder>),
    /// The data has no use, or the container did not tell the codec yet.
    NotDecoded,
}

impl State {
    /// Data is missing before the next data.
    fn interrupt(&mut self) -> Result<(), String> {
        match self {
            // FLAC and Ogg have numbers, so that the decoders find each loss.
            Self::Search(_) | Self::NotDecoded | Self::Flac(_) | Self::Ogg(_) => {}
            Self::FlacFrames(frames) => frames.interrupt(Interruption::Lost),
            Self::Opus(opus) => opus.interrupt(Interruption::Lost)?,
            Self::Mp3(decoder) => decoder.data_lost().map_err(|error| error.to_string())?,
            Self::Aac(aac) => aac.interrupt(Interruption::Lost),
        }
        Ok(())
    }
}

enum Container {
    Ts(Ts),
    Mp4(Mp4),
}

/// The form of an AAC stream.
enum Form {
    Adts,
    Loas,
    /// The value is the AudioSpecificConfig.
    Raw(Vec<u8>),
}

impl Form {
    fn open(&self, library: &aac::Library) -> Result<aac::Decoder, String> {
        let format = match self {
            Self::Adts => aac::Format::Adts,
            Self::Loas => aac::Format::Loas,
            Self::Raw(config) => aac::Format::Raw(config),
        };
        library.decoder(format).map_err(|error| error.to_string())
    }
}

/// The AAC decoder, and its state after an interruption.
struct Aac {
    library: aac::Library,
    form: Form,
    decoder: aac::Decoder,
    /// Finds the complete frames. The library does not tell if it ignores data.
    /// Frames without headers are always complete.
    frames: Option<Frames>,
    interruption: Option<Interruption>,
    /// The remaining frames that are not correct.
    settling: u32,
    /// The codec, the sample rates and the numbers of channels.
    last: Option<(&'static str, [u32; 4])>,
}

impl Aac {
    fn open(library: aac::Library, form: Form) -> Result<Self, String> {
        Ok(Self {
            decoder: form.open(&library)?,
            library,
            frames: match form {
                Form::Adts => Some(Frames::new(adts)),
                Form::Loas => Some(Frames::new(loas)),
                Form::Raw(_) => None,
            },
            form,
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
        let Some(frames) = &mut self.frames else {
            return self.decode_frame(data, give);
        };
        frames.add(data);
        while let Some((frame, lost)) = self.frames.as_mut().and_then(Frames::next) {
            if lost {
                self.interrupt(Interruption::Lost);
            }
            self.decode_frame(&frame, give)?;
        }
        Ok(())
    }

    fn finish(&mut self, give: &mut impl FnMut(Audio<'_>)) -> Result<(), String> {
        match self.frames.as_mut().and_then(Frames::end) {
            Some(frame) => self.decode_frame(&frame, give),
            None => Ok(()),
        }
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
                    self.decoder = self.form.open(&self.library)?;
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
    /// The data has a container, and the state is that of the audio in it.
    container: Option<Container>,
    state: State,
    /// Compares the times in the data with the audio.
    clock: Clock,
    /// The sample rate and the channels of the last samples.
    last: Option<(u32, usize)>,
    /// The start of this decoder is not the start of the stream. This is the
    /// reason for the new start, until there are correct samples.
    continues: Option<Interruption>,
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
            container: None,
            state: State::Search(Vec::new()),
            clock: Clock::default(),
            last: None,
            continues: None,
        }
    }

    /// Call this for each new connection, before its data. `declared` is the
    /// type that the server declares.
    pub fn connected(&mut self, declared: Option<&str>) {
        self.start(declared, Interruption::Lost);
    }

    fn start(&mut self, declared: Option<&str>, reason: Interruption) {
        self.declared = declared.and_then(Format::declared);
        self.container = None;
        self.state = State::Search(Vec::new());
        self.clock.restart();
        // Without correct samples after a loss, the loss stays the reason.
        let reason = match self.continues {
            Some(Interruption::Lost) => Interruption::Lost,
            _ => reason,
        };
        self.continues = self.last.is_some().then_some(reason);
    }

    /// Call this for each HLS segment, before its data.
    pub fn segment(&mut self, segment: &Segment, mut on_output: impl FnMut(Output<'_>)) {
        let declared = segment.declared.as_deref();
        if segment.interrupted || segment.discontinuity {
            self.finish(&mut on_output);
            let reason = if segment.interrupted {
                Interruption::Lost
            } else {
                Interruption::Discontinuity
            };
            self.start(declared, reason);
        } else {
            self.declared = declared.and_then(Format::declared);
        }
        let mut lost = match &mut self.container {
            Some(Container::Mp4(mp4)) => mp4.segment(),
            Some(Container::Ts(ts)) => {
                ts.segment();
                false
            }
            None => false,
        };
        if let Some(time) = segment.time {
            lost |= self.clock.step(time);
        }
        if lost {
            self.interrupt(&mut on_output);
        }
    }

    /// Decodes the last frame, at the end of a recording. A live stream does not
    /// need it. The decoder then waits for the next connection.
    pub fn finish(&mut self, mut on_output: impl FnMut(Output<'_>)) {
        self.run(&mut on_output, |state, give| match state {
            State::Mp3(decoder) => loop {
                match decoder.finish().map_err(|error| error.to_string())? {
                    mp3::Output::Frame(frame) => give(Output::Audio(mp3_audio(&frame))),
                    mp3::Output::NoSync => {}
                    mp3::Output::NeedData => return Ok(()),
                }
            },
            State::Aac(aac) => aac.finish(&mut |audio| give(Output::Audio(audio))),
            // The other formats do not wait for the next frame.
            _ => Ok(()),
        });
        self.container = None;
        self.state = State::NotDecoded;
    }

    /// Decodes the audio data, and gives each result to `on_output`.
    pub fn decode(&mut self, data: &[u8], mut on_output: impl FnMut(Output<'_>)) {
        if self.container.is_some() {
            self.decode_container(data, &mut on_output);
        } else {
            self.decode_audio(data, &mut on_output);
        }
    }

    fn decode_container(&mut self, data: &[u8], on_output: &mut impl FnMut(Output<'_>)) {
        let parts = match &mut self.container {
            Some(Container::Ts(ts)) => ts.add(data),
            Some(Container::Mp4(mp4)) => match mp4.add(data) {
                Ok(parts) => parts,
                Err(_) => {
                    let reason = "the MP4 data is damaged".to_owned();
                    on_output(Output::NotDecoded(NotDecoded::Decoder(reason)));
                    return;
                }
            },
            None => return,
        };
        for part in parts {
            match part {
                Part::Codec(codec) => self.new_codec(codec, on_output),
                Part::Time(time) => {
                    if self.clock.step(time) {
                        self.interrupt(on_output);
                    }
                }
                Part::Data(data) => self.decode_audio(&data, on_output),
                Part::Tag(tag) => {
                    if let Some(title) = id3::title(&tag) {
                        on_output(Output::Title(title));
                    }
                }
                Part::Lost => self.interrupt(on_output),
            }
        }
    }

    /// The container tells the codec.
    fn new_codec(&mut self, codec: Coding, on_output: &mut impl FnMut(Output<'_>)) {
        if self.continues.is_none() && self.last.is_some() {
            self.continues = Some(Interruption::Discontinuity);
        }
        self.clock.restart();
        let start = Some(Interruption::Start);
        let result = match codec {
            Coding::Framed => Ok(State::Search(Vec::new())),
            Coding::Aac(config) => self.open_aac(Form::Raw(config)),
            Coding::Flac(data) => {
                let frames = flac::Frames::new(Some(flac::Info { data }), start);
                Ok(State::FlacFrames(Box::new(frames)))
            }
            Coding::Opus(head) => opus::Decoder::new(&head, start)
                .and_then(|mut decoder| {
                    // A live stream does not start with its first packet.
                    decoder.interrupt(Interruption::Start)?;
                    Ok(State::Opus(Box::new(decoder)))
                })
                .map_err(NotDecoded::Decoder),
            Coding::Other(name) => Err(NotDecoded::Codec(name)),
        };
        self.change(result, on_output);
    }

    fn change(&mut self, state: Result<State, NotDecoded>, on_output: &mut impl FnMut(Output<'_>)) {
        self.state = state.unwrap_or_else(|reason| {
            on_output(Output::NotDecoded(reason));
            State::NotDecoded
        });
    }

    fn interrupt(&mut self, on_output: &mut impl FnMut(Output<'_>)) {
        self.run(on_output, |state, _| state.interrupt());
    }

    fn decode_audio(&mut self, data: &[u8], on_output: &mut impl FnMut(Output<'_>)) {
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
            let container = match format {
                Format::Ts => Some(Container::Ts(Ts::new())),
                Format::Mp4 => Some(Container::Mp4(Mp4::default())),
                _ => None,
            };
            if container.is_some() && self.container.is_none() {
                self.container = container;
                self.state = State::NotDecoded;
                return self.decode_container(data, on_output);
            }
            let state = self.open(format);
            self.change(state, on_output);
        }
        self.run(on_output, |state, give| {
            let audio = &mut |audio: Audio<'_>| give(Output::Audio(audio));
            match state {
                State::Search(_) | State::NotDecoded => Ok(()),
                State::Mp3(decoder) => decode_mp3(decoder, data, audio),
                State::Aac(aac) => aac.decode(data, audio),
                State::FlacFrames(frames) => frames.decode(data, audio),
                State::Opus(opus) => opus.packet(data, &mut { usize::MAX }, audio),
                State::Flac(flac) => flac.decode(data, |found| match found {
                    flac::Found::Audio(audio) => give(Output::Audio(audio)),
                    flac::Found::Tags(tags) => {
                        if let Some(title) = Title::from_tags(tags) {
                            give(Output::Title(title));
                        }
                    }
                }),
                State::Ogg(ogg) => {
                    ogg.decode(data, &mut |output| give(output));
                    Ok(())
                }
            }
        });
    }

    /// Does an operation with the state, and corrects the interruption of the
    /// samples that it gives.
    fn run<O: FnMut(Output<'_>)>(
        &mut self,
        on_output: &mut O,
        operation: impl FnOnce(&mut State, &mut dyn FnMut(Output<'_>)) -> Result<(), String>,
    ) {
        let (last, continues, clock) = (&mut self.last, &mut self.continues, &mut self.clock);
        let mut give = |output: Output<'_>| {
            let Output::Audio(mut audio) = output else {
                on_output(output);
                return;
            };
            let format = (audio.sample_rate, audio.channels);
            if let Some(reason) = *continues {
                match audio.interruption {
                    // For this connection it is the start, but not for the stream.
                    Some(Interruption::Start) if *last == Some(format) => {
                        audio.interruption = Some(reason);
                    }
                    Some(Interruption::Start) => {
                        audio.interruption = Some(Interruption::NewFormat);
                    }
                    _ => *continues = None,
                }
            }
            if continues.is_none() {
                *last = Some(format);
            }
            clock.add(audio.seconds());
            on_output(Output::Audio(audio));
        };
        if let Err(reason) = operation(&mut self.state, &mut give) {
            self.state = State::NotDecoded;
            on_output(Output::NotDecoded(NotDecoded::Decoder(reason)));
        }
    }

    fn open(&self, format: Format) -> Result<State, NotDecoded> {
        match format {
            Format::Mp3 => mp3::Decoder::new()
                .map(|decoder| State::Mp3(Box::new(decoder)))
                .map_err(|error| NotDecoded::Decoder(error.to_string())),
            Format::Adts => self.open_aac(Form::Adts),
            Format::Loas => self.open_aac(Form::Loas),
            Format::Flac => Ok(State::Flac(Box::new(flac::Decoder::new()))),
            Format::OggOpus | Format::OggFlac | Format::OggVorbis | Format::Ogg => {
                Ok(State::Ogg(Box::new(Ogg::new(format))))
            }
            format => Err(NotDecoded::Format(format)),
        }
    }

    fn open_aac(&self, form: Form) -> Result<State, NotDecoded> {
        let library = self.library.clone().ok_or(NotDecoded::NoAacLibrary)?;
        Aac::open(library, form)
            .map(State::Aac)
            .map_err(NotDecoded::Decoder)
    }
}

fn mp3_audio<'a>(frame: &mp3::Frame<'a>) -> Audio<'a> {
    Audio {
        samples: frame.samples,
        sample_rate: frame.sample_rate(),
        channels: frame.channels(),
        codec: "MP3",
        bit_rate: frame.bit_rate(),
        bits: None,
        interruption: frame.interruption,
        positions: [Position::Front; 8],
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
            mp3::Output::Frame(frame) => give(mp3_audio(&frame)),
            mp3::Output::NoSync => {}
            mp3::Output::NeedData => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::mp4::tests::{fragment, start};
    use super::super::ogg;
    use super::super::ts::tests::Writer;
    use super::{Decoder, Format, Interruption, NotDecoded, Output, Segment};

    const MP3: &[u8] = include_bytes!("../../tests/mp3/stereo-48k.mp3");
    const OPUS: &[u8] = include_bytes!("../../tests/streams/stereo.opus");
    const FLAC: &[u8] = include_bytes!("../../tests/streams/stereo.oga");
    /// The size and the duration of the MP3 frames, at 96 kbit/s and 48 kHz.
    const SIZE: usize = 288;
    const STEP: u64 = 90 * 24;

    #[derive(Debug, Default)]
    struct Found {
        formats: Vec<Format>,
        titles: Vec<String>,
        /// The samples without an interruption.
        samples: Vec<f32>,
        log: Vec<Option<Interruption>>,
    }

    impl Found {
        fn add(&mut self, output: Output<'_>) {
            match output {
                Output::Format(format) => self.formats.push(format),
                Output::Title(title) => self.titles.extend(title.title),
                Output::NotDecoded(reason) => panic!("{reason}"),
                Output::Audio(audio) => {
                    if self.log.last() != Some(&audio.interruption) {
                        self.log.push(audio.interruption);
                    }
                    if audio.interruption.is_none() {
                        self.samples.extend_from_slice(audio.samples);
                    }
                }
            }
        }

        fn decode(data: &[u8]) -> Self {
            let mut found = Self::default();
            let mut decoder = Decoder::new(None);
            for part in data.chunks(1460) {
                decoder.decode(part, |output| found.add(output));
            }
            decoder.finish(|output| found.add(output));
            found
        }
    }

    fn segment(time: Option<f64>, discontinuity: bool, interrupted: bool) -> Segment {
        Segment {
            number: 0,
            address: "http://a/".parse().unwrap(),
            seconds: 1.0,
            too_long: false,
            title: None,
            date: None,
            time,
            discontinuity,
            interrupted,
            declared: None,
            times: overseer_net::Times::default(),
        }
    }

    /// A transport stream with 4 frames in each block, without one block.
    fn transport(without: Option<usize>) -> Vec<u8> {
        let mut writer = Writer::new(3);
        for (number, block) in MP3.chunks(4 * SIZE).enumerate() {
            if number == 3 {
                let title = super::id3::tests::tag(&[("TIT2", b"\x03Song")]);
                writer.title(&title);
            }
            if Some(number) != without {
                writer.audio(number as u64 * 4 * STEP, block);
            }
        }
        writer.data
    }

    #[test]
    fn reads_a_transport_stream() {
        let direct = Found::decode(MP3);
        assert!(direct.samples.len() > 50_000);
        let found = Found::decode(&transport(None));
        assert_eq!(found.formats, [Format::Ts, Format::Mp3]);
        assert_eq!(found.titles, ["Song"]);
        assert_eq!(found.log, [Some(Interruption::Start), None]);
        assert!(found.samples == direct.samples);
    }

    /// The station lost full frames, so that only the times show it.
    #[test]
    fn finds_missing_blocks() {
        // The same change, two times one block, because one block has 96 ms.
        let mut writer = Writer::new(3);
        for (number, block) in MP3.chunks(4 * SIZE).enumerate() {
            let number = number as u64 + if number >= 5 { 2 } else { 0 };
            writer.audio(number * 4 * STEP, block);
        }
        let found = Found::decode(&writer.data);
        let lost = Some(Interruption::Lost);
        assert_eq!(found.log, [Some(Interruption::Start), None, lost, None]);
    }

    /// The packets of an Ogg stream: the header, and the audio.
    fn packets(data: &[u8]) -> (Vec<u8>, Vec<Vec<u8>>) {
        let mut reader = ogg::Reader::new(|_| true);
        reader.add(data);
        let mut packets = Vec::new();
        while let Some(page) = reader.next() {
            packets.extend(page.packets);
        }
        let header = packets.remove(0);
        packets.retain(|packet| !packet.starts_with(b"OpusTags") && packet[0] & 0x7f != 4);
        (header, packets)
    }

    /// Makes an MP4 stream with 10 frames in each fragment.
    fn mp4(start: Vec<u8>, packets: &[Vec<u8>], length: u64) -> Vec<Vec<u8>> {
        let fragments = packets.chunks(10).enumerate().map(|(number, packets)| {
            let packets: Vec<_> = packets.iter().map(Vec::as_slice).collect();
            fragment(number as u64 * 10 * length, &packets)
        });
        [start].into_iter().chain(fragments).collect()
    }

    fn make(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
        let size = (content.len() + 8) as u32;
        [&size.to_be_bytes(), kind.as_slice(), content].concat()
    }

    fn opus() -> Vec<Vec<u8>> {
        let (head, packets) = packets(OPUS);
        let description = [0, head[9], 1, 0x38, 0, 0, 0xbb, 0x80, 0, 0, 0];
        let start = start(48_000, b"Opus", &make(b"dOps", &description));
        mp4(start, &packets, 960)
    }

    #[test]
    fn reads_opus_and_flac_in_mp4() {
        let direct = Found::decode(OPUS);
        let found = Found::decode(&opus().concat());
        assert_eq!(found.formats, [Format::Mp4]);
        assert_eq!(found.log, [Some(Interruption::Start), None]);
        // The start and the end of the file have no mark in the fragments.
        assert!(found.samples.len() > 40_000);
        let position = direct.samples.windows(1000).position(|part| {
            part.iter()
                .zip(&found.samples)
                .all(|(a, b)| (a - b).abs() < 1e-3)
        });
        assert!(position.is_some());

        let direct = Found::decode(FLAC);
        let (head, packets) = packets(FLAC);
        // The header in Ogg has 9 bytes and the mark before the block.
        let description = [&[0; 4], &head[13..]].concat();
        let length = 4096;
        let start = start(48_000, b"fLaC", &make(b"dfLa", &description));
        let found = Found::decode(&mp4(start, &packets, length).concat());
        assert!(found.samples == direct.samples && found.samples.len() > 100_000);
    }

    #[test]
    fn continues_after_damaged_mp4() {
        let parts = opus();
        let mut decoder = Decoder::new(None);
        let (mut found, mut errors) = (Found::default(), 0);
        for (number, part) in parts.iter().enumerate() {
            if number > 1 {
                decoder.segment(&segment(None, false, false), |output| found.add(output));
            }
            let damaged = [&[0; 20], part.as_slice()].concat();
            let data = if number == 4 { &damaged } else { part };
            decoder.decode(data, |output| match output {
                Output::NotDecoded(NotDecoded::Decoder(_)) => errors += 1,
                output => found.add(output),
            });
        }
        assert_eq!(errors, 1);
        assert_eq!(found.log[2], Some(Interruption::Lost), "{:?}", found.log);
    }

    #[test]
    fn continues_from_one_segment_to_the_next() {
        let direct = Found::decode(MP3);
        // The division is in the middle of a frame.
        let (first, second) = MP3.split_at(10 * SIZE + 100);
        let run = |next: &Segment| {
            let mut found = Found::default();
            let mut decoder = Decoder::new(None);
            decoder.connected(None);
            decoder.segment(&segment(Some(5.0), true, false), |output| found.add(output));
            decoder.decode(first, |output| found.add(output));
            decoder.segment(next, |output| found.add(output));
            decoder.decode(second, |output| found.add(output));
            decoder.finish(|output| found.add(output));
            found
        };
        let (start, lost) = (Some(Interruption::Start), Some(Interruption::Lost));
        // The first time is without a decoded frame, so that it has no effect.
        let found = run(&segment(Some(5.24), false, false));
        assert_eq!(found.log, [start, None]);
        assert!(found.samples == direct.samples);
        assert_eq!(
            run(&segment(None, false, true)).log,
            [start, None, lost, None]
        );
        let declared = Some(Interruption::Discontinuity);
        let found = run(&segment(None, true, false));
        assert_eq!(found.log, [start, None, declared, None]);
        assert_eq!(found.formats, [Format::Mp3; 2]);
    }
}
