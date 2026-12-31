# Sound cards

The crate `overseer-sound` gives the samples of a sound card to the measurements. It has one interface for all the sound systems, so the measurements do not know which one operates.

## Status

| Sound system | Status |
|---|---|
| Simulated device, for tests | Ready |
| PipeWire on Fedora | Ready. Tested on Fedora with a Behringer UMC202HD at 192 kHz for 10 seconds |
| JACK on Fedora | Not started |
| WASAPI and ASIO on Windows | Not started |
| ALSA on Fedora, recording only | Not started |

The crate has only inputs now. Outputs, for listening, come later.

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

`cargo xtask test-pipewire` tests the PipeWire connection. It starts a PipeWire service of its own with a virtual device, so it does not change the sound of the computer. It compares each sample at 48 kHz and 192 kHz, and it changes the volume, changes the rate and removes the device. On Fedora, it needs the packages `pipewire`, `pipewire-utils` and `wireplumber`.

The computers of GitHub have no sound card. Thus each real sound system also needs a test by a person with a real card. For this test, use the example program:

```
cargo run --release --package overseer-sound --example sound-card-test
```

Without more words, it shows the devices. With the name of a device after `--`, it records the device and shows the path, the gaps, the clock and the level.
