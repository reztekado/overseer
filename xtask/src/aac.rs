// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles the separate AAC library, and tests the connection to it.
//!
//! The checks on GitHub do not do this, because the compiled library must not be
//! public. The library stays in the folder `target` of this computer.

use std::path::Path;

use crate::{Result, cargo_command, run_command};

pub fn test(root: &Path) -> Result {
    let target = root.join("target").join("aac");
    let build = ["build", "--release", "--locked"];
    // In this folder, Cargo also reads aac/.cargo/config.toml.
    run_command(
        cargo_command(&root.join("aac"), &build).env("CARGO_TARGET_DIR", &target),
        &build,
    )?;
    let library = target.join("release").join(format!(
        "{}overseer_aac{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    ));
    let test = [
        "test",
        "--package",
        "overseer-aac-sys",
        "--test",
        "real",
        "--release",
        "--locked",
        "--",
        "--ignored",
    ];
    run_command(
        cargo_command(root, &test).env("OVERSEER_AAC_LIBRARY", library),
        &test,
    )
}
