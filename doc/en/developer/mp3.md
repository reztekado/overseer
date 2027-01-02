# MP3 decoder

overseer decodes MPEG-1, MPEG-2 and MPEG-2.5 layer III with the C library mpg123, which is a part of the program file. [native/mpg123.md](../../../native/mpg123.md) contains its version, its licence and its options.

## Parts

| Part | Contents |
|---|---|
| `crates/mpg123-sys` | The source of mpg123, and the interface that decodes one frame |
| `crates/overseer-input/src/mp3.rs` | Finds the frames, and finds the samples that are not correct. Use this part |

mpg123 calculates with 32-bit floating point numbers. The decoder does not change the level, and it does not limit or resample the signal. Thus a sample can be above full scale. ReplayGain values are available in `Info`, but the decoder does not apply them.

## Use in the code

1. Open one `Decoder` for each stream.
2. Give the data to `decode` until the result is `NeedData`. The blocks can have any size. Remove the song titles of the radio server (ICY metadata) first.
3. Do not measure a frame with an `interruption`. Its samples are silence, or they start from silence.
4. After a new connection, call `data_lost`.
5. At the end of a file, call `finish` until the result is `NeedData`.

`info` gives the data of the encoder, if the stream has an information frame: the name of the encoder, its delay and the ReplayGain. The decoder removes no samples at the start or the end. The delay of the decoder is the constant `DELAY`, 529 samples.

## Interruptions

An MP3 frame can use up to 511 bytes of the frames before it. Its first 1056 samples also contain a part of the audio before it. Thus an interruption changes more than one frame, frequently two to four. `interruption` has a value until the samples are correct again:

| Value | Reason |
|---|---|
| `Start` | The stream started, and the data before the start is not known |
| `Lost` | Some bytes are missing, or `data_lost` was called |
| `Damaged` | The data is not valid, the checksum is not correct, or a sample is more than 24 dB above full scale |
| `NewFormat` | The sample rate or the number of channels changed |

The decoder gives a frame when it has the header of the next frame. To find the first frame, it examines three frames, because audio data can look like a header.

The decoder cannot find all the damage:

- If full frames are missing, the decoder finds this only when the next frame needs the missing data. In a test with a 128 kbit/s stream, it found 44 of 60 losses of one frame. Up to three frames then had incorrect samples. `data_lost` prevents this problem.
- Most bit errors in the audio data cannot be found, because the checksum does not include this data. TCP connections do not have such errors.

Some encoders write incorrect checksums. A checksum is a reason for `Damaged` only if the stream had a correct checksum before.

## Accuracy

We compared the decoder on 2027-01-02 with the method of ISO/IEC 11172-4. The limits for full accuracy are an RMS error of 8.8e-6 and a maximum error of 6.1e-5, relative to the full scale from -1 to +1.

| Stream | Reference | RMS error | Maximum error |
|---|---|---|---|
| `compl.bit`, the official ISO/IEC 11172-4 test | Official, 24 bits | 2.2e-8 | 1.7e-7 |
| 9 other ISO streams: `he_32khz`, `he_44khz`, `he_48khz`, `he_free`, `hecommon`, `si`, `si_block`, `si_huff`, `sin1k0db` | minimp3, 16 bits | 4.9e-6 or less | 1.6e-5 or less |
| 5 MPEG-2 streams | minimp3, 16 bits | 4.4e-6 or less | 7.8e-6 or less |
| Intensity stereo at 8, 24 and 48 kHz, and mono as intensity stereo | MAD or l3dec, 24 bits | 7.7e-8 or less | 8.8e-7 or less |

The 16-bit references have a rounding error of 4.4e-6, so that they cannot show a smaller value. Only the first line is the official test. We do not have the official references for MPEG-2 (ISO/IEC 13818-4).

These results have known limits:

- In the ISO stream `he_mode`, which changes between mono and stereo, 2 of 114 parts are different from the reference. The decoder marks them with `NewFormat`.
- In the streams `test45` and `test46` of minimp3, which have intensity stereo, 14 parts of each one are different. mpg123, FFmpeg, Symphonia and minimp3 do not agree there, and we have no official reference.

The test streams come from the [mpg123 project](https://scm.orgis.org/mpg123/test/compliance/) and the [minimp3 project](https://github.com/lieff/minimp3). They are not in our repository, because we do not know if we can distribute them.

### Selection of the decoder

The project owner wanted the Rust library Symphonia only if it is as accurate as mpg123. Symphonia 0.6.1 passes the official test with an RMS error of 2.9e-8. But it gives incorrect samples for the mixed blocks of `si_block` (RMS 0.18), it cannot open free format, and it refuses the frames after a change between mono and stereo. Thus overseer uses mpg123.

## Speed

The assembler files of mpg123 are not in overseer. On an x86 server, the C version decoded a 128 kbit/s stream approximately 700 times faster than real time. The AVX version is approximately 1.6 times faster than the C version, but its samples are not the same in each bit. A test on a Raspberry Pi is not done yet.

## Tests

The tests use three short streams with a calculated signal. They compare the samples with a constant checksum, so that each processor must give the same bits. To decode a file, and to see its data, its levels and its interruptions, use this command:

```
cargo run --release -p overseer-input --example mp3-test -- <file> [output]
```

After a change of the mpg123 version, do the accuracy test again with `output`, which contains the samples. If only the last bits changed, correct the checksum in `crates/overseer-input/tests/mp3.rs`.
