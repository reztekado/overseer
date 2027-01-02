# Developer guide

## Prepare your computer

1. Install Git, rustup and a C compiler:
   - On Fedora, use `sudo dnf install git gcc rustup pipewire-devel pipewire-jack-audio-connection-kit-devel`, then `rustup-init`. Open a new terminal after this step.
   - On Windows, install Git and [rustup](https://rustup.rs/), and the C++ build tools that rustup recommends.
2. Get the repository, and open a terminal in its main folder.
3. Install the correct Rust version. The file `rust-toolchain.toml` contains its number:

   ```
   rustup toolchain install
   ```

4. Install cargo-deny. Use the version in `.github/workflows/check.yml`:

   ```
   cargo install --locked cargo-deny@0.22.3
   ```

To start the program, use `cargo run`. To give it a command, write it after two hyphens, for example `cargo run -- measure sim:tone --time 10s`.

## Do the checks

Before you propose a change, do all the checks:

```
cargo xtask check
```

The same checks operate on GitHub for each proposed change. The code check and the tests operate on Fedora 44, Fedora 45 and Windows. If you change only documents, GitHub does not compile the program.

The target systems are Windows 10, Windows 11, and the last two supported Fedora releases. For Windows on x64, GitHub has only Windows Server. Thus the checks operate on Windows Server 2022 and 2025, and they are not a test on Windows 10 or Windows 11. Before a release, test the program on these two systems.

The target architectures are x86_64 and aarch64 (64-bit ARM). The Fedora checks operate on both. The slowest target processor is the Cortex-A53 of the Raspberry Pi 3, which has only the ARMv8.0 instructions. Do not set a compiler option that needs a newer processor.

You can also do one check at a time:

| Command | Task |
|---|---|
| `cargo xtask format` | Makes sure that the code has the standard format. To correct the format, use `cargo fmt --all` |
| `cargo xtask lint` | Does the strict code check. Each Clippy warning is an error |
| `cargo xtask test` | Does the tests |
| `cargo xtask test-pipewire` | Tests the PipeWire connection on Linux. Refer to [Sound cards](sound-cards.md). It is not a part of `cargo xtask check` |
| `cargo xtask test-jack` | Tests the JACK connection in the same way |
| `cargo xtask test-alsa` | Tests the ALSA connection in the same way |
| `cargo xtask test-aac` | Compiles and tests the separate AAC library. Refer to [AAC library](aac.md). It is not a part of `cargo xtask check` |
| `cargo xtask docs` | Compares the English and the Portuguese documents |
| `cargo xtask workflows` | Makes sure that GitHub cannot keep a compiled AAC library |
| `cargo xtask crates` | Checks the crates, their licences and known security problems |

## Folders

| Folder | Contents |
|---|---|
| `crates/overseer` | The program: command line, configuration file, logs, start and stop. Refer to [Core program](core.md) |
| `crates/overseer-cpu` | Selects the best processor instructions when the program starts |
| `crates/overseer-dsp` | Filters, spectrum and resampling |
| `crates/overseer-audio` | Loudness, true peak, levels, stereo and spectrum. Refer to [Audio measurements](audio-measurements.md), [Speech clarity](speech-clarity.md) and [Punch](punch.md) |
| `crates/overseer-fm` | MPX, pilot, stereo and RDS. Refer to [FM tuner](fm-tuner.md), [FM modulation](fm-modulation.md), [Stereo decoder](fm-stereo.md), [RDS receiver](rds.md), [Secondary channels](secondary-channels.md) and [Multipath reception](multipath.md) |
| `crates/overseer-rules` | The limits, and the comparison of the measurements with them. Refer to [FM limits](fm-limits.md) |
| `crates/overseer-input` | Streams, files and receivers. Refer to [Internet streams](streams.md), [MP3 decoder](mp3.md) and [FLAC and Opus decoders](flac-opus.md) |
| `crates/overseer-net` | Network connections. Refer to [Internet streams](streams.md) |
| `crates/overseer-sound` | Sound cards. Refer to [Sound cards](sound-cards.md) |
| `crates/overseer-report` | JSON and PDF reports |
| `crates/overseer-server` | Web page and alarms |
| `crates/overseer-sim` | Test signals with known values |
| `crates/*-sys` | One crate for each C library |
| `rules` | The limits, one file for each standard and edition |
| `native` | Version, checksum and options of each C library |
| `aac` | The source of the separate AAC library, with its own license. Refer to [AAC library](aac.md) |
| `speech` | The trained networks of the speech meter, with their own licences. Refer to [Speech clarity](speech-clarity.md) |
| `web` | Files of the web page |
| `doc/en`, `doc/pt` | The documents in English and in Portuguese |
| `xtask` | The build tool |
| `restricted` | The logo files, which have a different licence |

## Rules for the code

- The program uses the measurements. The measurements must not use the program, the server or the web page.
- Only `overseer-cpu` and the crates with a name that ends in `-sys` can contain unsafe code. The compiler refuses it in all the other crates.
- In `overseer-cpu`, unsafe code is only for the selection of the processor instructions. Each use must have `#[expect(unsafe_code)]` and a `SAFETY` comment. The measurements must not be in this crate.
- Only `overseer-net` and `overseer-server` can contain async code. The measurements never wait for the network.
- The program must compile without the `restricted` folder.
- Each source file starts with the line `// SPDX-License-Identifier: AGPL-3.0-only`.

## Receivers

A receiver implements the trait `Receiver` in `crates/overseer-input/src/receiver.rs`. The documents in the code describe each function. Obey these rules, because the accuracy of the measurements depends on them:

- Return the frequency, the sample rate and the gain that the receiver really uses, not the values that the program asked for.
- Do not change the samples. Give them in the format of the converter.
- Never hide a loss. `BlockWriter` counts the samples that it cannot put in the queue. If the driver loses samples, call `lose` before you write the next block. If you do not know how many samples are missing, use `Gap::Unknown`.
- Do not correct the crystal error in the driver. The measurements use `Settings::corrected`.

`RecordedReceiver` reads a file with 8-bit samples or a calculated signal. `overseer_sim::radio` calculates FM stations with known values. Use calculated signals for the tests. Do not add recordings of real stations to the repository.

`RtlSdrReceiver` uses the RTL-SDR dongles. The tests use a simulated dongle, with the Cargo feature `simulated`. `cargo xtask test` switches it on. To do a test with a real dongle, use this command with the frequency of a strong station in MHz:

```
cargo run --release -p overseer-input --example rtlsdr_test -- 104.5
```

On Windows, the dongle must have the USB driver WinUSB. Each user installs it with the tool Zadig.

The first stage of the FM receiver is `overseer_dsp::decimate`. It selects the station and divides the sample rate by 5. `overseer_dsp::converter` measures the level and the overload of the 8-bit converter. After a gap, call `restart` before you process the next block. [FM tuner](fm-tuner.md) describes the next stage.

## Fast code

1. Write a simple and correct reference version for the tests first.
2. To use the best processor instructions, implement `overseer_cpu::Kernel`, and start it with `Instructions::best()`. Write `#[inline(always)]` before `run` and before the functions that it calls in its loops.
3. Compare the results of all `Instructions::available()` in a test. They must agree in each bit.
4. On x86 processors, the program can use the base version (SSE2), AVX, AVX2 or AVX-512. Measure each version. Set `Kernel::AVX` and `Kernel::AVX512` so that the calculation uses only a version that is faster. AVX-512 is not always faster: for example, the spectrum uses AVX2.

The AVX-512 version operates on processors that also have VBMI2 (Intel Ice Lake or AMD Zen 4, and later ones). The first processors with AVX-512 decrease their clock frequency for the wide instructions, so they use AVX2. No version uses the FMA instructions, because they round differently.

## C libraries

The source code of each C library is in the folder `vendor` of its `-sys` crate, without changes. The folder `native` contains the versions, the checksums and the options, and the steps to change a version. The checks on GitHub refuse a changed file. If a library needs a different behaviour, write an adapter outside the folder `vendor`.

## Add a crate

The project owner must approve each crate from other persons before you use it. This rule also applies to the crates that it brings in.

1. Find the latest version of the crate, its licence, and all the crates that it brings in.
2. Ask the project owner for approval.
3. After the approval, add the crate to `[workspace.dependencies]` in `Cargo.toml`.
4. Add the approved names to the list in `deny.toml`. If necessary, add the licence. The licence must agree with AGPL-3.0-only.

For a new crate of overseer, add its name to `deny.toml`. If it is not a `-sys` crate, its `Cargo.toml` must contain `[lints]` with `workspace = true`.

## Change the versions of the tools

- **Rust:** change `rust-toolchain.toml`, and `rust-version` in `Cargo.toml`.
- **cargo-deny:** change the version and the checksum in `.github/workflows/check.yml`, and the version in this guide.
- **Fedora:** change the versions in `.github/workflows/check.yml` when the Fedora project releases a version or stops the support of one. The Linux checks operate in the official Fedora container images. Ubuntu is only the host of these containers.
- **GitHub actions:** change the commit and the version comment in `.github/workflows/check.yml`. The commit is exact, but a version tag can move. The project owner must approve each new version.

## The cache on GitHub

The checks keep compiled crates in a cache. An old cache must never change a result. Thus obey these rules:

- The cache contains only crates from other persons. Our own crates are always compiled again. Cargo compares file times, and with an old cache it can miss a change in our code.
- The key contains the system, the processor type, the versions of Rust and the C compiler, `Cargo.lock`, all the `Cargo.toml` files, the Cargo settings, `native`, and the workflow. If one of these changes, the checks do not use the old cache.
- Do not add `restore-keys`. They permit an old cache with a different key, and old files then collect.
- Only the main branch writes the cache.
- The packages from Fedora and the list of security problems for cargo-deny are never in the cache. Each run gets them again.
- A compiled C library must have its own cache, with a key that contains its version, its checksum, its options and the compiler version.
- The build of a release must not use a cache.

GitHub deletes a cache that no run used for 7 days.

## Change the documents

English is the main language. Each page in `doc/en` has a page with the same path in `doc/pt`. The first line of the Portuguese page contains a checksum of its English page.

1. Change the English page.
2. Make the same change in the Portuguese page.
3. Record that the Portuguese pages are current:

   ```
   cargo xtask docs --accept
   ```

If you cannot write Portuguese, do not do steps 2 and 3. The check then shows the page as not current, but it does not stop the change. Before a release, all the pages must be current, and `cargo xtask docs --strict` makes sure of that.
