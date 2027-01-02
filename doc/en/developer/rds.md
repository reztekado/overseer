# RDS receiver

`overseer_fm::rds::Receiver` finds the RDS data in the MPX signal of the [FM tuner](fm-tuner.md). It also measures the level, the frequency and the phase of the subcarrier. `overseer_fm::rds::data::Decoder` gives the meaning of the data.

The source is the standard IEC 62106, parts 1 (2018), 2 (2021), 4 (2018) and 6 (2023). Our summary of it is in [RDS standard reference](../../rds-standard-reference.md).

## Steps

| Step | Code in `rds` | Result |
|---|---|---|
| 1. Move 57 kHz to the frequency zero, and filter | `front` | I and Q samples, 12 kS/s |
| 2. Filter with the symbol shape of the standard, and find the time of each symbol | `timing` | 1187.5 symbols in each second |
| 3. Find the frequency and the phase of the suppressed subcarrier | `carrier` | Level and sign of each symbol |
| 4. Find the blocks, and correct errors | `blocks` | Groups of four blocks |
| 5. Decode the groups | `data`, `text`, `frequencies` | Station name, RadioText and the other data |

**The receiver does not need the pilot.** It finds the subcarrier from the RDS signal. Thus it also operates with a mono station, and with a station that does not connect RDS and the pilot.

**The steps 2 and 3 have no control loop.** Each value comes from the signal before and after it. Thus there is no time to lock, and a constant frequency error has no effect. The cost is a delay of approximately 0.9 s.

**Error correction.** The data is the difference between two symbols, so one wrong symbol gives two wrong bits. The receiver corrects only one wrong symbol in a block, and only if this symbol had less than half of the mean level. The standard permits the correction of more bits, but then wrong data is more frequent.

**Start.** The position of the blocks is known after three correct blocks at the correct distances in the last five. Noise alone gives this very rarely, and the receiver then finds its error in approximately 1 s.

## Measurements

`Receiver::measurement` gives the values of the last second. It gives `None` until the position of the blocks is known.

| Value | Definition |
|---|---|
| `deviation_hz` | Peak deviation of RDS for a message of zeros, without noise. This is how the standard gives the level. The peaks of other messages are not more than 2 % higher |
| `frequency_hz` | Frequency of the suppressed subcarrier. The crystal error of the receiver changes it |
| `signal_to_noise_db` | Level of a symbol compared with its noise |
| `phase` | Angle between the subcarrier and the third harmonic of the pilot, from -45 to 135 degrees. The standard asks for 0 or 90 degrees, ±10 degrees |

The level and the phase have an uncertainty for a probability of 95 %. It contains the noise of the signal and a constant part: 2 % of the level, and 0.5 degrees. The constant part is an estimate, because there was no comparison with a calibrated instrument. Some encoders do not have the exact symbol shape of the standard. For one real station, the level was 0.9 % too low because of this.

`Receiver::blocks` gives the error rate. It counts the errors before the correction. `counts` has all the blocks since the start, and `error_rate` has the last 10 s.

`Receiver::has_rds` tells if the signal contains RDS. The comparison with the [limits of Anatel](fm-limits.md) uses this.

## Data

The decoder uses a value only after it came two times, or when the text is complete. The clock and the data of other stations are exceptions: one correct group is sufficient. A different programme identification removes all the data.

| Data | Groups |
|---|---|
| Programme identification (PI), programme type (PTY), traffic programme (TP) | All |
| Station name (PS), traffic announcement (TA), dynamic programme type | 0A, 0B, 15B |
| Alternative frequencies (AF), methods A and B | 0A, and the application 0x6365 for frequencies from 64.1 MHz |
| Extended country code (ECC), linkage actuator | 1A |
| RadioText (RT) | 2A, 2B |
| Open data applications (ODA) | 3A |
| Clock time (CT) | 4A |
| Programme type name (PTYN) | 10A |
| Other stations (EON) | 14A, 14B |
| Long station name | 15A |
| Marked parts of the RadioText (RT+), enhanced RadioText (eRT) | The group that 3A gives |

`name_changes` counts the changes of the station name. The standard asks for a name that does not change.

## Use

1. Make a `Receiver` with `Tuner::sample_rate()`, and a `Decoder` with the station frequency.
2. Call `process` with the output of the tuner. Give each group to `Decoder::add`.
3. After a gap, call `restart`.
4. For a new station, make a new `Receiver` and a new `Decoder`.

The example `fm-tuner` shows all the values. Refer to [FM tuner](fm-tuner.md). Use 70 s or more to receive the clock, because a station sends it one time in each minute:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 70
```

## Accuracy

The tests use calculated stations with known data and values:

| Test | Result | Limit in the test |
|---|---|---|
| Level from 1 to 7.5 kHz, no noise | error less than 0.02 % | 0.1 % |
| Frequency, no noise | error less than 0.0001 Hz | 0.001 Hz |
| Phase, no noise | error less than 0.001 degrees | 0.1 degrees |
| Blocks with errors, signal to noise 10 dB | 1.8 % (perfect receiver: 2.1 %) | 3.5 % |
| Blocks with errors, signal to noise 8.6 dB | 10.2 % (perfect receiver: 9.2 %) | 12 % |
| Full path with 8 bits, strong stereo signal near 53 kHz, level 2 kHz | level error less than 7 Hz, no wrong block | 20 Hz |
| The same with a crystal error of 100 ppm | phase error 0.2 degrees | The uncertainty |

With random errors, the small differences from a perfect receiver are not important.

## Known limits

- The receiver does not decode the upper subcarriers of RDS2. A different part [finds and measures them](secondary-channels.md).
- The messages of the Traffic Message Channel (TMC) are in a different standard. The decoder only shows that the station has this application.
- The decoder does not compare the clock with the correct time, and does not give the country name.
- Reflections (multipath) change the level and the phase. The receiver does not find them. A different part [finds them](multipath.md).
- There was no comparison with a calibrated instrument, and no speed test on a Raspberry Pi.
