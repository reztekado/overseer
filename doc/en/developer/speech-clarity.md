# Speech clarity

`SpeechMeter` in the crate `overseer-audio` measures how clear the speech is above music, noise and distortion, and the loudness of the speech. The value is lower if the voice is much quieter than the programme. This is an estimate with its own scale. It is not a standard, so it gives no Pass or Fail.

The networks and the scale are those of the speech meter of Desvio75. The program does not show it yet, because the web page and the settings do not exist.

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
6. The mean difference of the last 10 s becomes a value from 0 % to 100 %.
7. The meter compares the loudness of the speech with LUFS-L and with LUFS-I (the integrated loudness from the start), and decreases the value if the speech is too quiet.

The speech loudness is the mean K-weighted power of the last 10 s, only from the parts with speech.

## The level of the voice

A listener sets the volume for the programme. If the voice is then much quieter, the listener must change the volume, and this is a problem of the broadcast. Thus the loudness of the programme is the anchor:

- The level of the full signal has no effect. With noise 4 dB below the voice, the clarity at -20 dB agrees with that at 0 dB to 1 point.
- A voice that is much quieter than the programme gets a lower value. The networks alone do not do this: they gave 100 % to a clean voice 20 LU below the music.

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
- **LUFS-I also adapts.** After 60 s of music, a clean voice 10 LU lower had 22 % after 10 s, 34 % after 60 s, 61 % after 120 s and 82 % after 300 s. The time increases with the duration of the programme before the voice.
- **Speech and music at the same time have one loudness.** If the voice is quiet below continuous music, `above_programme` does not show it. The networks find this problem.
- **The first 0.4 s have no anchor.** The level of the signal can have a small effect on the first results.
- **There was no comparison with listeners.** The scale comes from 64 mixes with known levels. The mean value was 82 % with a voice 20 dB above the background, 54 % with 4 dB and 21 % with -5 dB.
- **Each voice has its own usual value.** The differences are 10 % to 20 %. Compare the same voice with different settings, and not two different voices.
- **Rap and some songs count as speech.**
- The network knows the sound of the language only. It does not show if a listener knows the words.

## Differences from Desvio75

Desvio75 does not use the loudness of the programme. There, the level of the signal changes the clarity: the same mix had 56 % at 0 dB and 12 % at -20 dB. Before this change, the clarity agreed with that of Desvio75 to 0.005 points at 44.1, 48 and 96 kHz. The speech loudness agrees to 0.03 LU, with one exception: above 48 kHz, overseer removes the audio above 24 kHz from the loudness, as BS.1770-6 specifies.

`restart` removes all the stored samples and values, and LUFS-I starts again. Desvio75 kept them after a gap.

On an Intel Xeon, the meter needs approximately 50 ms for 1 s of audio. There is no measurement on a Raspberry Pi.
