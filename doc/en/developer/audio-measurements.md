# Audio measurements

The crate `overseer-audio` measures audio samples. The source of the samples is not important: a stream, a file, a sound card and the FM receiver use the same code. The crate gives only values. The comparison with a limit is the task of `overseer-rules`.

The functions get 64-bit floating-point samples. Full scale is 1.0. `Block::channel_f64` of `overseer-sound` gives such samples.

## Measurements

| Measurement | Method |
|---|---|
| Momentary loudness, short-term loudness | EBU Tech 3341, version 4: windows of 400 ms and 3 s, with a new value each 10 ms |
| Integrated loudness | ITU-R BS.1770-6, with its two gates |
| Loudness range | EBU Tech 3342, version 4 |
| True peak | ITU-R BS.1770-6, Annex 2, with a higher sample rate than its minimum |
| Sample peak, DC | For each channel |
| RMS level | AES17: a sine tone with its peak at full scale has 0 dBFS |
| Clips | Three or more samples at full scale, one after the other |
| Peak to loudness ratio (PLR) | The largest true peak minus the integrated loudness |
| Peak to short-term loudness ratio (PSR) | AES Engineering Brief 373: the sample peak, which falls by 0.5 dB each second, minus the short-term loudness |
| Correlation, balance, side and mid level | For 400 ms and for the full measurement |
| Spectrum | The mean power of each line for left, right, mid and side, and the correlation for each line |
| Bandwidth | The highest frequency with more than a given level in 1 Hz |

There is no standard for the clips and the bandwidth, so their values are only information. The definition of the clips does not find a clip that a codec changed later. No test with real programmes selected a level for the bandwidth.

## Use

`Meter` measures all the values but the spectrum. Its results do not change with the size of the blocks.

1. Make a `Meter` with the sample rate and the position of each channel. A mono signal can use `Channel::Front`, or `Channel::DualMono` if its loudness must be the same as that of two channels. The difference is 3 LU.
2. Call `process` with the samples. It calls your function with a `Step` for each 10 ms.
3. If the source loses samples, call `restart` before the next block. Then no window contains samples from before and after the gap.
4. At the end, call `restart` and then `summary`. The peaks then include the last samples.

`Spectrum` measures the mean spectrum. Use the window `Hann` for programmes, `BlackmanHarris` to find a weak tone near a strong tone, and `FlatTop` to measure the level of a tone.

`process` does not reserve memory and does not wait, so a sound card callback can call it. This is not true for `new` and `summary`.

To measure a WAV file:

```
cargo run --release -p overseer-audio --example measure-wav -- file.wav
```

## Accuracy

- **Filter.** At 48 kHz, the K-weighting filter has the values of the Recommendation. From 32 kHz to 88.2 kHz, its response is the same to 0.02 dB. At 16 kHz the difference is 0.07 dB or less.
- **High sample rates.** BS.1770-6 does not permit audio above 24 kHz in the loudness. Above 48 kHz, the meter uses the low-pass filter of Table 6 of the Recommendation, and then a lower sample rate. The peaks and the levels use all the audio.
- **True peak.** The calculation has 705.6 kHz or more for 44.1, 48, 88.2, 96, 176.4 and 192 kHz. For a tone up to 20 kHz, the error is less than 0.05 dB. At 44.1 kHz, a tone between 20 kHz and 22.05 kHz can have a larger error. The first and the last 32 samples of a signal have only their sample peak, because the signal around them is not known.
- **Gates.** The program can operate for months, so it does not keep a list of all the blocks. It adds them in classes of 0.01 LU. Each class has the exact sum of its blocks. The integrated loudness differs from a complete list by less than 0.005 LU in the tests, and the loudness range by less than 0.02 LU.
- **Processor instructions.** All the instructions give the same result to the last bit.
- **Samples that are not valid.** The meter replaces a value that is not a number, or that is larger than +120 dBFS, with 0. `ChannelSummary::invalid` shows their number.

## Tests

The tests calculate the signals of EBU Tech 3341 (cases 1 to 6 and 9 to 23) and EBU Tech 3342 (cases 1 to 4). The loudness cases also operate at sample rates other than 48 kHz. All the results are in the permitted range.

These tests are not done:

- The cases 7 and 8 of Tech 3341, and 5 and 6 of Tech 3342. They are recordings that the EBU supplies. They are not in the repository.
- A comparison with a calibrated instrument.
- The speed on a Raspberry Pi.

On an Intel Xeon with 2.1 GHz, the meter needs approximately 5 ms for 1 s of stereo audio at 48 kHz, and 17 to 20 ms at 192 kHz.

## The LSP Referencer

The functions of the plug-in [LSP Referencer](https://github.com/lsp-plugins/lsp-plugins-referencer) are a reference for the list of measurements. Our code does not contain code from it. Its PSR follows the same Engineering Brief.
