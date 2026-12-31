# RTL-SDR driver and libusb

The build file is `crates/rtlsdr-sys/build.rs`. The two libraries are a part of the overseer program file. They need no other library on the computer.

## Osmocom rtl-sdr

- **Version:** 2.0.3, commit `797f8143266d983c56d8f35d2d442527529dd8a5`
- **Source:** <https://github.com/osmocom/rtl-sdr>, tag `v2.0.3`
- **Files:** the driver, the tuners, the header files, `COPYING` and `AUTHORS`. The command line programs are not here.
- **Licence:** GPL-2.0-or-later

| Option | Reason |
|---|---|
| `rtlsdr_STATIC` | The driver is a part of the program file |
| `DETACH_KERNEL_DRIVER` (only Linux) | Linux can use the dongle as a television receiver. The driver then takes it, and gives it back at the end |
| `redirect.h` before each file | The driver calls the adapter of overseer in place of some libusb functions |

## libusb

- **Version:** 1.0.30
- **Source:** <https://github.com/libusb/libusb/releases/download/v1.0.30/libusb-1.0.30.tar.bz2>
- **SHA-256 of this file:** `fea36f34f9156400209595e300840767ab1a385ede1dc7ee893015aea9c6dbaf`
- **Files:** the parts for Windows and Linux, `COPYING` and `AUTHORS`
- **Licence:** LGPL-2.1-or-later

On Windows, the options are those of the Visual Studio project of libusb. On Linux, they are in `crates/rtlsdr-sys/adapter/libusb-linux/config.h`. libusb uses netlink there and not udev, so that overseer does not need the udev library.

## The adapter

The folder `crates/rtlsdr-sys/adapter` contains our own C code between the driver and libusb. It does these tasks:

- It counts the USB errors that the driver ignores.
- It keeps the messages of the driver, so that they do not go to the console.
- It records the values that the driver writes to the dongle. overseer calculates the exact frequency and sample rate from them.
- It stops the reception in the thread of the driver.
- On Windows, it switches on the direct data path of WinUSB (`RAW_IO`), so that there is no pause between two transfers.

The files with the name `simulated` replace libusb with a simulated dongle. Only the tests use them, with the Cargo feature `simulated`.
