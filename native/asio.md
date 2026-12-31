# ASIO SDK

ASIO is a registered trademark of Steinberg Media Technologies GmbH.

- **Version:** 2.3.5, file `ASIO-SDK_2.3.5_2026-12-10.zip`
- **Source:** <https://www.steinberg.net/asiosdk>
- **SHA-256 of this file:** `ef5c3d2d6ce0ee83adfd90dad9fc1c77a7e0e82e46218312ff610919503d8da6`
- **Files:** only `common/asio.h`, `common/asiosys.h`, `common/iasiodrv.h` and `LICENSE.txt`. The PDF documents, the logos and the examples are not here.
- **Licence:** Steinberg gives a choice between its own agreement and the GNU General Public License (GPL) version 3. overseer uses the GPL version 3. Its text is in `crates/overseer-asio-sys/LICENSE-GPL-3.0.txt`. Section 13 of this licence and of the AGPL version 3 permit one program with parts of both.

The build file is `crates/overseer-asio-sys/build.rs`. It compiles only our own adapter in `csrc`, and there is no Steinberg library in the program file. The driver of the sound card is a part of the computer, and Windows opens it at the first use.

The files with the name `simulated` contain a driver with known samples. Only the tests use them, with the Cargo feature `simulated`.
