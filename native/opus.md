# libopus

The build file is `crates/opus-sys/build.rs`. The library is a part of the overseer program file. overseer uses only its decoder.

- **Version:** 1.6.1
- **Source:** <https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz>
- **SHA-256 of this file:** `6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1`. The list of checksums of the Xiph.Org Foundation has the same value.
- **Files:** the C files and the header files that the decoder needs, `COPYING` and `AUTHORS`. The encoder, the assembler files and the neural networks are not here.
- **Licence:** BSD-3-Clause. `COPYING` also shows the addresses of the patent licences, which are free of charge.

The options are in `crates/opus-sys/adapter/config.h` and in the build file:

| Option | Reason |
|---|---|
| No `FIXED_POINT` | The calculation uses 32-bit floating point numbers, and no sample is limited or rounded to a whole number |
| No `FLOAT_APPROX` | The logarithm and the exponential function come from the C library, and not from a less accurate approximation |
| No processor-specific files | The C version is sufficiently fast |
| `-ffp-contract=off` (GCC), `/fp:precise` (Visual Studio) | The compiler must not use FMA instructions, because they round differently |
| `ENABLE_HARDENING` | The library examines its limits also in the final program. An internal error stops the program, and cannot change its memory |
| `VAR_ARRAYS`, or `USE_ALLOCA` with Visual Studio | Where the library keeps short data |

The functions of the system calculate the cosine, the exponential function and the logarithm. Thus the last bits of a sample can be different on each system. The tests permit this small difference.

There is no adapter in C. The Rust code calls the public functions of libopus.

After a change of the version, do the official test again. Refer to [FLAC and Opus decoders](../doc/en/developer/flac-opus.md).
