# Internet streams

overseer reads stations from Icecast, Shoutcast and similar servers, and stations that use HLS.

## Parts

| Part | Contents |
|---|---|
| `crates/overseer-net` | Makes the connections: names, TCP, encryption, a proxy and HTTP. Only this crate contains async code |
| `stream::Reader` | A thread that reads a station, and makes a new connection after a fault |
| `stream::Decoder` | Finds the format of the data, and gives samples |
| `stream::Delivery` | Compares the audio that arrived with the time that passed |

The last three parts are in `crates/overseer-input/src/stream.rs`.

## Use in the code

1. Open one `Reader` for each station, and call `next` in the thread that measures.
2. For `Connected`, call `Decoder::connected`.
3. For `Segment`, call `Decoder::segment`. Only HLS has this event.
4. For `Data`, call `Decoder::decode`. It gives the format, and then the samples. FLAC and Opus streams contain their titles in the audio data, and the decoder also gives these.
5. Do not measure samples with an `interruption`. Before the next correct samples, call `restart` of the meter.
6. If the sample rate, the number of channels or the codec changes, start a new meter.
7. For `NotDecoded`, the audio results are "Not measured", and never Pass.
8. At the end of an HLS recording (`Fault::Ended`), call `Decoder::finish`, which gives the last frame.

To stop, drop the `Reader`. It ends the connection immediately.

## Connections

The address can be that of the stream, of an HLS playlist, or of an M3U or PLS playlist. overseer tries the addresses of a playlist in their sequence. `Connection` shows all the steps, the duration of each one, and what the server tells about the station.

| Limit | Value |
|---|---|
| Search for the name | 5 s |
| TCP connection, encryption: each one | 10 s |
| No answer, or no data | 10 s |
| Redirects for one address | 10 |
| Addresses in one playlist, and requests for one attempt | 20 |
| Playlist that contains a playlist | 3 steps |
| Size of a playlist, and size of the headers | 64 kB |
| Size of an HLS playlist | 8 MB |
| First connection | 30 s, then the reader stops |

After a fault, the next attempts start after 1, 2, 4, 8, 16 and then each 30 s. After the first connection, the reader continues without an end.

Old Shoutcast servers start their answer with `ICY 200 OK`. `overseer-net` changes these bytes to usual HTTP.

overseer uses the certificates of the operating system. An incorrect certificate is a fault. `Settings::certificates` can add more certificates.

## HLS

An HLS station has no stream without an end. It gives many short files, the segments, and a playlist with their addresses. The playlist changes when there are new segments. overseer obeys RFC 8216 (August 2017), which is the edition in force. The second edition is only a draft. overseer ignores its new tags, for example those for a low delay, and reads such stations with their usual delay.

| Part | Contents |
|---|---|
| `stream/hls.rs` | Reads the playlists |
| `stream/segments.rs` | Loads the playlists and the segments, and tells their problems |
| `stream/ts.rs` | Finds the audio in MPEG-TS |
| `stream/mp4.rs` | Finds the audio in fragmented MP4 |
| `stream/container.rs` | Compares the times in MPEG-TS and MP4 with the audio |
| `stream/id3.rs` | Reads the titles and the times in ID3 tags |

### Variants

Many stations have variants with different bit rates. `Connection::hls` shows all of them, and the variant that overseer reads. Without a selection of the user, overseer uses the highest bit rate that is not above `Settings::largest_bit_rate`, and it does not change the variant later. If there is a variant without video, or with separate audio, overseer does not load video. It uses AC-3 and E-AC-3 only if there is no other codec, because it cannot decode them.

If more than one variant has the same bit rate and the same codecs, they are usually the same audio on different servers. overseer tries them in their sequence.

The user can select the variant:

1. `variants` asks the station for its audio versions. Each one shows its bit rate and codecs, and also the name, the language and the number of channels if the station has separate audio. The list is empty if the address gives only one stream.
2. The program puts the selected `Variant` in `Settings::variant` and opens a `Reader`.

