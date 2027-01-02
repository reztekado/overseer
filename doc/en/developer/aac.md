# AAC library

overseer does not contain an AAC decoder. The license of the decoder does not agree with the GPL license of the RTL-SDR driver, and AAC can need a patent license. Thus the decoder is a separate library. We publish it in a zip file of its own, with its licence texts and source code. Each user can also compile it. The user instructions are in [aac/README.md](../../../aac/README.md).

**Never put a compiled AAC library together with overseer.** It must not be in the repository, in the zip file of the programs or in a cache on GitHub. Only the [test build](releases.md#the-test-build) publishes it. Git ignores the file names of the library.

## Parts

| Part | Contents |
|---|---|
| `aac` | The source of the library, with the MIT license. It has its own workspace, so the overseer program never contains the decoder |
| `crates/overseer-aac-sys` | Opens the library file and calls it. It is a part of overseer |

The decoder is the Rust decoder of Android. Cargo downloads it from one exact commit of the `fdk-aac` repository on GitHub. Our repository has no copy of it.

The decoder calculates with 32-bit floating point numbers. The library switches off the loudness normalization, the dynamic range control and the limiter, because they change the level. Thus a sample can be above full scale. The loudness that the stream declares is available as a separate value.

## Use in the code

1. Make the path from the folder of the program and `FILE_NAME`. Open the library with `Library::open`. `OpenError::Missing` is a usual condition.
2. Call `Library::self_test` one time for each new file. It decodes a tone and compares the level, the frequency and the noise.
3. Open one `Decoder` for each stream. Give the data to `decode` until the result is `NeedData`.
4. Do not measure a frame with `replaced`. Its data was damaged, and the decoder calculated a replacement.

A damaged library file can stop the full process. Do steps 1 and 2 for a new file in a separate process.

In HE-AAC v2, the first frame can have the name HE-AAC, because the decoder finds the stereo data later.

## Tests

`cargo xtask test` uses a simulated library without AAC, so that it does not need the decoder. It tests a correct library, a missing file, a damaged file, an incorrect version and incorrect audio.

This command compiles the real library in the folder `target`, and tests it on your computer. Read [aac/README.md](../../../aac/README.md) first:

```
cargo xtask test-aac
```

To test a library that is already compiled, give its path: `cargo xtask test-aac <library>`.

The tests use a tone that we calculated, in AAC-LC, HE-AAC, HE-AAC v2 and xHE-AAC. We made these streams with the encoders of the same Fraunhofer source. Do not add recordings of stations to the repository.

To decode a file with ADTS or LOAS headers, and to see its data and levels, use the test program:

```
cargo run --release -p overseer-aac-sys --example aac-test -- <library> <file>
```

## The checks on GitHub

The job "AAC library" compiles the real library with `aac/build.sh` and `aac/build.cmd`, on the same systems as the other tests. It then does the tests above. It operates for a proposed change that can have an effect on the library, after each merge, and for each release.

The compiled library of this job must disappear with its computer. Only the workflow of the test build can store the library, for its own zip file. These two checks make sure of that:

- `cargo xtask workflows` refuses a job that has the real library and uses an action that can store files. Only the checkout action is permitted there. In `test-build.yml`, such a job can also use the action upload-artifact.
- The job "Code check and tests", which writes the cache, stops with an error if it finds a compiled decoder in the folders of the cache.

## Change the version of the decoder

1. Change the commit in `aac/Cargo.toml` and in `DESCRIPTION` in `aac/src/lib.rs`.
2. Compare the file `NOTICE` with the one in the folder `rust` of the new commit.
3. Start `cargo update` in the folder `aac`. The project owner must approve each new crate. The list is in `aac/deny.toml`.
4. Do `cargo xtask test-aac`.

If you change a C function or the structure `Frame`, increase `INTERFACE_VERSION` in `aac/src/lib.rs` and in `crates/overseer-aac-sys/src/lib.rs`. overseer then refuses an old library with a clear message.
