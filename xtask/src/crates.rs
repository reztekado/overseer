// SPDX-License-Identifier: AGPL-3.0-only

//! The checks of the crates.

use std::path::Path;

use crate::{Result, cargo, list, read};

/// Makes sure that only the `-sys` crates can contain unsafe code, then uses
/// cargo-deny to compare the crates with the rules in `deny.toml`.
pub fn check(root: &Path) -> Result {
    let mut problems = Vec::new();
    for folder in list(&root.join("crates"))? {
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        if !name.ends_with("-sys") && !uses_workspace_lints(&read(&folder.join("Cargo.toml"))?) {
            problems.push(format!(
                "crates/{name}/Cargo.toml must contain [lints] with workspace = true"
            ));
        }
    }
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    cargo(root, &["deny", "--all-features", "--locked", "check"]).map_err(|error| {
        format!("{error}\nIf cargo-deny is not installed, refer to doc/en/developer/README.md")
    })
}

/// True if the `[lints]` table of the manifest contains `workspace = true`.
fn uses_workspace_lints(manifest: &str) -> bool {
    manifest
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "[lints]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .any(|line| line == "workspace = true")
}

#[cfg(test)]
mod tests {
    use super::uses_workspace_lints;

    #[test]
    fn finds_the_workspace_lints() {
        assert!(uses_workspace_lints("[lints]\nworkspace = true\n"));
        assert!(!uses_workspace_lints("[package]\nname = \"a\"\n"));
        assert!(!uses_workspace_lints(
            "[lints]\n\n[other]\nworkspace = true\n"
        ));
    }
}
