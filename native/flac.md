# libFLAC

The build file is `crates/flac-sys/build.rs`. The library is a part of the overseer program file. overseer uses only its decoder.

- **Version:** 1.5.0
- **Source:** <https://downloads.xiph.org/releases/flac/flac-1.5.0.tar.xz>
- **SHA-256 of this file:** `f2c1c76592a82ffff8413ba3c4a1299b6c7ab06c734dee03fd88630485c2b920`. The list of checksums of the Xiph.Org Foundation has the same value.
- **Files:** the C files and the header files that the decoder needs, `COPYING.Xiph` and `AUTHORS`. The command line programs, the encoder and the files for special processor instructions are not here.
- **Licence:** BSD-3-Clause. The programs in the source file have a different licence, but overseer does not use them.

The options are in `crates/flac-sys/adapter/config.h` and in the build file:

| Option | Reason |
|---|---|
| `FLAC__HAS_OGG 0` | overseer reads Ogg itself, so that it finds each missing page. Thus it does not need the library libogg |
| No processor-specific files | The C version is sufficiently fast. Each version gives the same samples, because FLAC uses whole numbers |
| `NDEBUG` | Without it, the library writes messages for damaged data |

On Windows, `win_utf8_io.c` is also a part of the build. libFLAC needs it to open files, but overseer does not use this function.

## The adapter

libFLAC usually reads a file and searches for the frames itself. If a frame is missing, it can add silence. `crates/flac-sys/adapter/adapter.c` gives it one full frame for each call, and removes the memory of the last frame first. Thus overseer knows the result of each frame, and there is no silence that the station did not send. The adapter also changes the whole numbers to 32-bit floating point numbers. This is exact for 24 bits or less.

After a change of the version, examine `FLAC__stream_decoder_flush` and `read_frame_` in `stream_decoder.c`, because the adapter needs their behaviour. Then do the official test again. Refer to [FLAC and Opus decoders](../doc/en/developer/flac-opus.md).
