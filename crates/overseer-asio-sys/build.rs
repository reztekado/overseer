// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles the C++ adapter for the ASIO drivers of Windows.

use std::env::var_os;

fn main() {
    println!("cargo::rerun-if-changed=csrc");
    println!("cargo::rerun-if-changed=vendor");
    if var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .file("csrc/adapter.cpp")
        .include("vendor/asiosdk/common")
        .warnings(true)
        // The adapter does not use the C++ library.
        .cpp_link_stdlib(None)
        .flag_if_supported("-fno-exceptions")
        .flag_if_supported("-fno-rtti");
    if var_os("CARGO_FEATURE_SIMULATED").is_some() {
        build.file("csrc/simulated.cpp");
    }
    build.compile("overseer_asio");
    for library in ["advapi32", "ole32", "user32"] {
        println!("cargo::rustc-link-lib={library}");
    }
}
