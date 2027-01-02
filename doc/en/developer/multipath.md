# Multipath reception

`overseer_fm::multipath::Meter` examines if reflected waves change the signal of an FM station. The methods are those of Recommendation ITU-R SM.1268-5, Annex 2, § 1.1, § 2.2 and § 3.1.

The transmitter has a constant amplitude. A reflected wave arrives later than the direct wave. For some frequencies it makes the signal stronger, and for other frequencies weaker. The modulation moves the frequency, so the amplitude changes. Strong reflections cause errors in the deviation and in the other FM measurements.

The result tells if the place and the antenna are good for a measurement. It is not a limit for the station.

## Values

All the values are mean values of the last 10 s, or of a shorter time at the start. The first result comes after one second.

| Value | Meaning | Unit |
|---|---|---|
| `am_depth` | One half of the difference between the largest and the smallest amplitude in 0.1 s, compared with the mean amplitude | % |
| `noise` | The largest part of `am_depth` that noise can cause | % |
| `curve.response` | Channel response: one half of the difference between the highest and the lowest level in the curve, compared with the level at the carrier | % |
| `curve.gradient` | Largest slope of the curve | %/kHz |
| `curve.range_hz` | Lowest and highest frequency that the modulation reached for a sufficient time | Hz |

The curve shows the mean level for each frequency. It is `None` if the modulation is too low.

## Methods

**Sample rate.** The recommendation asks for 1 MS/s or more. The samples of the station have a rate of 480 kS/s, and they contain the full signal, because the filter of the [tuner](fm-tuner.md) keeps nothing above 240 kHz. The meter calculates two samples between each two, for a rate of 1.44 MS/s.

**Curve.** The meter calculates the frequency between each two samples and the mean of their amplitudes. It puts them into classes of 1 kHz, up to 75 kHz from the carrier. A class must have 0.5 ms of signal in one second. The mean removes almost all of the noise. The gradient is the slope of a line through 10 classes.

**Noise.** Noise always increases the AM depth, because the AM depth uses the largest and the smallest amplitude. The meter measures the changes of the amplitude between 165 and 200 kHz, where reflections have almost no effect. From this, it calculates the peaks of the noise. Without noise, the AM depth is between `am_depth - noise` and `am_depth`.

## Comparison with the ITU condition

`overseer_rules::itu::reflections` uses the decision chart of the recommendation (Figure 6):

1. If the AM depth is not more than 5 %, the reflections are sufficiently weak.
2. If not, the channel response must be more than one half of the AM depth. This shows that the delay is short, approximately 10 µs or less.
3. For a short delay, the gradient must not be more than 0.4 %/kHz. This is the same as a product of amplitude and delay of 64 % µs.

The result is `NotSure` in these conditions:

- The measurement is shorter than 10 s.
- The values are too near to a limit, for example because of the noise.
- The reflections seem weak, but the width of `range_hz` is less than 115 kHz. Without sufficient modulation, they are not fully visible. The value comes from Figure 7.

`Outside` tells that the reception is not good for a measurement. Noise that is not in the estimate, or a different station near the same frequency, can also be the cause.

## Use

1. Make a `Meter` with `Tuner::sample_rate()`.
2. After each call of `Tuner::process`, call `process` with `Tuner::station()`.
3. After a gap, call `restart`. The complete seconds before the gap stay in the result.
4. For a new station, make a new `Meter`. If you move the antenna, do the same.

The example `fm-tuner` shows the values. Use 11 s or more:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 15
```

To decrease the reflections, change the height or the direction of the antenna, or use an antenna with more directivity. Then measure again.

## Accuracy

The tests use calculated stations with reflections, a receiver with 8 bits and noise, at the level -3 dB. They compare the results with the exact values from the equation of two waves. The delays are 1.25, 5 and 10 µs, and the amplitudes are 5, 10 and 20 %.

| Test | Result | Limit in the test |
|---|---|---|
| Channel response | error less than 0.1 % | 0.2 % |
| Gradient | error less than 0.006 %/kHz | 0.02 %/kHz and 2 % of the value |
| AM depth | 0.9 to 1.2 % too high, from the noise | the range of `noise` |
| Clean stereo station, channel response | 0.04 % | 0.1 % |

Three recordings of a real station with an RTL-SDR dongle have a length of 3 s each. Two of them have no overload: the channel response is 0.7 % and the gradient is 0.07 %/kHz. This is the sum of the effects of the dongle and of the reception. The example uses these two values as the uncertainty for the dongle, and this is an estimate.

All the processors give the same result.

## Known limits

- **A weak signal gives no sure result.** With the dongle, the noise alone gives an AM depth of 4 to 5 % at the level -13.7 dB. Use the gain that gives the highest level without overload.
- **Overload also changes the amplitude.** The result is then not correct.
- The gradient of reflections with a delay of more than 10 µs is too low. The recommendation does not use the gradient for these.
- The meter does not measure the delay, and it does not correct the signal.
- There was no comparison with a calibrated instrument, no test with a real station that has strong reflections, and no speed test on a Raspberry Pi.
