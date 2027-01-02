# native

This folder contains the version, the checksums and the build options of each C library that overseer uses.

The source code of a library is in the folder `vendor` of its `-sys` crate. We do not change these files. The file `SHA256SUMS` contains the checksum of each one. To compare them on Linux, use this command in the main folder:

```
sha256sum --check --strict native/SHA256SUMS
```

The checks on GitHub do the same comparison.

| Library | Version | Licence | Crate | Details |
|---|---|---|---|---|
| Osmocom rtl-sdr | 2.0.3 | GPL-2.0-or-later | `rtlsdr-sys` | [rtlsdr.md](rtlsdr.md) |
| libusb | 1.0.30 | LGPL-2.1-or-later | `rtlsdr-sys` | [rtlsdr.md](rtlsdr.md) |
| libFLAC, the decoder | 1.5.0 | BSD-3-Clause | `flac-sys` | [flac.md](flac.md) |
| libopus, the decoder | 1.6.1 | BSD-3-Clause | `opus-sys` | [opus.md](opus.md) |
| mpg123 (libmpg123) | 1.34.1 | LGPL-2.1-only | `mpg123-sys` | [mpg123.md](mpg123.md) |
| Steinberg ASIO SDK, 3 interface files | 2.3.5 | GPL-3.0-only | `overseer-asio-sys` | [asio.md](asio.md) |

## Change the version of a library

1. Get the new version from the address in its page.
2. Replace the files in the folder `vendor`. Do not change them.
3. Correct the version, the commit and the checksum in the page and in the table above.
4. Make the list of checksums again:

   ```
   find crates/*/vendor -type f | LC_ALL=C sort | xargs sha256sum > native/SHA256SUMS
   ```

5. Do all the checks, and do the test with a real device.
