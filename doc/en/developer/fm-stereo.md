# Stereo decoder

The stereo decoder changes the MPX signal of the [FM tuner](fm-tuner.md) into the audio of the left and the right channel. The code is in `overseer_fm::stereo`. The format of the signal is that of Recommendation ITU-R BS.450-4, 2.2.

## Steps

| Step | Result |
|---|---|
| 1. Find the phase of the pilot for each 10 ms, from 0.21 s of the signal | Phase of the 38 kHz subcarrier |
| 2. Multiply the MPX signal by a wave with two times the phase of the pilot | Difference signal S = (left - right) / 2 |
| 3. Filter the MPX signal and the result of step 2, and divide the sample rate by 10 | M = (left + right) / 2 and S, up to 15 kHz, 48 kS/s, with the de-emphasis |
| 4. Calculate M + S and M - S | Left and right |
| 5. Remove the constant value | Audio without the frequency error of the carrier |

- There is no control loop. Thus the decoder has no time to lock, and the audio has no effect on the phase.
- The same filter is used for M and S, so it does not decrease the stereo separation.
- **Without a pilot, the two channels have the same mono audio.** The pilot must have a deviation of 750 Hz or more, and its phase must be stable. If the pilot starts or stops, S changes its level in 10 ms or more, so there is no click.
- The decoder does not mix the channels if the reception is weak. Many radios do this to decrease the noise. overseer shows the signal of the station as it is.

## Use

1. Make a `Decoder` with the sample rate of the tuner and the de-emphasis.
2. Call `process` with the output of the tuner. It writes the audio at the end of `left` and `right`. The size of the blocks does not change the results.
3. After a gap, call `restart` before you process the next block.

The level 1 (0 dB) is a deviation of 75 kHz, before the de-emphasis. A value can be larger than 1 if the station has too much deviation. The decoder does not limit it.

The output sample `n` after the start has the time of the MPX sample `10 n + 1253`. The audio comes approximately 0.12 s after the signal.

The sample rate of the audio is one tenth of that of the tuner. If you corrected the crystal error, it is not exactly 48 000 Hz. To play the audio, a sound card needs an additional change of the sample rate.

## De-emphasis

A station increases the high frequencies before the transmission. The de-emphasis must have the same time constant:

| `Deemphasis` | Use |
|---|---|
| `Us50` (default) | Brazil: 50 µs is the preferred value (Anatel, Ato nº 8104/2022, Anexo I, 1.1.3). Also Europe (BS.450-4) |
| `Us75` | United States of America (BS.450-4) |
| `None` | The signal of the station without a change |

If the station uses a different value, the level of the high frequencies is wrong. overseer cannot find the value from the signal.

The usual digital version of this filter is not exact near 15 kHz. Here, the de-emphasis is a part of the low-pass filter of step 3, and it agrees with the analog filter.

## Listen to a station

The example `fm-tuner` shows the levels of the audio. To also write it into a WAV file, use `--audio` with the name of a new file:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 30 --audio station.wav
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 recording.bin 105.1 --audio station.wav --de-emphasis 75
```

The file has two channels, 48 kHz and 32-bit floating-point numbers. The program does not change a file that exists. After a gap in the reception, the audio continues without silence.

## Accuracy

The tests use calculated stations with known values:

| Test | Result | Limit in the test |
|---|---|---|
| Level from 0 to 15 kHz, compared with the ideal de-emphasis | error less than 0.003 dB | 0.003 dB |
| Pilot, RDS and all signals from 16.65 kHz | -80 dB or less | -79 dB |
| One channel only, 30 Hz to 15 kHz: signal in the other channel | -97 dB or less | -70 dB |
| The same: error in the channel with the tone | -71 dB or less | -70 dB |
| Pilot error of 4 Hz and carrier error of 2 kHz | error -83 dB or less | -70 dB |
| Full path with 8 bits and noise, level -3 dB and -15 dB | noise within 1 % of an ideal receiver | 5 % |

0 dB is a deviation of 75 kHz. The step that removes the constant value decreases 20 Hz by 0.01 dB.

All the processors give the same result for the same samples.

Three recordings of a real station, 3 s each, were decoded as stereo. For one of them, the audio was compared with that of the earlier program Desvio75: the levels agree within 0.002 dB from 30 Hz to 15 kHz.

## Known limits

- The stereo separation of a real station also depends on the filters in the receiver and on [multipath reception](multipath.md). Its value is not measured yet, because it needs a test signal in one channel only.
- The decoder uses the phase of the pilot that the station sends. It does not measure or correct a phase error between the pilot and the subcarrier. Such an error decreases S.
- There was no speed test on a Raspberry Pi.
