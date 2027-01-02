# FM modulation

`overseer_fm::modulation::Meter` measures the MPX signal of the [FM tuner](fm-tuner.md). It gives the carrier frequency, the peak deviation, the MPX power and the stereo pilot. The methods are those of Recommendation ITU-R SM.1268-5, Annex 2.

The meter gives the values only. `crates/overseer-rules` compares them with the limits. Refer to [FM limits](fm-limits.md).

## Values

| Function | Value | Time |
|---|---|---|
| `carrier_hz` | Mean frequency of the carrier, in Hz from the station frequency | 1 s |
| `peaks` | Largest deviation above and below the carrier, in Hz | 1 s |
| `pilot` | Deviation and frequency of the pilot, in Hz | 1 s |
| `power_dbr` | MPX power | 60 s |
| `short_power_dbr` | MPX power, only as information | 1 s |
| `largest_power_dbr` | Largest value of `power_dbr` | Since the start or the last `reset` |
| `frequent_peak_hz` | Deviation that more than 15 peaks reached, in Hz | 60 s |
| `largest_frequent_peak_hz` | Largest value of `frequent_peak_hz` | Since the start or the last `reset` |
| `statistics` | Distribution of the deviation in steps of 1 kHz, and the largest peaks | Since the start or the last `reset` |

A value is `None` until the meter has sufficient signal. The peaks start one second after the carrier, because the meter must know the carrier first.

## Methods

**Carrier.** The meter calculates a mean with a Hann window of one second. Thus the bass has almost no effect: a tone of 20 Hz with the deviation 75 kHz changes the result by less than 2.4 Hz.

**Peak deviation.** The highest value is almost always between two samples. The meter calculates the curve between the samples near each high value. It measures the full band of the tuner, without a detector delay, and it does not ignore short peaks. The recommendation uses the maximum.

**Frequent peaks.** Anatel ignores peaks that occur 15 times or less in one minute, but it does not tell how to count them. The meter uses the largest deviation in each 10 ms of the last 60 s, and gives the 16th largest of these values. This is a choice of overseer. A long peak can count more than one time.

**Distribution.** `part_above(77)` gives the part of the samples with a deviation of 77 kHz or more. The recommendation uses the value 0.000001 (1e-6) and a time of 15 minutes or more. The distribution uses the samples and not the curve between them.

**MPX power.** 0 dBr is the power of a sine with the peak deviation 19 kHz. The value is the mean of the last 60 s, and it changes each 0.1 s.

**Pilot.** The meter compares the signal with a tone of 19 kHz. It finds the frequency first and corrects it, so a frequency error does not decrease the level. The frequency is that of the receiver clock: an error of 1 ppm changes it by 0.019 Hz. To correct this, refer to [Crystal error](fm-tuner.md#crystal-error). Below 750 Hz deviation, the meter gives no frequency.

## Use

1. Make a `Meter` with `Tuner::sample_rate()`.
2. Call `process` with the output of the tuner. The size of the blocks does not change the results.
3. After a gap, call `restart`. This keeps the distribution and the largest values.
4. For a new station, make a new `Meter`. To start a new measurement of the same station, call `reset`.

The example `fm-tuner` shows all the values. Refer to [FM tuner](fm-tuner.md).

## Accuracy

The tests use calculated stations. "Full path" is a receiver with 8 bits and noise, at the level -3 dB.

| Test | Result | Limit in the test |
|---|---|---|
| Curve between the samples, tones from 19 kHz to 120 kHz | error less than 0.005 % | 0.005 % |
| Full path, carrier | error less than 1 Hz | 1 Hz |
| Full path, pilot level, with audio and RDS | error less than 2 Hz | 2 Hz |
| Full path, pilot frequency | error less than 0.005 Hz | 0.005 Hz |
| Full path, MPX power | error less than 0.001 dB | 0.005 dB |
| Full path, peak deviation from 20 kHz to 100 kHz | 0.4 to 0.5 kHz too high | 0.9 kHz |
| Distribution of a sine | error less than 0.001 | 0.001 |

The recommendation permits an error of 2 kHz for deviations up to 80 kHz, and 0.2 dB for the MPX power near 0 dBr.

All the processors give the same result.

## Known limits

- **Noise increases the peak deviation.** In the test, this is 0.4 to 0.5 kHz. A weak station has a larger error.
- **Multipath reception and a strong station at a distance of 200 kHz also change the values.** The meter does not find them. A different part [finds multipath reception](multipath.md).
- There was no comparison with a calibrated FM instrument, and no speed test on a Raspberry Pi.
