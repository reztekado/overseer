# Internet streams

overseer reads stations from Icecast, Shoutcast and similar servers. HLS is not supported yet: overseer recognizes an HLS address and tells it.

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
3. For `Data`, call `Decoder::decode`. It gives the format, and then the samples. FLAC and Opus streams contain their titles in the audio data, and the decoder also gives these.
4. Do not measure samples with an `interruption`. Before the next correct samples, call `restart` of the meter.
5. If the sample rate, the number of channels or the codec changes, start a new meter.
6. For `NotDecoded`, the audio results are "Not measured", and never Pass.

To stop, drop the `Reader`. It ends the connection immediately.

## Connections

The address can be that of the stream, or of an M3U or PLS playlist. overseer tries the addresses of a playlist in their sequence. `Connection` shows all the steps, the duration of each one, and what the server tells about the station.

| Limit | Value |
|---|---|
| Search for the name | 5 s |
| TCP connection, encryption: each one | 10 s |
| No answer, or no data | 10 s |
| Redirects for one address | 10 |
| Addresses in one playlist, and requests for one attempt | 20 |
| Playlist that contains a playlist | 3 steps |
| Size of a playlist, and size of the headers | 64 kB |
| First connection | 30 s, then the reader stops |

After a fault, the next attempts start after 1, 2, 4, 8, 16 and then each 30 s. After the first connection, the reader continues without an end.

Old Shoutcast servers start their answer with `ICY 200 OK`. `overseer-net` changes these bytes to usual HTTP.

overseer uses the certificates of the operating system. An incorrect certificate is a fault. `Settings::certificates` can add more certificates.

## Song titles

overseer asks for the titles with the header `Icy-MetaData: 1`. The server then puts a block of text after each `icy-metaint` bytes of audio. `Reader` removes these blocks, because they damage the audio. If `icy-metaint` is not a correct number, overseer does not use the connection.

There is no standard for these titles. A title can contain the character `'` without a mark, so a value ends only at `';` before a different name or before the end. The text is UTF-8 or Latin-1, and the server does not tell which one. overseer uses UTF-8 if it is valid. Control characters become spaces, because they could send commands to the terminal.

## Formats

The format comes from the data. `Format::agrees_with` compares it with the type that the server declares.

| Format | Result |
|---|---|
| MP3 | Measured. Refer to [MP3 decoder](mp3.md) |
| AAC and HE-AAC with ADTS or LOAS headers | Measured, if the user has the [AAC library](aac.md) |
| FLAC, with and without Ogg | Measured. Refer to [FLAC and Opus decoders](flac-opus.md) |
| Opus in Ogg | Measured. Refer to [FLAC and Opus decoders](flac-opus.md) |
| MPEG layer II, WebM, MP4, and Ogg with Vorbis | Recognized, but not supported yet |

## Losses

No loss stays hidden:

- After each new connection, the first samples have the interruption `Lost`, or `NewFormat` if the format changed.
- `without_data` is the time without data before a new connection. It is not the quantity of missing audio. Many servers first send some seconds from the past, so that some audio can also come two times.
- If the program is too slow, the queue becomes full. The reader then waits, and the server keeps the data. No data is missing, and the event `Waited` shows the time. If this is too long, the server ends the connection, and this is a usual fault.
- The AAC library ignores incorrect data and does not tell it. Thus overseer examines the headers of the AAC frames itself. The header of the next frame must come directly after each frame.

If a server removes a full AAC frame from its stream, overseer cannot find this, because the frames have no numbers.

### Start of AAC

The first AAC frames after an interruption are not correct. We started the decoder at different positions of real streams on 2027-01-02, and compared the samples with those of a decoder that started earlier:

| Stream | Starts | Result |
|---|---|---|
| AAC-LC, 2 stations | 80 | Two frames are incorrect. The next ones are correct |
| HE-AAC v2, 1 station | 40 | The data for the stereo image came after 10 frames or less, and the samples were correct after 4 more frames or less |

overseer does not measure the first 3 frames of AAC-LC, and the first 24 frames of HE-AAC (approximately 1 s). In HE-AAC, a small difference of approximately -30 to -50 dB stays, because the decoder replaces a part of the signal with noise.

## Speed of the server

A player waits some time, and then plays. `Delivery::necessary_wait` is the time that it must wait after the first data, so that it does not stop later. `ahead` is the difference between the audio and the time. If it always decreases, the server is too slow.

## Security

All the data comes from a different computer, so do not trust it. Keep a limit for each size and each time. Show a text only after `clean_text`.

An address with a user name is refused, and there is no function for passwords yet. A server can send overseer to each `http` or `https` address, also to one in the local network. overseer sends only a request without secret data, and shows the address.

## Tests

The tests use simulated servers on the same computer. They test lost connections, silence, playlists, old servers, redirects, incorrect pages, certificates, a proxy, and a program that is too slow. `cargo xtask test-aac` also tests the streams with the real AAC library.

To read a real station, use this command:

```
cargo run --release -p overseer-input --example stream-test -- <address> [--time <seconds>] [--aac <library>] [--proxy <address>]
```

It shows the connection, the titles, the faults and the loudness. Do not add recordings of real stations to the repository.

On 2027-01-02, we read 8 streams of 6 stations with this program, through a proxy: MP3 with 24, 44.1 and 48 kHz, AAC-LC, HE-AAC v2 and FLAC. For 34 s of one MP3 station, the integrated loudness and the true peak agree with FFmpeg to 0.1 dB. After the addition of FLAC and Opus, we read 9 streams of 7 stations: 3 with Opus, 5 with FLAC in Ogg, and 1 with FLAC without a container.

These tests are not done yet: a real old Shoutcast server, xHE-AAC in a stream, operation for many hours, and a Raspberry Pi.
