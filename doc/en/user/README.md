# User guide

overseer will measure and analyze broadcast FM and internet audio streams. It will compare them with standards and rules, and it will give technical and subjective quality metrics.

There is no final version to install yet, but there are [programs for tests](test-programs.md). The program has only its base, and it measures only test signals. [Use the program](program.md) describes its commands, its files and its settings. This guide will grow together with the program.

## Target systems

- Windows 10 and Windows 11
- Fedora: the last two supported releases, now 44 and 45

The program will operate on these processors:

- x86_64: usual PC computers
- aarch64 (64-bit ARM): Raspberry Pi 3, 4 and 5, with Fedora

To receive FM stations, overseer will use an RTL-SDR dongle. On Windows, the dongle needs the USB driver WinUSB, which you install with the tool Zadig.

overseer will operate in the Linux terminal and in the Windows console. The graphical interface will be a web page, with Google Chrome as the main browser.
