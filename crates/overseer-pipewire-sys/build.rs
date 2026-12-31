// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles the C adapter. It uses only the headers of PipeWire. The program
//! file does not need the PipeWire library when it starts.

fn main() {
    println!("cargo::rerun-if-changed=csrc");
    #[cfg(target_os = "linux")]
    linux::compile();
}

#[cfg(target_os = "linux")]
mod linux {
    use std::path::PathBuf;
    use std::process::Command;

    pub fn compile() {
        println!("cargo::rerun-if-env-changed=PKG_CONFIG_PATH");
        let mut build = cc::Build::new();
        build
            .file("csrc/adapter.c")
            .std("gnu11")
            .warnings(true)
            .extra_warnings(true)
            // Many macros of the PipeWire headers leave out fields.
            .flag("-Wno-missing-field-initializers")
            .flag("-Wno-unused-parameter");
        for folder in header_folders() {
            // As system headers, they give no warnings in our build.
            build.flag("-isystem").flag(folder);
        }
        build.compile("overseer_pipewire");
    }

    fn header_folders() -> Vec<PathBuf> {
        let output = Command::new("pkg-config")
            .args(["--cflags-only-I", "libpipewire-0.3 >= 1.6"])
            .output();
        match output {
            Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
                .split_whitespace()
                .filter_map(|flag| flag.strip_prefix("-I"))
                .map(PathBuf::from)
                .collect(),
            _ => panic!(
                "The headers of PipeWire 1.6 or newer are necessary. \
                 On Fedora, use: sudo dnf install pipewire-devel"
            ),
        }
    }
}
