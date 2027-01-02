# Test streams

These files contain our own calculated signal, and no radio programme: a tone of 1 kHz with a level of 0.25 in the left channel and 0.125 in the right one, 48 kHz, 1.5 s. The title is `Tone`, and the artist is `overseer`.

| File | Format |
|---|---|
| `stereo.opus` | Opus in Ogg, 64 kbit/s, 100 ms in each page |
| `stereo.flac` | FLAC without a container, 16 bits |
| `stereo.oga` | FLAC in Ogg, 16 bits, one frame in each page |

We made them with FFmpeg 6.1.1 and its encoders libopus and flac.

`aac.ts` and `aac.mp4` contain the frames of `crates/overseer-aac-sys/tests/streams/he-aac-v2.aac` four times, in MPEG-TS and in fragmented MP4. FFmpeg only changed the container.
