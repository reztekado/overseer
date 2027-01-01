# Speech clarity

`SpeechMeter` in the crate `overseer-audio` measures how clear the speech is above music, noise and distortion, and the loudness of the speech. This is an estimate with its own scale. It is not a standard, so it gives no Pass or Fail.

The meter is a port of the speech meter of Desvio75, with the same networks and the same scale. The program does not show it yet, because the web page and the settings do not exist.

## Method

The method is LEAP (Listening Effort prediction from Acoustic Parameters). These documents describe it:

- R. Huber, C. Spille and B. T. Meyer, [Single-Ended Prediction of Listening Effort Based on Automatic Speech Recognition](https://www.isca-archive.org/interspeech_2017/huber17_interspeech.pdf), Interspeech 2017
- R. Huber et al., [Improvement of broadcast speech intelligibility based on instantaneous listening effort](http://www.pub.dega-akustik.de/DAGA_2021/data/articles/000113.pdf), DAGA 2021
- R. Huber and J. Rennies, [slides with the formula](https://docbox.etsi.org/Workshop/2022/11STQWORKSHOP/SESSION01/FRAUNHOFERIDMT_Rennies-Hochmuth.pdf), ETSI STQ Workshop 2022

The meter does these steps:

1. It makes a mono signal with 16 kHz.
2. The network Silero VAD finds the parts with speech. Each decision uses 32 ms.
3. A part of a Vosk network gives the probability of 40 speech sounds each 30 ms.
4. The meter compares the probabilities with those of 0.36 s to 0.81 s before. In clear speech, they are very different. Music or noise makes them similar.
5. The mean difference of the last 10 s becomes a value from 0 % to 100 %.

The speech loudness is the mean K-weighted power of the last 10 s, only from the parts with speech.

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

- **The level of the signal changes the clarity.** With noise 4 dB below the voice, the test voice has a clarity of 56 %. The same mix with a level 20 dB lower has 12 %. A quiet signal can thus show a value that is much too low.
- **There was no comparison with listeners.** The scale comes from 64 mixes with known levels. The mean value was 82 % with a voice 20 dB above the background, 54 % with 4 dB and 21 % with -5 dB.
- **Each voice has its own usual value.** The differences are 10 % to 20 %. Compare the same voice with different settings, and not two different voices.
- **Rap and some songs count as speech.**
- The network knows the sound of the language only. It does not show if a listener knows the words.

## Differences from Desvio75

For a test signal of 40 s with speech, music and noise, the clarity agrees with that of Desvio75 to 0.005 points at 44.1, 48 and 96 kHz. The speech loudness agrees to 0.03 LU, with one exception: above 48 kHz, overseer removes the audio above 24 kHz from the loudness, as BS.1770-6 specifies.

`restart` removes all the stored samples and values. Desvio75 kept them after a gap.

On an Intel Xeon, the meter needs approximately 50 ms for 1 s of audio. There is no measurement on a Raspberry Pi.
