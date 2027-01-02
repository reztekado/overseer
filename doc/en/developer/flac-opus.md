# FLAC and Opus decoders

overseer decodes FLAC and Opus with the original C libraries of the Xiph.Org Foundation, libFLAC and libopus. The two libraries are a part of the program file. [native/flac.md](../../../native/flac.md) and [native/opus.md](../../../native/opus.md) contain their versions, their licences and their options.

## Parts

| Part | Contents |
|---|---|
| `crates/flac-sys` | The source of libFLAC, and the interface that decodes one frame |
| `crates/opus-sys` | The source of libopus, and the interface that decodes one packet |
| `crates/overseer-input/src/stream/ogg.rs` | Reads the pages of an Ogg stream |
| `crates/overseer-input/src/stream/flac.rs` | FLAC with and without Ogg |
| `crates/overseer-input/src/stream/opus.rs` | Opus in Ogg |

Use them with `stream::Decoder`. [Internet streams](streams.md) describes it.

overseer reads Ogg itself, and does not use the library libogg. Thus it knows the number of each page, and can find each loss.

## Samples

| | FLAC | Opus |
|---|---|---|
| Sample rate | That of the stream | Always 48 kHz |
| Accuracy | Exact for 24 bits or less. Samples with 32 bits are rounded to 32-bit floating point numbers | The decoder calculates with 32-bit floating point numbers |
| Above full scale | Not possible | Possible. The decoder does not limit the signal |
| `bits` | The number of bits of the frame | Not available |
| Channels | 1 to 8 | 1 to 8. Ambisonics is not supported |

The header of an Opus stream can contain a gain. Each player must use it (RFC 7845), so overseer also uses it. The ReplayGain and R128 values in the tags are only recommendations for the player. overseer shows them in the text of the title, but it does not change the level.

In an Opus stream, the first samples are not a part of the audio. The header gives their number, and the last page gives the exact end. The decoder removes the other samples.

The positions of the channels are the usual ones of each format. overseer does not read the tag `WAVEFORMATEXTENSIBLE_CHANNEL_MASK`, with which a FLAC stream can declare different positions.

## Titles

Most stations start a new Ogg stream for each song, and its tags contain the title. The decoder gives them as `Output::Title`. `title` contains the artist and the title, and `text` contains all the tags that are not larger than 4 kB.

A new stream is not an interruption, if the last one had a correct end. The measurement continues. If the last page is missing, the next samples have the interruption `Lost`.

## Interruptions

| Value | Reason |
|---|---|
| `Start` | The first samples of a connection |
| `Lost` | The number of an Ogg page or of a FLAC frame, or the position of an Opus page, shows that data is missing |
| `Damaged` | The checksum of a FLAC frame is not correct, or the library refuses the data |

A damaged Ogg page is ignored, and it is then a missing page.

A FLAC frame does not need the frames before it. Thus only one frame has the interruption. Its samples are correct, but the audio before them is missing.

FLAC without Ogg does not contain the size of a frame. The decoder finds the end with the checksum and with the header of the next frame. Thus it gives each frame when the next one starts.

### Start of Opus

If an Opus decoder starts in the middle of a stream, its first samples are not correct. RFC 7845 recommends to ignore 80 ms. This is sufficient to listen, but not to measure. We started the decoder at different positions on 2027-01-02, and compared the samples with those of a decoder that started earlier. The table shows the largest difference of all the starts, relative to full scale:

| Stream | Starts | After 80 ms | After 200 ms | After 400 ms |
|---|---|---|---|---|
| Station, music and speech, approximately 100 kbit/s | 61 | 3.2e-3 | 7.8e-5 | 1.5e-7 |
| Station, music, 64 kbit/s | 19 | 1.1e-1 | 1.1e-3 | 1.3e-6 |
| Official tests 01 and 08 | 50 | 2.0e-2 | 2.1e-4 | 4.9e-7 |
| Official tests 02 and 12 (speech mode) | 50 | 7.8e-2 | 1.7e-2 | 9.8e-4 |

Thus overseer does not measure the first 0.5 s after a start in the middle of a stream or after a loss. In the speech mode, a small difference stays a little longer. If the connection gets the start of an Opus stream, only its first packet has the interruption.

## Accuracy

We did these tests on 2027-01-02:

| Test | Result |
|---|---|
| The 12 official test streams of Opus (RFC 8251), stereo and mono, with the official program `opus_compare` | All 24 pass. The quality is 99.8 % or more in stereo, and 96.2 % or more in mono |
| The 64 usual files (`subset`) of the [FLAC test files](https://github.com/ietf-wg-cellar/flac-test-files) of the IETF | The samples of all the files are exact. We compared them with the MD5 checksum in each file |
| The 11 unusual and the 11 faulty files of the same collection | overseer decodes all of them, and no file stops the program. 12 of them have a checksum that agrees with our samples. The others have no checksum, or the cause of the difference is known: 32 bits, or a frame that is not permitted or has a damaged start |

The test files are not in our repository.

The samples of FLAC are the same on each processor. The last bits of Opus samples can be different on each system, because the system calculates some functions.

## Speed

On an x86 server, the decoders are approximately 340 to 1200 times faster than real time for Opus, and approximately 900 times for FLAC with 48 kHz and two channels. overseer uses only the C version of the libraries, and not their files for special processor instructions. A test on a Raspberry Pi is not done yet.

## Tests

The tests use short streams with a calculated tone. They remove and damage pages and frames, and start in the middle of a song. To decode a file, and to see its data, its levels and its interruptions, use this command:

```
cargo run --release -p overseer-input --example stream-file -- <file> [output]
```

After a change of the version of a library, do the accuracy tests again with `output`, which contains the samples. The Opus test streams have no Ogg container, so that you must first put each packet on an Ogg page.
