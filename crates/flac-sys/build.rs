// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles the decoder of libFLAC and the adapter.
//!
//! The files in `native` contain the version and the options.

const SOURCE: &str = "vendor/flac";

fn main() {
    for folder in ["adapter", "vendor", "build.rs"] {
        println!("cargo:rerun-if-changed={folder}");
    }
    let mut build = cc::Build::new();
    build
        // The warnings are for the authors of libFLAC, not for us.
        .warnings(false)
        .cargo_warnings(false)
        .define("HAVE_CONFIG_H", None)
        .define("FLAC__NO_DLL", None)
        // Without it, libFLAC writes messages for damaged data.
        .define("NDEBUG", None)
        .include("adapter")
        .include(format!("{SOURCE}/include"))
        .include(format!("{SOURCE}/src/libFLAC/include"))
        .file("adapter/adapter.c");
    for file in [
        "bitmath",
        "bitreader",
        "cpu",
        "crc",
        "fixed",
        "format",
        "lpc",
        "md5",
        "memory",
        "stream_decoder",
    ] {
        build.file(format!("{SOURCE}/src/libFLAC/{file}.c"));
    }
    if build.get_compiler().is_like_msvc() {
        build.std("c11").define("_CRT_SECURE_NO_WARNINGS", None);
    } else {
        build.std("gnu11");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        // libFLAC can open files. overseer does not use this, but the linker
        // needs the functions.
        build.file(format!("{SOURCE}/src/share/win_utf8_io/win_utf8_io.c"));
    }
    build.compile("overseer_flac");
}
