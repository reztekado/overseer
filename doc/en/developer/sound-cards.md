# Sound cards

The crate `overseer-sound` gives the samples of a sound card to the measurements. It has one interface for all the sound systems, so the measurements do not know which one operates.

## Status

| Sound system | Status |
|---|---|
| Simulated device, for tests | Ready |
| PipeWire on Fedora | Ready. Tested on Fedora with a Behringer UMC202HD at 192 kHz for 10 seconds |
| JACK on Fedora | Ready. Tested with a virtual sound card. Not tested with a real one |
| WASAPI on Windows, exclusive and shared mode | Ready. Tested with Wine and a virtual device. Not tested on Windows with a real card |
| ASIO on Windows | Ready. Tested with a simulated driver, and in Wine with the example driver of Steinberg. Not tested on Windows with a real card |
| ALSA on Fedora, recording only | Ready. Tested with a virtual device. Not tested with a real card |

PipeWire and WASAPI also have an output, only for listening. Refer to [Listening](#listening).

## The path of the samples

1. The sound system calls our code in its own thread, with the bytes of the device.
2. `queue::Writer` copies the samples into reserved memory.
3. The measurement calls `InputStream::read` in its own thread. The result is an event: a block, a gap, the end of the stream, or no samples during the time limit.
4. `Block::channel_f32` or `Block::channel_f64` converts one channel to floating point.

## Accuracy

- The library does not change a sample. A block contains the integer or the floating point number that the device supplied.
- The conversion to floating point is exact. Integers up to 24 bits can use 32-bit floating point. Integers with 32 bits must use 64-bit floating point, and `channel_f32` refuses them.
- Full scale is 1.0. The lowest integer gives -1.0, and the highest integer is one step below 1.0.
- The tests compare each conversion with a slow and simple reference version.

If you make the conversion faster, do not change the reference version. The results must stay equal, not only near.

## Lost samples

Each block has the position of its first frame. A frame contains one sample of each channel. Lost frames also count, so the position always agrees with the time of the device.

| Cause | Size of the gap |
|---|---|
| The counter of the device jumps forward | Exact |
| The queue is full, because the measurement is too slow | Exact |
| The counter of the device goes back, or the system reports a loss without a number | Not known |

The queue contains 2 seconds of samples or more.

## PipeWire

`overseer-pipewire-sys` contains a small C adapter. It uses the headers of PipeWire, and it opens the library at the first use. Thus the program also starts on a computer without PipeWire. PipeWire 1.6 or newer is necessary.

PipeWire always gives 32-bit floating point samples to overseer. These are exact for a card with up to 24 bits.

PipeWire can change the samples. The path is `Checked` only if all these conditions are true, and overseer looks at them again during the measurement:

- The card and PipeWire have the rate of the request. overseer asks PipeWire for this rate, and all the programs on the computer then use it.
- The card is the clock of PipeWire. If not, PipeWire adapts the rate of the card.
- The volume of the card and of our stream is 100 %, and mute is off.
- No other program is connected to our stream.

PipeWire has two volume values, and it does not tell which one it applies. Thus overseer requires 100 % for both. For a card with a volume control of its own, this is stricter than necessary.

If the measurement is too slow, the size of a gap is exact. If the card itself loses samples, PipeWire only estimates the number, and overseer reports the size as not known.

If a different program changes the rate, the stream ends with `RateChanged`.

## JACK

The crate `jack` opens the JACK library at the first use, and overseer never starts a JACK server. If no server operates, the error message tells it.

There are two types of addresses:

| Address | Meaning |
|---|---|
| `audio:jack:system:capture_1` | One output port. The device has one channel |
| `audio:jack:system` | All the output ports of one JACK program, in the sequence of JACK. `system` is the sound card |

The server sets the rate. If the rate is not the one of the request, overseer gives an error.

The path is `Direct` only if all these conditions are true:

- The library is the one of a real JACK server. PipeWire has a library that replaces it, and that is the usual one on Fedora. It does not tell if PipeWire changes the rate or the level. `overseer-jack-sys` reads the version text to find it.
- The samples come from the sound card, and not from a different program.
- No other program is connected to our ports, because JACK adds all the signals of a port.

overseer cannot see this condition. The user must make sure of it:

- The server uses the sound card directly, for example with `-d alsa -d hw:1`, and not through a network or an ALSA plug-in.

JACK does not change the samples between two programs. But the server converts the integers of the card to floating point, and it divides by 8,388,607 and not by 8,388,608. Thus the level of a 24-bit card is 0.000001 dB too high, and that of a 16-bit card is 0.0003 dB too high. The values are also rounded, so the test program can show more used bits than the card has. We found this in the source code of JACK 1.9.21. It has no effect on a measurement, but the samples are not bit-identical to those of the card. PipeWire does not have this difference.

If overseer itself is too late, the size of a gap is exact. If the card loses samples, or a different program is too slow, JACK only sends a message. overseer then reports a gap with a size that is not known. The message comes a little later than the loss, so the position of this gap is approximate. JACK sends the same message to all the programs, so sometimes our samples are complete.

If a port is disconnected, or its program stops, the stream ends with `Removed`. This also occurs when a program uses the "freewheel" mode of JACK. If the server stops, the stream ends with `Stopped`.

## WASAPI

The crate `wasapi` calls the Windows functions, so overseer needs no unsafe code here. The caller selects one of two modes, and overseer never changes it.

| Subject | Exclusive mode | Shared mode |
|---|---|---|
| Path | `Direct` | `SystemMixer` |
| Samples | The integers of the driver, without the Windows mixer | 32-bit floating point from the Windows mixer |
| Rate | The one of the request, if the driver has it | The one in the Windows settings. A different request is an error |
| Other programs | Cannot use the device | Can use the device |

In exclusive mode, overseer selects the format of the driver with the most bits. If the driver puts 24 bits in 32 bits, Windows uses the high part.

In shared mode, overseer asks for no conversion, and for no effects if the device permits it.

A thread of overseer looks for new samples each 10 ms. Windows keeps the samples of 200 ms, or less if the driver does not have so much memory. overseer does not let Windows wake the thread, because some USB devices have problems with that.

Windows gives the position of each block and a flag for a gap. The size of a gap is exact if the position jumps. If there is only the flag, or if the driver gives no position, the size is not known.

If the device is not there any more, the stream ends with `Removed`. If the user changes the rate in the Windows settings in shared mode, it ends with `RateChanged`.

Two Windows settings can prevent the recording, and the error message names them: the permission for exclusive mode in the properties of the device, and the access of desktop apps to the microphone.

The recording of the audio that other programs play (loopback) is not there yet.

## ASIO

ASIO is a registered trademark of Steinberg Media Technologies GmbH.

`overseer-asio-sys` contains a small C++ adapter and three interface files of the Steinberg SDK. Refer to `native/asio.md` for the licence. The driver comes from the maker of the sound card. overseer finds the drivers in the Windows registry.

- The address contains the name of the driver, for example `audio:asio:Driver name`. A device is one driver, with all its inputs.
- The path is always `Direct`, because Windows is not in it. Some drivers have a mixer or a level control in their own panel. overseer cannot see it, so the user must set it to the direct input.
- overseer selects the rate and reads it back. A rate that the driver does not have is an error.
- The driver selects the sample format. overseer reads integers with 16, 24 and 32 bits, also 24 bits in the low part of 32 bits, and 32-bit floating point.
- Many drivers put 24 bits in 32 bits, and ASIO does not tell it. Then the number of bits of the card is not known.
- overseer uses the block size that the driver prefers.

ASIO drivers do not know which program calls them, so only one driver can be open in a process. A second one gives an error. Many drivers also permit only one program at a time, and overseer shows the message of the driver.

To show the devices, overseer must open each driver for a short time. If a driver does not open, the list shows the reason.

A thread of the driver gives the samples, and the adapter copies them. A different thread of overseer opens the driver and does its requests:

| Message of the driver | What overseer does |
|---|---|
| The position jumps | Reports a gap with the exact size |
| Overload, but the position does not jump | Reports a gap with a size that is not known |
| Reset or resync, for example after a change in the panel | Opens the driver again, and reports a gap with a size that is not known |
| The driver does not open again | Ends the stream with `Removed` |
| A different rate | Ends the stream with `RateChanged` |
| No clock | Ends the stream with `Failed(-995)` |

If a driver stops without a message, overseer gets no more samples, and `InputStream::read` gives `Timeout`.

## ALSA

ALSA is for a computer without a sound server, for example a Raspberry Pi without a desktop. This connection is small, and new functions go into the PipeWire connection.

`overseer-alsa-sys` contains the ALSA functions that overseer needs. It opens the library at the first use, so the program also starts on a computer without ALSA.

- The address contains the name of the card and the number of the device, for example `audio:alsa:CODEC,0`.
- overseer uses only the direct device `hw:`, which has no conversions. The path is always `Direct`.
- overseer selects the format of the device with the most bits. Many cards have 24 bits, and the driver puts them in the high part of 32 bits. overseer then gives the 24 bits.
- If the device does not have the rate of the request, overseer gives an error.
- If a different program uses the device, overseer gives an error. PipeWire closes a card approximately 5 seconds after its last use.
- The level control of the card can change the level, also on this path. overseer does not read it or change it.

A thread of overseer looks for new samples each 10 ms. The driver keeps the samples of approximately 200 ms. If the thread is later than this, samples are lost. ALSA does not tell the number, so the size of the gap is not known.

If the card is not there any more, the stream ends with `Removed`.

## Listening

The trait `SoundOutput` opens an output device, or the usual device of the user. The output has 1 or 2 channels. The sound goes through the mixer of the computer, which converts the rate if this is necessary.

**Do not use the output for a measurement.** The samples are not exact, for these reasons:

- The clocks of the source and of the output are different. overseer keeps 0.2 seconds of sound in reserve. If the reserve becomes too large or too small, overseer makes some blocks of the output one frame shorter or longer.
- Samples above full scale are limited, and a value that is not a number becomes silence.

`OutputStream::write` never waits. If the output is too slow, overseer discards sound and gives the number of discarded frames. Thus listening does not delay a measurement. If the source is too slow, the output gives silence until the reserve is full again.

If the user removes the device, PipeWire selects a different one. On Windows, the output ends, and `OutputStream::is_ended` tells it.

A defective sound driver must not stop a measurement. Thus the core program must open the output in a process of its own.

## Rules for the thread of the sound system

This thread has a strict time limit. In it, do not:

- reserve or release memory
- wait, or use a lock
- open, read or write a file, or write to the log
- wake a different thread.

`queue::Writer` obeys these rules. The reader looks for new samples each 5 ms.

## Add a sound system

1. Make a type with the trait `SoundSystem`.
2. In `open_input`, refuse a setting that the device does not have. Never select a different rate or a different device.
3. Make a queue with `queue::queue`. Give the `Writer` to the thread of the sound system, and the `Reader` to `InputStream::new`.
4. Give the position of the device to `Writer::write`. If the system has no position, use `Writer::lost` to report a loss.
5. Set `PathState` correctly. Use `Direct` or `Checked` only if nothing can change the samples.
6. Call `Writer::end` with the reason when the device stops.
7. Put unsafe code only in a crate with a name that ends in `-sys`.

## Tests

`cargo test --package overseer-sound` does the tests. They need no sound card, because the simulated device supplies samples with known values. It can also lose samples, stop, change its rate, or be busy.

`cargo xtask test-pipewire` tests the PipeWire connection. It starts a PipeWire service of its own with a virtual device, so it does not change the sound of the computer. It compares each sample at 48 kHz and 192 kHz, and it changes the volume, changes the rate and removes the device. It also plays known samples to a virtual output and compares them. On Fedora, it needs the packages `pipewire`, `pipewire-utils` and `wireplumber`.

`cargo xtask test-jack` tests the JACK connection in the same way. It starts a JACK server with a virtual sound card at 48 kHz and 192 kHz, and then the JACK interface of PipeWire. A program in the test supplies known samples, and also makes losses and changes the connections. On Fedora, it also needs the packages `jack-audio-connection-kit` and `pipewire-jack-audio-connection-kit-libs`.

`cargo xtask test-alsa` tests the ALSA connection. The ALSA library reads a file with known samples, and the test compares each of them at 48 kHz and 192 kHz in four formats. This virtual device cannot lose samples and cannot be removed. Thus a simulated card in the usual tests does that. The list of the cards also needs a real card. On Fedora, the test needs the package `alsa-lib`.

`tests/asio.rs` tests the ASIO connection on Windows, with a simulated driver in the crate `overseer-asio-sys`. It compares each sample in five formats, and it makes losses, a reset, a removal and a change of the rate. The simulated driver changes the registry only for the test program. It does not use the Windows function that opens a driver. We tested this function in Wine, with the example driver of the Steinberg SDK.

There is no automatic test of WASAPI with samples, because GitHub has only Windows computers without a sound device. The tests there only make sure that the Windows functions answer. To test the samples without Windows, we used the Windows version of the test in Wine, with a virtual device of PulseAudio. In the same way, we played a tone and found no gap in it. Wine is not Windows, so this does not replace a test on Windows 10 and 11.

The computers of GitHub have no sound card. Thus each real sound system also needs a test by a person with a real card. For this test, use the example program:

```
cargo run --release --package overseer-sound --example sound-card-test
```

Without more words, it shows the devices. With the number or the address of a device after `--`, it records the device and shows the path, the gaps, the clock and the level. With `tone`, it plays a quiet tone.
