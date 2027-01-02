<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="restricted/logo/svg/overseer-horizontal-white.svg">
    <img src="restricted/logo/svg/overseer-horizontal-black.svg" alt="overseer" width="480">
  </picture>
</h1>

overseer is software that will measure and analyze broadcast FM and internet audio streams. It will compare them with standards and rules, and it will give technical and subjective quality metrics.

The project is in an early phase. The measurements, the receivers and the decoders are in libraries of this repository. The program that connects them has only its base: commands, configuration file, logs, and a report about a test signal.

## Documents

- English: [user guide](doc/en/user/README.md), [developer guide](doc/en/developer/README.md)
- Português: [guia do usuário](doc/pt/user/README.md), [guia do desenvolvedor](doc/pt/developer/README.md)

Programs for tests: [English](doc/en/user/test-programs.md), [português](doc/pt/user/test-programs.md)

## License

Copyright (C) 2026 reztek (GitHub: [reztekado](https://github.com/reztekado))

overseer is free software. You can redistribute it and/or modify it under the terms of the GNU Affero General Public License as published by the Free Software Foundation, version 3 only (SPDX identifier: `AGPL-3.0-only`). No later version applies.

overseer is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. Read the [GNU Affero General Public License](LICENSE) for the details.

### Files from other persons

overseer contains the source code of some C libraries, for example the MP3 decoder mpg123 (LGPL-2.1) and the decoders libFLAC and libopus (BSD-3-Clause). The [list of the C libraries](native/README.md) shows their versions and licences. The text of each licence is in the folder `vendor` of the crate.

The folder [`speech/`](speech/README.md) contains trained networks with the licences Apache-2.0 and MIT. The test voice in [`crates/overseer-audio/tests/speech/`](crates/overseer-audio/tests/speech/README.md) has the licence CC BY 4.0.

### Exception: the logo and other restricted files

**This license does not apply to the files in the [`restricted/`](restricted/) folder.** These files include the overseer logo and icons. They are not part of the software. All rights are reserved, and no use by others is permitted. Read [the notice for the restricted files](restricted/LICENSE.md).

If you distribute overseer or a changed version of it, remove the `restricted/` folder first, unless you have written permission from the copyright holder.
