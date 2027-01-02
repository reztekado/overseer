# Programs for tests

GitHub makes these files after each change of overseer. They are for tests only, and they are not a final version. Get them from the [release "Test build"](https://github.com/reztekado/overseer/releases/tag/test). The file `SHA256SUMS.txt` there contains their checksums.

| System | Programs | AAC library (optional) |
|---|---|---|
| Windows 10 and 11, x86_64 | `overseer-test-windows-x64.zip` | `overseer-aac-windows-x64.zip` |
| Fedora 44 and 45, x86_64 | `overseer-test-linux-x64.zip` | `overseer-aac-linux-x64.zip` |
| Fedora 44 and 45 on a Raspberry Pi, aarch64 | `overseer-test-linux-arm64.zip` | `overseer-aac-linux-arm64.zip` |

## Start a program

1. Extract the zip file with the programs.
2. Open a terminal in the folder with the programs.
3. Type the name of the program. On Fedora, write `./` before it, for example `./stream-test`. On Windows, write `.\` before it.

The programs have no digital signature. Thus Windows can show a warning at the first start.

| Program | Task | Example of the parameters |
|---|---|---|
| `overseer` | The program itself. Refer to [Use the program](https://github.com/reztekado/overseer/blob/main/doc/en/user/program.md) | `measure sim:tone --time 30s` |
| `stream-test` | Reads an Icecast, Shoutcast or HLS station, and shows its data and loudness | `<address> --time 60` |
| `fm-tuner` | Measures an FM station with an RTL-SDR dongle: modulation, RDS and reflections | `104.5` |
| `rtlsdr_test` | Makes sure that the RTL-SDR dongle operates correctly | `104.5` |
| `sound-card-test` | Shows the sound cards, and tests an input or an output | No parameter |
| `measure-wav` | Measures the loudness, the punch and the speech of a WAV file | `file.wav speech.safetensors` |
| `stream-file` | Decodes a file as if a station sent it: MP3, FLAC, or Ogg with FLAC or Opus | `file.ogg` |
| `mp3-test` | Decodes an MP3 file | `file.mp3` |
| `aac-test` | Tests the AAC library | No parameter |

On Windows, the RTL-SDR dongle needs the USB driver WinUSB, which you install with the tool Zadig.

## Add the AAC library

The programs do not contain an AAC decoder. To measure AAC streams:

1. Extract the zip file of the AAC library. Read `AAC-NOTICE.txt`. It contains the licence of the decoder, which is different from the licence of overseer, and it gives no patent licence.
2. Copy the library file into the folder with the programs: the file with the ending `.dll` on Windows, or `.so` on Fedora.
3. Start `aac-test`. The last line must be `RESULT: PASS`.
4. For `stream-test`, also give the file: `<address> --aac <library file>`.

## Licences

The file `LICENSE.txt` contains the licence of overseer (AGPL-3.0-only). The folder `licenses` contains the licences of the parts from other persons. `SOURCE.txt` shows where to get the exact source code.

ASIO is a registered trademark of Steinberg Media Technologies GmbH.
