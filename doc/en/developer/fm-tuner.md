# FM tuner

The tuner changes the samples of a receiver into the MPX signal of one FM station. The MPX signal contains the audio, the pilot, the stereo difference signal and RDS. The FM measurements use it. Refer to [FM modulation](fm-modulation.md).

The code is in `crates/overseer-fm`. For RDS, refer to [RDS receiver](rds.md). For the audio, refer to [Stereo decoder](fm-stereo.md).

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

It shows the level, the carrier, the pilot, the deviation, the MPX power, the effect of [reflections](multipath.md), the levels of the [audio](fm-stereo.md), RDS and the [signals above RDS](secondary-channels.md). A recording must have a length of more than 2 s. It also compares the values with the limits of the ITU and of Anatel. Refer to [FM limits](fm-limits.md).

## Crystal error

The crystal of the receiver controls each frequency. Its error is in ppm (parts per million): 1 ppm is 100 Hz at 100 MHz. The error is negative if the crystal is too slow. A station then seems to be at a frequency that is too high.

If you measured the error, give it to the program together with its uncertainty:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 --ppm -2.66 0.26
```

The program corrects the centre and the sample rate, and shows the carrier with its uncertainty, for example `-54 Hz ±32 Hz`. The uncertainty is the sum of that of the crystal and 4 Hz for the measurement. Without `--ppm`, there is no correction, and the uncertainty is the tolerance of the crystal:

| Receiver | Tolerance | At 100 MHz |
|---|---|---|
| RTL-SDR Blog dongle, if the dongle gives this name | 3 ppm | 300 Hz |
| All other dongles and all recordings | 100 ppm | 10 kHz |

Some RTL-SDR Blog V3 dongles give a different name. If you know that the dongle is such a V3, but you did not measure its error, use `--ppm 0 3`.

In the code, use `CrystalError::measured` or `CrystalError::unknown`, and then `Settings::corrected`.

### Measure the error

The program [kalibrate-rtl](https://github.com/steve-m/kalibrate-rtl) compares the crystal with GSM base stations. Its last line is, for example, `average absolute error: -2.660 ppm`. Use this number without a change, because the sign is the same as in overseer. The source code of kalibrate-rtl and a test in `crates/overseer-input/tests/calculated_station.rs` agree on this.

1. Operate the dongle until its temperature is stable.
2. Measure two or more base stations.
3. Use the mean of the results as the error.
4. For the uncertainty, add these values:
   - the largest distance between the mean and a result
   - 0.05 ppm, the tolerance of a base station that the kalibrate-rtl guide gives
   - the change that you expect from the temperature and the age of the crystal since the measurement.

The line `average [min, max]` of kalibrate-rtl is in Hz. It shows only the noise of one measurement, and is not the full uncertainty.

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
- **Multipath reception changes the signal.** The tuner does not correct it. A different part [finds it](multipath.md).
- There was no comparison with a calibrated FM instrument, and no speed test on a Raspberry Pi.
