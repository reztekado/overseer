// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles libusb, the RTL-SDR driver and the adapter.
//!
//! The files in `native` contain the versions and the options.

use std::env;
use std::path::Path;

const LIBUSB: &str = "vendor/libusb/libusb";
const DRIVER: &str = "vendor/rtl-sdr";

fn main() {
    for folder in ["adapter", "vendor", "build.rs"] {
        println!("cargo:rerun-if-changed={folder}");
    }
    let system = env::var("CARGO_CFG_TARGET_OS").expect("Cargo sets the system");
    let simulated = env::var_os("CARGO_FEATURE_SIMULATED").is_some();
    // A library must come before the libraries that it uses.
    driver(&system, simulated);
    adapter(simulated);
    libusb(&system);
    if system == "windows" {
        // libusb uses a hidden window to get the messages about new devices.
        println!("cargo:rustc-link-lib=user32");
    }
}

/// The options for all the C files.
fn build() -> cc::Build {
    let mut build = cc::Build::new();
    build.include(LIBUSB);
    build
}

fn libusb(system: &str) {
    let mut build = build();
    // The warnings are for the authors of libusb, not for us.
    build.warnings(false).cargo_warnings(false);
    let mut files = vec!["core", "descriptor", "hotplug", "io", "strerror", "sync"];
    match system {
        "windows" => {
            build
                .include("vendor/libusb/msvc")
                .define("_WIN32_WINNT", "_WIN32_WINNT_VISTA")
                .define("_CRT_SECURE_NO_WARNINGS", None)
                .define("LIBUSB_WINDOWS_HOTPLUG", None);
            files.extend([
                "os/events_windows",
                "os/threads_windows",
                "os/windows_common",
                "os/windows_hotplug",
                "os/windows_usbdk",
                "os/windows_winusb",
            ]);
        }
        "linux" => {
            build.include("adapter/libusb-linux").std("gnu11");
            files.extend([
                "os/events_posix",
                "os/threads_posix",
                "os/linux_netlink",
                "os/linux_usbfs",
            ]);
        }
        _ => panic!("overseer does not support the system {system}"),
    }
    for file in files {
        build.file(Path::new(LIBUSB).join(file).with_extension("c"));
    }
    build.compile("overseer_libusb");
}

fn driver(system: &str, simulated: bool) {
    let mut build = build();
    build
        .warnings(false)
        .cargo_warnings(false)
        .include(format!("{DRIVER}/include"))
        .include("adapter")
        .define("rtlsdr_STATIC", None);
    if system == "linux" {
        build.define("DETACH_KERNEL_DRIVER", "1");
    }
    if simulated {
        build.define("OV_SIMULATED", None);
    }
    let first = if build.get_compiler().is_like_msvc() {
        "/FI"
    } else {
        "-include"
    };
    build.flag(first).flag("redirect.h");
    for file in [
        "librtlsdr",
        "tuner_e4k",
        "tuner_fc0012",
        "tuner_fc0013",
        "tuner_fc2580",
        "tuner_r82xx",
    ] {
        build.file(format!("{DRIVER}/src/{file}.c"));
    }
    build.compile("overseer_rtlsdr");
}

fn adapter(simulated: bool) {
    let mut build = build();
    build
        .include(format!("{DRIVER}/include"))
        .define("rtlsdr_STATIC", None)
        .extra_warnings(true)
        .std("c11")
        .file("adapter/adapter.c");
    if simulated {
        build
            .define("OV_SIMULATED", None)
            .define("_CRT_SECURE_NO_WARNINGS", None)
            .file("adapter/simulated.c");
    }
    build.compile("overseer_adapter");
}
