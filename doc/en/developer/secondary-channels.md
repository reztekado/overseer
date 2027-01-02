# Secondary channels above RDS

`overseer_fm::secondary::Receiver` examines the MPX signal from 60 to 99 kHz. It finds the three upper subcarriers of RDS2 (66.5, 71.25 and 76 kHz), and also other signals, for example audio on a subcarrier. It measures the level of each signal. It does not decode the data of RDS2.

The sources are the standard IEC 62106, parts 1 (2018) and 2 (2021), and Recommendation ITU-R BS.643-4.

## Two questions

**Is a signal there?** The spectrum is the mean of the last 2 s. The noise increases with the frequency, and it is different for each station. Thus the noise curve comes from the same spectrum: a smooth curve through the parts without a signal. A signal is there if these two conditions are true:

- It has at least three times the noise power in a cell of 469 Hz.
- Its peak deviation is 150 Hz or more.

**Is it RDS2?** A receiver for the symbols examines each subcarrier with a signal. The steps are the same as for [RDS](rds.md). The answer is "RDS2" only if the receiver finds the blocks of the standard with their checkwords. This needs approximately 3 s more.

| `Kind` | Meaning |
|---|---|
| `Rds2` | Stream 1, 2 or 3 of RDS2 |
| `RdsCopy` | The data of the 57 kHz subcarrier at a different frequency. This is distortion or a reflection, and not RDS2 |
| `Unknown` | A different signal. It can also be RDS2 in the first seconds, or RDS2 that is too weak |

Reflections and distortion can also cause a signal of the type `Unknown`, for example at 76 kHz, which is four times the pilot. Look at the reception before you decide that the station sends this signal.

## Level

`deviation_hz` has two values. The real peak deviation is between them.

- For RDS2, the level comes from the symbols, without the noise. The definition and the uncertainty are those of [RDS](rds.md#measurements).
- For other signals, only the rms value is known. The peak is between 1.4 and 3 times this value. The ratio is 1.4 for FM, 2.1 for RDS and 2.3 for AM with a modulation of 100 %.

If two other signals are less than 1.9 kHz apart, they give one result.

## Use

1. Make a `Receiver` with `Tuner::sample_rate()`. Also make a receiver for RDS.
2. Call `process` with the output of the tuner for the two receivers.
3. After a gap, call `restart` for the two.
4. Call `signals` with the receiver for RDS. It gives `None` before the first 2 s, and an empty list if there is no signal.

The example `fm-tuner` shows the signals. It also compares the sum of RDS and these signals with the [limits of Anatel](fm-limits.md).

## Accuracy

The tests use calculated stations:

| Test | Result | Limit in the test |
|---|---|---|
| Level of RDS2, 1 to 7.5 kHz, one or three streams, little noise | error less than 0.1 % | 1 % |
| The same with a signal to noise ratio of 10 dB | error less than 1 % | 3 % |
| Full path with 8 bits, strong stereo signal | error less than 0.7 % | 2 % |
| FM, AM, a tone, and data of other types | `Unknown`, and the peak is in the range | The same |
| The symbols of RDS with data that has no blocks | `Unknown` | The same |
| Noise only, and a station with a level of -35 dB | No signal | No signal |

Three recordings of 3 s from a real station without RDS2 gave no signal. The largest noise cell was 1.4 times the curve.

## Known limits

- No real RDS2 station was available for a test.
- The receiver does not examine the frequencies below 60 kHz. In mono, Anatel permits secondary channels from 20 kHz.
- A signal that fills almost the full range from 60 to 99 kHz can look like noise.
- There was no comparison with a calibrated instrument, and no speed test on a Raspberry Pi.
