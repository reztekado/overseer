# Punch

`PunchMeter` in the crate `overseer-audio` measures how strong a listener feels the beats of the music. This is an experimental estimate. It is not a standard, so it gives no Pass or Fail.

The meter is a port of the punch meter of Desvio75, with one correction for the loudness. Refer to [Accuracy](#accuracy). The program does not show it yet, because the web page does not exist.

## Method

These documents describe the method:

- S. Fenton and H. Lee, [A Perceptual Model of "Punch" Based on Weighted Transient Loudness](https://doi.org/10.17743/jaes.2019.0017), Journal of the AES, 2019
- A. Parker, S. Fenton and H. Lee, Development of a Real-Time Punch Meter Plugin, 4th Workshop on Intelligent Music Production, 2018

The papers do not contain all the values. The other values come from measurements of the [Perceptual Punch Tool 1.1](https://zenodo.org/records/4560084), the program of the authors. overseer contains no code and no files from that program.

The meter does these steps:

1. It makes a mono signal with 44.1 kHz.
2. `overseer_dsp::transient` keeps only the quick changes of the audio, and removes the constant tones.
3. Five filters divide the result into octave bands from 63 Hz to 1 kHz.
4. In each band, the meter finds the start of a sound: the energy of 0.1 s must be more than the mean of the last three energies plus the median of the last five.
5. The meter adds the powers of the bands where a sound starts. Low bands and fast starts have a larger weight. This gives 20 scores in each second. A score without the start of a sound is -100 dB.
6. It changes the scores to a loudness of -23 LUFS, as in the listening tests of the authors. For this, it uses the loudness of the last 10 s, with the two gates of BS.1770-6. This is the loudness of the mono signal with the weight of one channel, because the music in these tests was mono.

## Results

| Value | Meaning |
|---|---|
| `p95` | The highest 5 % of the scores of the last 7 s are above this value in dB. A higher value is more punch |
| `p95m` | `p95` in percent of `mean`. A lower value is more punch. The program of the authors shows this value with a minus sign |
| `mean` | The mean of the scores in dB. It shows mostly how many scores contain the start of a sound |

Music without beats has no punch, so a `p95` of -100 dB is the correct result for it. This value occurs if less than approximately 5 % of the scores contain the start of a sound.

## Use

1. Make a `PunchMeter` with the sample rate. All the usual rates from 8 kHz to 384 kHz are possible.
2. Call `process` with the left and the right samples. Only the mean of the two channels has an effect. The size of the blocks does not change the results.
3. Call `punch` to get the results. They start after 10 s. If the mono signal has no loudness above -70 LUFS, the result is `None`.
4. If the source loses samples, call `restart` before the next block.

`process` reserves memory. Do not call it in a sound card callback.

The example `measure-wav` also shows the punch of a WAV file. Refer to [Audio measurements](audio-measurements.md).

## Known limits

- **Very slow beats can look like no beats.** With one test beat each 2 s, `p95` changed between -15 dB and -100 dB. With 40 beats or more in each minute, this did not occur. This is a result of the definition: a small number of beats must not give a high value.
- **Notes that are long and very near each other can look like no beats.** With five test notes in each second, with a slow decay (0.15 s), `p95` was -100 dB.
- **The lowest band is not correct.** The papers use usual octave filters. The program of the authors has filter values with only four decimals, and the meter uses the same values. They increase the level by up to 13 dB near 73 Hz, and decrease it by approximately 10 dB at 44 Hz. With exact filters, `p95` was 0.6 dB to 8 dB lower for calculated drums and bass.
- **The speed of a start has almost no effect.** For test sounds of 0.1 s, the meter found mostly the same speed for a start of 0 ms and of 60 ms. The effect on a score is 2 dB or less.
- **The last 10 ms of each frame have no effect on the weight for a fast start.** Desvio75 does this too. The papers do not give this value. The effect was 0.5 dB or less for calculated drums and bass.
- **After a change of the loudness,** the scores are not correct for up to 10 s.
- The comparison with the program of the authors used only one test signal. Our meter had no comparison with listeners.

Use the values to compare stations, or different settings of a processor.

## Accuracy

For the test signal, the three values agree with those of the Perceptual Punch Tool to 0.02. A test contains these values.

Desvio75 uses the loudness of the stereo signal. This is not the method of the papers, and overseer corrects it. Thus `p95` is 3 dB higher than in Desvio75 for the same signal in the two channels, and 6 dB to 7 dB higher for two calculated wide stereo signals.

Before this correction, a comparison with Desvio75 used 55 s of calculated drums, bass, tones and noise:

| Sample rate | Largest difference of `p95` |
|---|---|
| 48 kHz | less than 0.0001 dB |
| 44.1 kHz | 0.004 dB |
| 32 kHz | 0.022 dB |
| 75 kHz and 96 kHz, without audio above 24 kHz | usually 0.03 dB or less, and up to 0.5 dB for a moment after a change of the level |

Above 48 kHz, overseer removes the audio above 24 kHz from the loudness, as BS.1770-6 specifies. Desvio75 did not. With strong noise above 24 kHz, the usual difference was 0.2 dB to 0.6 dB. Near a change of the programme, it was up to 14 dB for a moment.

`restart` removes all the stored samples and values. Desvio75 continued after a gap as if there was no gap.

On an Intel Xeon, the meter needs approximately 10 ms to 15 ms for 1 s of audio. There is no measurement on a Raspberry Pi.
