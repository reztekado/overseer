// SPDX-License-Identifier: AGPL-3.0-only

//! Data about the computer, for the debug mode. It contains no name of a person
//! or of the computer.

use std::fs;

use overseer_cpu::Instructions;

/// The content of `system.json`.
pub fn describe() -> String {
    let value = serde_json::json!({
        "overseer": env!("CARGO_PKG_VERSION"),
        "system": std::env::consts::OS,
        "system_version": system_version(),
        "processor_type": std::env::consts::ARCH,
        "processor": processor(),
        "processor_threads": std::thread::available_parallelism().ok().map(usize::from),
        "instructions": Instructions::best().name(),
    });
    format!("{value:#}\n")
}

#[cfg(not(windows))]
fn system_version() -> Option<String> {
    let text = fs::read_to_string("/etc/os-release").ok()?;
    let name = text
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(name.trim_matches('"').to_owned())
}

#[cfg(windows)]
fn system_version() -> Option<String> {
    // The standard library does not know the version. This command is a part of
    // Windows.
    let output = std::process::Command::new("cmd")
        .args(["/C", "ver"])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn processor() -> Option<String> {
    // Windows
    if let Ok(name) = std::env::var("PROCESSOR_IDENTIFIER") {
        return Some(name);
    }
    // Linux: the name is in different lines on x86 and on a Raspberry Pi.
    let cpu = fs::read_to_string("/proc/cpuinfo").ok()?;
    let name = cpu.lines().find(|line| line.starts_with("model name"));
    match name.and_then(|line| line.split_once(':')) {
        Some((_, name)) => Some(name.trim().to_owned()),
        None => {
            let model = fs::read_to_string("/proc/device-tree/model").ok()?;
            Some(model.trim_end_matches('\0').to_owned())
        }
    }
}
