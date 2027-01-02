# Use the program

overseer is one program file. You start it in the Linux terminal or in the Windows console.

This version contains only the base of the program. It measures test signals that it calculates itself. It cannot measure internet streams or FM stations yet, and it does not have the web page yet.

## Start and stop

| Command | Task |
|---|---|
| `overseer` | Starts overseer. It waits, and no source is active |
| `overseer measure sim:tone --time 30s` | Measures a test signal for 30 seconds, and writes a report |
| `overseer config check` | Looks for errors in the configuration file |
| `overseer config show` | Shows each setting, and where its value comes from |
| `overseer config path` | Shows where the files are |
| `overseer config update` | Adds the settings that are not in the configuration file. Your text stays |
| `overseer --help` | Shows the help |
| `overseer --version` | Shows the version |

In the Linux terminal, go to the folder of the program and type `./overseer`. In the Windows console, type `.\overseer`.

To stop overseer, press the key q. Ctrl+C has the same effect. If overseer measures at that time, it completes the results and writes the report first. A second Ctrl+C stops it immediately, without a report.

If you close the window of the Windows console, Windows stops overseer almost immediately. The report can then be missing.

You can add these options to each command:

| Option | Task |
|---|---|
| `--language pt` | Uses Portuguese. The default is English (`en`) |
| `--debug` | Switches the debug mode on |

## Test signals

A test signal has known values. Use it to make sure that overseer operates correctly on your computer.

| Source | Signal | Correct result |
|---|---|---|
| `sim:tone` | A tone of 1 kHz in the two channels | Integrated loudness and true peak: -23.0 |
| `sim:noise` | White noise, different in the two channels | The same values each time, if the time is the same |
| `sim:silence` | Silence | No loudness |

overseer calculates a test signal faster than real time. Thus `--time 10m` needs only some seconds. The time can have the units `s`, `m` and `h`. Without `--time`, overseer uses the time in the configuration file.

## Files

All the files of overseer are in the folder of the program. You can put this folder on a USB drive and use it on a different computer. overseer needs the permission to write in this folder.

| File or folder | Contents |
|---|---|
| `overseer-config.txt` | The configuration file |
| `overseer-data/reports` | The reports, as JSON files |
| `overseer-data/logs` | The log. The newest file is `overseer.log`. There are at most 10 files of 10 MB |
| `overseer-data/config-backup` | The last 10 versions of the configuration file |
| `overseer-data/debug` | The files of the debug mode |

Only one overseer at a time can use a folder. To start a second one, copy the program to a different folder.

## Configuration file

overseer makes the file `overseer-config.txt` at the first start. You can change it with Notepad or a different text editor. The comments in the file describe each setting.

| Setting | Task | Default |
|---|---|---|
| `language` | The language of the messages: `'en'` or `'pt'` | `'en'` |
| `time_s` in `[measure]` | The time of a measurement in seconds, if the command has no `--time` | `600` |
| `enabled` in `[debug]` | The debug mode: `true` or `false` | `false` |
| `max_size_mb` in `[debug]` | The maximum size of all debug files together, in MB | `1000` |

If the file has an error, overseer shows the line and, if possible, the correct form. It never uses a different value without a message:

- At the start, overseer does not continue if the file has an error.
- While overseer waits, it reads the changed file in a few seconds. If the file has an error, overseer continues with the last correct values.

If the file is not there any more, overseer does not make a new one, because you would lose your settings. It shows the newest copy in `overseer-data/config-backup`.

## Debug mode

Use the debug mode to find a fault. It writes more details, and it does not change the results. Each session has its own folder in `overseer-data/debug`, with these files:

| File | Contents |
|---|---|
| `debug-00001.log` | The log with more details |
| `performance-00001.jsonl` | Speed and memory, one line for each second |
| `system.json` | The version of the system and the type of the processor |
| `config.txt` | A copy of the configuration file |

After 10 MB, a new file with the next number starts. If all sessions together become larger than the limit, overseer deletes the oldest files. overseer never sends these files. Before you send them to a person, read them: for example, the log shows the folder of the program.

## Exit codes

A script can read the exit code of overseer:

| Code | Meaning |
|---|---|
| 0 | overseer did the task, or you stopped it |
| 2 | The command or the configuration file is wrong, or overseer cannot write in its folder |
| 3 | There is no measurement, or you stopped overseer immediately |
| 5 | Internal error, or overseer cannot write the report |

The codes 1 and 4 are for the comparison with limits, which comes later.
