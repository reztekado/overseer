# Sound cards

The crate `overseer-sound` gives the samples of a sound card to the measurements. It has one interface for all the sound systems, so the measurements do not know which one operates.

## Status

| Sound system | Status |
|---|---|
| Simulated device, for tests | Ready |
| PipeWire and JACK on Fedora | Not started |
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

The computers of GitHub have no sound card. Thus each real sound system also needs a test by a person with a real card.