Then overseer never uses a different version. The addresses in a playlist can change, so after a new connection overseer looks for the same declared values, and then for the same address. If the station does not have this version any more, the fault is `NoVariant`, and overseer tries again. To change the version, open a new `Reader` and start a new measurement.

A variant can have more than one separate audio, for example in two languages. All of them are in the list. Without a selection, overseer uses the one that the station prefers. If many variants with video use the same audio, the list shows it one time, with the lowest bit rate.

### Segments

- In a live stream, the first segment starts three target durations before the end of the playlist, or more.
- If a playlist changed, overseer loads it again after one target duration. If not, it loads it again after one half of this time.
- If a segment has an error, overseer tries again after 1 s, and then after 2 s. The next attempt continues at the byte where the last one stopped. Thus no data is missing if it is successful.
- If the playlist has an end when overseer finds it, it is a recording. overseer reads it one time from its start, as fast as the program permits, and stops.

`Problem` shows each of these conditions, and the connection continues:

| Problem | Meaning |
|---|---|
| `Segment` | A segment was not loaded. `again` is false after the last attempt, and the segment is then missing |
| `Missed` | Some segments went away from the playlist before overseer loaded them |
| `Playlist` | The playlist was not loaded. overseer tries again |
| `Late` | There was no new segment for more than 1.5 target durations. RFC 8216 does not permit this |

The connection ends if there is no new segment for three target durations and for a minimum of 10 s, or if the new playlist does not continue the old one. overseer then starts from the first address again, because some addresses are correct only for a limited time.

`Segment::too_long` shows a segment with a declared duration above the target duration. This is also an error of the station.

### Limits

- Encrypted streams are not supported.
- A variable in an address (`EXT-X-DEFINE`) is not supported, because it is only in the draft.
- Each request makes a new connection, so that the times of each segment show all the steps.
- `Missed` can also occur because the program or the network is too slow.

## Song titles

In HLS, the titles are in ID3 tags. `Reader` gives those at the start of a segment, and `Decoder` gives those in MPEG-TS and MP4. Some stations put a text in the playlist, and `Segment::title` shows it without changes.

From Icecast and Shoutcast, overseer asks for the titles with the header `Icy-MetaData: 1`. The server then puts a block of text after each `icy-metaint` bytes of audio. `Reader` removes these blocks, because they damage the audio. If `icy-metaint` is not a correct number, overseer does not use the connection.

There is no standard for the titles of Icecast and Shoutcast. A title can contain the character `'` without a mark, so a value ends only at `';` before a different name or before the end. The text is UTF-8 or Latin-1, and the server does not tell which one. overseer uses UTF-8 if it is valid. Control characters become spaces, because they could send commands to the terminal.

## Formats

The format comes from the data. `Format::agrees_with` compares it with the type that the server declares.

| Format | Result |
|---|---|
| MP3 | Measured. Refer to [MP3 decoder](mp3.md) |
| AAC and HE-AAC with ADTS or LOAS headers | Measured, if the user has the [AAC library](aac.md) |
| FLAC, with and without Ogg | Measured. Refer to [FLAC and Opus decoders](flac-opus.md) |
| Opus in Ogg | Measured. Refer to [FLAC and Opus decoders](flac-opus.md) |
| MPEG-TS and fragmented MP4 | The audio in them is measured, if it has a codec of this table. MP4 can contain AAC, MP3, FLAC and Opus, and MPEG-TS can contain AAC and MP3 |
| MPEG layer II, WebM, MP4 without fragments, and Ogg with Vorbis | Recognized, but not supported yet |

In MPEG-TS, the decoder first gives the format of the container, and then that of the audio. Compare only the first one with the type that the server declares.

## Losses

No loss stays hidden:

- After each new connection, the first samples have the interruption `Lost`, or `NewFormat` if the format changed.
- `without_data` is the time without data before a new connection. It is not the quantity of missing audio. Many servers first send some seconds from the past, so that some audio can also come two times.
- If the program is too slow, the queue becomes full. The reader then waits, and the server keeps the data. No data is missing, and the event `Waited` shows the time. If this is too long, the server ends the connection, and this is a usual fault.
- The AAC library ignores incorrect data and does not tell it. Thus overseer examines the headers of the AAC frames itself. The header of the next frame must come directly after each frame.

