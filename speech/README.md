# Networks of the speech meter

The speech meter of `overseer-audio` needs the file `speech.safetensors`. The file is not a part of the program file. All the other measurements operate without it. Refer to [Speech clarity](../doc/en/developer/speech-clarity.md).

The file contains two trained networks from other persons:

| Part | Source | Licence |
|---|---|---|
| `phones` | The acoustic model of [vosk-model-small-en-us-0.15](https://alphacephei.com/vosk/models), Copyright 2020 Alpha Cephei Inc. | [Apache-2.0](LICENSE-Apache-2.0) |
| `detector` | [Silero VAD 6.3](https://github.com/snakers4/silero-vad), Copyright 2020-present Silero Team | [MIT](LICENSE-MIT) |

**Changes:** `convert.py` removes the parts that the program does not use, combines some layers, and stores the numbers with 16 bits. The results of the networks do not change by more than 0.003.

The SHA-256 value of the file is:

```
30524dfd9c37d30bec9029f5e7039f39a8714015894e9459963e2893ca7cfc97  speech.safetensors
```

To make the file again, get the two original networks, and use the commands at the start of `convert.py`. This needs Python. A usual build of overseer does not need it.
