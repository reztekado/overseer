# Core program

The crate `crates/overseer` is the program that the user starts. It contains the command line, the configuration file, the logs, the debug mode, and the start and the stop. The measurements are in the other crates, and they do not know this crate.

This is step 1 of the program. It measures only test signals. Streams, FM stations, the web page and one process for each source come later.

## Modules

| Module | Task |
|---|---|
| `main` | The commands, and the sequence of start and stop |
| `cli` | The command line, with its help and errors in two languages |
| `config` | The configuration file |
| `console` | All output to the console. Do not use `println!` in a different place |
| `exit` | The exit codes |
| `folders` | The position of all files, and the lock of the data folder |
| `language` | English and Portuguese |
| `log` | The log and the files of the debug mode |
| `measure` | The measurement of one source |
| `stop` | The key q, Ctrl+C and the signals |
| `system` | Data about the computer, for the debug mode |
| `time` | Dates and times as text |

## Files

overseer writes only in the folder of the program. Get each path from `Folders`. Do not use the folder of the user, the temporary folder of the system or the current folder. Write a report or a configuration with `Folders::write_complete`, so that a file is never incomplete.

If you use `cargo run`, the folder of the program is `target/debug`. The files of overseer are then there.

## Texts

- The messages for the user have an English and a Portuguese text. Write the two together with `Language::pick`.
- The log, the names of the commands and the names of the settings are always in English.
- overseer does not use the language of the operating system.

## Add a setting

1. Add the setting to the list `SETTINGS` in `config/definition.rs`. Put it next to the other settings of its part. Write its unit in its name, for example `time_s`.
2. Add a function to `Settings` in `config/mod.rs`.
3. Add the setting to the page [Use the program](../user/program.md) in the two languages.

The reader, the errors and the comments in the file all use the list. An old file does not have the new setting. overseer then shows its name and default value, and `overseer config update` adds it.

Never use a default value in place of a wrong one. Show the error.

## Log

One thread writes all log files. The other threads put their lines in a queue and never wait. If the queue is full, the line is lost, and the log shows the number of lost lines. Usual lines go to the drive once each minute, to protect a USB drive. Warnings and errors go there immediately.

Each line has a fixed code, for example `config-error`. Do not write passwords in the log.

Use `Log::debug` and `Log::performance` for the debug mode. They take a function, so they need almost no time while the debug mode is off. The debug mode must not change a result: a test compares the two reports.

## Measurement

One thread reads the source, and a different thread measures. Between the two is a queue with a fixed size. The thread of a test signal waits if the queue is full. A live source must not wait: it must count the loss, and the report must show it.

The report is a JSON file. Its types are in `crates/overseer-report`. The names of the values contain the unit. If you change the meaning of a value or remove one, increase `FORMAT`.

## Stop

The first request completes the results and writes the report. A second Ctrl+C stops the process immediately with code 3. The key q cannot do that, because a key that the user holds comes many times.

While overseer reads single keys, the terminal is in a different mode. `restore_terminal` puts it back, also after an internal error.

## Tests

`crates/overseer/tests/program.rs` starts the full program in its own folder. The key q needs a real terminal, so the automatic tests examine only the function that receives the key. After a change in `stop`, do this by hand on Fedora and on Windows:

1. Start `overseer`, and press q.
2. Start `overseer measure sim:tone --time 700h`, and press q. The report must be there.
3. Do the two steps again with Ctrl+C.
4. Make sure that the terminal operates as usual after each step.