- Each HLS segment has a number. After a missing segment, `Segment::interrupted` is true, and the first samples have the interruption `Lost`.
- MPEG-TS and MP4 contain times. If the time and the audio have a difference of more than 0.1 s from one block to the next, the samples have the interruption `Lost`. The value must be longer than one frame, so that a shorter loss stays hidden in MPEG-TS and MP4. MPEG-TS also counts its packets.

If an Icecast server removes a full AAC frame from its stream, overseer cannot find this, because the frames have no numbers.

An HLS station can declare that two recordings or encoders meet at a segment, for example for an advertisement. No data is missing there. But the decoder must start again, so the first samples have the interruption `Discontinuity`. If the format is different, it is `NewFormat`.

### Start of AAC

The first AAC frames after an interruption are not correct. We started the decoder at different positions of real streams on 2027-01-02, and compared the samples with those of a decoder that started earlier:

| Stream | Starts | Result |
|---|---|---|
| AAC-LC, 2 stations | 80 | Two frames are incorrect. The next ones are correct |
| HE-AAC v2, 1 station | 40 | The data for the stereo image came after 10 frames or less, and the samples were correct after 4 more frames or less |

overseer does not measure the first 3 frames of AAC-LC, and the first 24 frames of HE-AAC (approximately 1 s). In HE-AAC, a small difference of approximately -30 to -50 dB stays, because the decoder replaces a part of the signal with noise.

## Speed of the server

A player waits some time, and then plays. `Delivery::necessary_wait` is the time that it must wait after the first data, so that it does not stop later. `ahead` is the difference between the audio and the time. If it always decreases, the server is too slow. In HLS, the audio of a full segment arrives in a short time, so that the time without data is usually near the target duration.

## Security

All the data comes from a different computer, so do not trust it. Keep a limit for each size and each time. Show a text only after `clean_text`.

An address with a user name is refused, and there is no function for passwords yet. A server can send overseer to each `http` or `https` address, also to one in the local network. overseer sends only a request without secret data, and shows the address.

## Tests

The tests use simulated servers on the same computer. They test lost connections, silence, playlists, old servers, redirects, incorrect pages, certificates, a proxy, and a program that is too slow. For HLS, they also test segments that are missing or interrupted, old playlists, parts of files, the selection of a version, and a station that stops or starts again. `cargo xtask test-aac` also tests the streams with the real AAC library.

To read a real station, use this command:

```
cargo run --release -p overseer-input --example stream-test -- <address> [--time <seconds>] [--aac <library>] [--proxy <address>] [--bit-rate <bit/s>] [--versions] [--version <number>] [--segments]
```

`--versions` shows the audio versions of an HLS station, and `--version 2` reads the second one. The program shows the connection, the titles, the faults and the loudness. Do not add recordings of real stations to the repository.

On 2027-01-02, we read 8 streams of 6 stations with this program, through a proxy: MP3 with 24, 44.1 and 48 kHz, AAC-LC, HE-AAC v2 and FLAC. For 34 s of one MP3 station, the integrated loudness and the true peak agree with FFmpeg to 0.1 dB. After the addition of FLAC and Opus, we read 9 streams of 7 stations: 3 with Opus, 5 with FLAC in Ogg, and 1 with FLAC without a container.

For HLS, we read 4 live stations of 3 companies on the same day: AAC-LC and HE-AAC in MPEG-TS, and HE-AAC v2 without a container, with titles in ID3 tags. We also read two films for tests, with MPEG-TS and MP4. For a calculated signal in MPEG-TS, MP4 and ADTS with AAC, Opus and FLAC, the integrated loudness agrees with that of the original to 0.1 dB. The MP3 encoder itself decreased the level by 0.4 dB, and FFmpeg gives the same value for this file.

These tests are not done yet: a real old Shoutcast server, a live HLS station with MP4, xHE-AAC in a stream, operation for many hours, and a Raspberry Pi.
