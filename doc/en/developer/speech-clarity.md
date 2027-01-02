# Speech clarity

`SpeechMeter` in the crate `overseer-audio` measures how clear the speech is above music, noise and distortion, and the loudness of the speech. The value is lower if the voice is much quieter than the programme. This is an estimate with its own scale. It is not a standard, so it gives no Pass or Fail.

The networks are those of the speech meter of Desvio75. The scale is different. The program does not show it yet, because the web page and the settings do not exist.

## Method

The method is LEAP (Listening Effort prediction from Acoustic Parameters). These documents describe it:

- R. Huber, C. Spille and B. T. Meyer, [Single-Ended Prediction of Listening Effort Based on Automatic Speech Recognition](https://www.isca-archive.org/interspeech_2017/huber17_interspeech.pdf), Interspeech 2017
- R. Huber et al., [Improvement of broadcast speech intelligibility based on instantaneous listening effort](http://www.pub.dega-akustik.de/DAGA_2021/data/articles/000113.pdf), DAGA 2021
- R. Huber and J. Rennies, [slides with the formula](https://docbox.etsi.org/Workshop/2022/11STQWORKSHOP/SESSION01/FRAUNHOFERIDMT_Rennies-Hochmuth.pdf), ETSI STQ Workshop 2022

The meter does these steps:

1. It makes a mono signal with 16 kHz.
2. It changes the level of the full signal to -23 LUFS. The anchor is LUFS-L, which is the loudness of the last 10 s with the two gates of BS.1770-6. The [punch meter](punch.md) uses the same anchor.
3. The network Silero VAD finds the parts with speech. Each decision uses 32 ms.
4. A part of a Vosk network gives the probability of 40 speech sounds each 30 ms.
5. The meter compares the probabilities with those of 0.36 s to 0.81 s before. In clear speech, they are very different. Music or noise makes them similar.
6. The mean difference of the last 10 s becomes a value in percent, with a [scale that follows the STI](#the-scale).
7. The meter compares the loudness of the speech with LUFS-L and with LUFS-I (the integrated loudness from the start), and decreases the value if the speech is too quiet.

The speech loudness is the mean K-weighted power of the last 10 s, only from the parts with speech.

## The scale

The scale follows the speech transmission index (STI) of IEC 60268-16, where 100 % is an STI of 1. The STI needs a known test signal or the clean voice. The meter does not have them, thus its value is only an estimate of the STI.

The scale is a straight line: 20 % plus 7.3 % for each unit of the mean difference. It comes from 14 voices, each mixed with pink noise, white noise, noise with the spectrum of speech, and reverberation. The STI of each mix was calculated with the formulas of edition 5. The calculation agrees with test cases of the standard to 0.01. It does not contain the masking between bands and the hearing threshold, because these need the level at the listener.

| Signal | Mean clarity (lowest - highest) | Calculated STI |
|---|---|---|
| Voice 30 dB above pink noise | 93 % (77 % - 100 %) | 0.99 |
| 12 dB above | 79 % (59 % - 97 %) | 0.79 |
| 6 dB above | 65 % (48 % - 84 %) | 0.61 |
| Same level | 46 % (34 % - 64 %) | 0.42 |
| 6 dB below | 29 % (22 % - 39 %) | 0.24 |
| Only reverberation of 2 s | 50 % (34 % - 60 %) | 0.44 |

For a voice that is not in the calculation of the line, the error is 0.08 (RMS) in STI.

## The zones

The clarity has three zones, which the web page can show as a colour. They give a quick result, but they are not a Pass or Fail.

| Zone | Clarity | Colour |
|---|---|---|
| `Clear` | 55 % or more | Green |
| `Problematic` | 40 % to 55 % | Yellow |
| `Unclear` | Less than 40 % | Red |

IEC 60268-16 calls an STI of 0.60 or more good, and an STI below 0.45 poor or bad. The limits of the meter are 5 points lower for two reasons: the value of some clear voices is too low, and a comparison with the meter of a different manufacturer then gives the same colour for more of the signals.

| Signal (14 voices) | STI | Green | Yellow | Red |
|---|---|---|---|---|
| 12 dB above pink noise | 0.79 | 14 | 0 | 0 |
| 6 dB above | 0.61 | 9 | 5 | 0 |
| Same level | 0.43 | 1 | 8 | 3 |
| 3 dB below | 0.34 | 0 | 2 | 10 |
| Only reverberation of 2 s | 0.44 | 2 | 10 | 1 |

Where the sum is less than 14, the meter found too little speech.

The zone changes only when the clarity is 3 points after a limit. For example, green becomes yellow below 52 %, and yellow becomes green at 58 %. In 20 minutes of speech with noise near a limit, this decreased the number of changes from 94 to 38. After a time without speech, the zone starts again without this distance.

## The level of the voice

A listener sets the volume for the programme. If the voice is then much quieter, the listener must change the volume, and this is a problem of the broadcast. Thus the loudness of the programme is the anchor:

- The level of the full signal has no effect. With noise 4 dB below the voice, the clarity at -20 dB agrees with that at 0 dB to 1 point.
- A voice that is much quieter than the programme gets a lower value. The networks alone do not do this: with the scale of Desvio75, a clean voice 20 LU below the music had 100 %.

The level of the measurement is that of the channel. The maximum is 0 dB true peak for a stream, and a deviation of ±75 kHz for FM. The listening volume of overseer does not change it. Thus a decrease of the level during a measurement is a change of the broadcast, and not of the meter.

The two values of the programme have different functions:

- **LUFS-L** (10 s) adapts quickly. It controls the level for the networks, and finds a quiet voice after a loud part at once.
- **LUFS-I** adapts slowly. It keeps the value low while the voice stays quiet, when LUFS-L is already the loudness of the voice.

The meter uses the larger one of the two at each time with speech. `above_programme` is the loudness of the speech minus the mean of these values. Loud music after the voice has thus no effect. The clarity changes with it in this way:

| `above_programme` | Part of the clarity that stays |
|---|---|
| -5 LU or more | 100 % |
| -10 LU | 50 % |
| -15 LU or less | 0 % |

These EBU documents (all of November 2023) support the start of the range:

- [R 128 s4](https://tech.ebu.ch/publications/r128s4) for cinematic content: the programme loudness minus the dialogue loudness must not be more than 5 LU.
- [Tech 3343](https://tech.ebu.ch/publications/tech3343): the comfort zone of listeners goes down to approximately 5 LU below the target.
- [Tech 3401](https://tech.ebu.ch/publications/tech3401) for radio: a voice 1 LU to 3 LU below the music is usual. It must thus have no large effect.

The end of the range is a choice. There was no test with listeners.

## Use

1. Read the file `speech/speech.safetensors`, and give its contents to `SpeechNetworks::read`. The file is not a part of the program file. Refer to [its page](../../../speech/README.md) for the licences.
2. Make a `SpeechMeter` with the networks and the sample rate. All the usual rates from 16 kHz to 384 kHz are possible.
3. Call `process` with the left and the right samples. The size of the blocks does not change the results.
4. Call `speech` to get the results. They start after 2 s of speech, and stop 2 s after its end. Without speech, the result is `None`.
5. If the source loses samples, call `restart` before the next block.

`process` reserves memory and needs much processor time. Do not call it in a sound card callback.

To measure a WAV file:

```
cargo run --release -p overseer-audio --example measure-wav -- file.wav speech/speech.safetensors
```

## Known limits

- **On an analog sound card input, a person can change the gain.** If the gain decreases during a measurement, LUFS-I keeps the value low for a long time. Call `restart` after such a change. This limit does not occur with streams and FM, because their level has a fixed maximum (refer to [The level of the voice](#the-level-of-the-voice)).
- **LUFS-I also adapts.** After 60 s of music, a clean voice 10 LU lower had 20 % after 10 s, 32 % after 60 s, 59 % after 120 s and 77 % after 300 s. Without the music, it had 97 %. The time increases with the duration of the programme before the voice.
- **Speech and music at the same time have one loudness.** If the voice is quiet below continuous music, `above_programme` does not show it. The networks find this problem.
- **The first 0.4 s have no anchor.** The level of the signal can have a small effect on the first results.
- **There was no comparison with listeners.** The [scale](#the-scale) comes from calculated values.
- **The value is not below 20 % if the only problem is noise or reverberation.** With more noise, the meter finds no speech, and there is no result. Only the level of the voice can make the value lower.
- **Each voice has its own usual value.** With almost no noise (30 dB below the voice), the voices had 77 % to 100 %. Compare the same voice with different settings, and not two different voices.
- **The value of clear Portuguese speech is too low.** There is one scale for all languages. The network was trained for English, but a network for Portuguese (vosk-model-small-pt-0.3) gave almost the same value. In a long recording of a conversation in Portuguese, the parts with almost no noise had 65 % to 79 %, with a mean of 72 %. Eight other conversations with audio processing had a mean of 82 %. With strong noise (3 dB below the voice or more), the recording did not have this disadvantage.
- **Audio processing decreases the value.** Very strong compression decreased the value of clear voices by approximately 13 points, and moderate compression by 3 to 4 points.
- **Rap and some songs count as speech.**
- The network knows the sound of the language only. It does not show if a listener knows the words.

## Differences from Desvio75

Desvio75 does not use the loudness of the programme. There, the level of the signal changes the clarity: a mix with noise had 56 % at 0 dB and 12 % at -20 dB. The scale is also different: in Desvio75, most clear voices have exactly 100 %, and a voice 6 dB below the noise has approximately 0 %. Before these changes, the clarity agreed with that of Desvio75 to 0.005 points at 44.1, 48 and 96 kHz. The speech loudness agrees to 0.03 LU, with one exception: above 48 kHz, overseer removes the audio above 24 kHz from the loudness, as BS.1770-6 specifies.

`restart` removes all the stored samples and values, and LUFS-I starts again. Desvio75 kept them after a gap.

On an Intel Xeon, the meter needs approximately 50 ms for 1 s of audio. There is no measurement on a Raspberry Pi.
