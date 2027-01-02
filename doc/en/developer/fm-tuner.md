# FM tuner

The tuner changes the samples of a receiver into the MPX signal of one FM station. The MPX signal contains the audio, the pilot, the stereo difference signal and RDS. The FM measurements use it. Refer to [FM modulation](fm-modulation.md).

The code is in `crates/overseer-fm`. The stereo decoder and the RDS decoder do not exist yet.

## Steps

| Step | Code | Result |
|---|---|---|
| 1. Select the station | `overseer_dsp::decimate` | I and Q samples, 480 kS/s |
| 2. Calculate the angle between each two samples | `overseer_fm::demodulator` | Mean frequency between the samples |
| 3. Filter | `overseer_fm::demodulator` | MPX signal from 0 to 100 kHz |
| 4. Subtract the known offset of the receiver | `overseer_fm::tuner` | Difference from the station frequency, in Hz |

The angle is the exact mean of the frequency between two samples. Thus strong modulation causes no distortion. But a mean decreases the high frequencies, by 0.2 dB at 57 kHz. The filter in step 3 corrects this. It also removes the noise above 120 kHz.

The tuner has no de-emphasis, no automatic gain and no noise reduction, because the measurements need the original signal.

## Use

1. Set the centre of the receiver 600 kHz above or below the station, with 2.4 MS/s.
2. Make a `Tuner` with the station frequency and the real values of the receiver. If you know the crystal error, use `Settings::corrected`.
3. Call `process` with the samples. The size of the blocks does not change the results.
4. After a gap, call `restart` before you process the next block.

The output is in Hz. Its mean is the frequency error of the carrier. The difference from the mean is the deviation.

The output sample `n` has the time of the receiver sample `5 n + 79.5`.

To do a test, use this command with a dongle, or with a recording of the program `rtl_sdr`, its station and its centre in MHz:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 recording.bin 105.1
```

It shows the level, the carrier, the pilot, the deviation and the MPX power. A recording must have a length of more than 2 s. These values are only for information.

## Accuracy

The tests use calculated stations with known values:

| Test | Result | Limit in the test |
|---|---|---|
| Level from 0 to 100 kHz | error less than 0.002 dB | 0.002 dB |
| Noise from 120 kHz to 240 kHz | less than -80 dB | -80 dB |
| Demodulator only, six tones, 75 kHz deviation | error less than 2 Hz | 2 Hz |
| Full path with 8 bits and noise, five tones, level -3 dB | error of each tone less than 0.5 Hz | 3 Hz |
| The same with three other stations, level -16 dB | error of each tone less than 2.1 Hz | 10 Hz |
| Peak of a tone with the deviation 75 kHz, level -3 dB | 0.5 kHz too high | 0.7 kHz |

Recommendation ITU-R SM.1268-5 permits an error of 2 kHz for deviations up to 80 kHz.

The noise of the receiver causes almost all of the error of the peak. The tests compare this noise with that of an ideal demodulator.

All the processors give the same result for the same samples and the same filter values.

## Known limits

- **Noise increases the peak deviation.** It is larger if the station is weak.
- **A strong station at a distance of 200 kHz causes errors.** The filter removes signals only from 280 kHz.
- **Multipath reception changes the signal.** The tuner does not find it and does not correct it.
- There was no comparison with a calibrated FM instrument, and no speed test on a Raspberry Pi.
