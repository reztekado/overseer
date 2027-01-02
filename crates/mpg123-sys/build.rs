// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles mpg123 and the adapter.
//!
//! The files in `native` contain the version and the options.

const SOURCE: &str = "vendor/mpg123/src";

fn main() {
    for folder in ["adapter", "vendor", "build.rs"] {
        println!("cargo:rerun-if-changed={folder}");
    }
    // The object files must come before the library that they use.
    let mut adapter = build();
    adapter.file("adapter/adapter.c");
    adapter.compile("overseer_mpg123_adapter");

    let mut library = build();
    library.file(format!("{SOURCE}/compat/compat_str.c"));
    for file in [
        "dct64",
        "format",
        "frame",
        "id3",
        "layer3",
        "libmpg123",
        "optimize",
        "parse",
        "readers",
        "synth_real",
        "tabinit",
    ] {
        library.file(format!("{SOURCE}/libmpg123/{file}.c"));
    }
    library.compile("overseer_mpg123");
}

/// The options for all the C files.
fn build() -> cc::Build {
    let mut build = cc::Build::new();
    build
        // The warnings are for the authors of mpg123, not for us.
        .warnings(false)
        .cargo_warnings(false)
        .include("adapter")
        .include(SOURCE)
        .include(format!("{SOURCE}/include"))
        .include(format!("{SOURCE}/compat"))
        .include(format!("{SOURCE}/libmpg123"));
    if build.get_compiler().is_like_msvc() {
        build.std("c11").define("_CRT_SECURE_NO_WARNINGS", None);
        // The usual rules for numbers, also in the newest compiler: no change
        // of the sequence of operations, and no FMA instructions.
        build.flag("/fp:precise");
    } else {
        // GCC uses FMA instructions on ARM if this option is not there. They
        // round differently, so that the samples are not the same as on x86.
        build.std("gnu11").flag("-ffp-contract=off");
    }
    build
}
