# Test streams for the MP3 decoder

overseer has the copyright of these streams, and they have the licence of overseer. The signal is calculated: a tone of 1 kHz with a peak of 0.1 in the left channel and 0.05 in the right channel. After 0.5 s, there are also short bursts of white noise. The noise makes the encoder use the data of more than one frame.

The encoder is LAME 4.1. In the two stereo streams, LAME multiplied the signal by 0.95:

| File | Format | Options |
|---|---|---|
| `stereo-48k.mp3` | MPEG-1, 48 kHz, with checksums and an information frame | `-b 96 -p --resample 48` |
| `mono-24k.mp3` | MPEG-2, 24 kHz, mono, variable bit rate | `-V 5 -t` |
| `free-44k.mp3` | MPEG-1, 44.1 kHz, free format | `-b 100 --freeformat -t --resample 44.1` |

The test files of the ISO standard are not here, because we do not know if we can distribute them. Refer to `doc/en/developer/mp3.md`.
