// SPDX-License-Identifier: AGPL-3.0-only

//! Compiles the separate AAC library, and tests the connection to it.
//!
//! The compiled library must not be public. On your computer, it stays in the
//! folder `target`. On GitHub, it disappears with the computer of the job, and
//! [`check_workflows`] makes sure that no job can keep it.

use std::path::{Path, absolute};

use crate::{Result, cargo_command, list, read, run_command};

/// Text that shows that a job compiles the real library or uses it.
const MARKS: [&str; 3] = ["aac/build", "aac\\build", "test-aac"];

/// Compiles the library, and tests it.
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
    test_library(root, &library)
}

/// Tests a library that is already compiled.
pub fn test_library(root: &Path, library: &Path) -> Result {
    // The test operates in a different folder, so the path must be absolute.
    let library = absolute(library).map_err(|error| error.to_string())?;
    for package in ["overseer-aac-sys", "overseer-input"] {
        let test = [
            "test",
            "--package",
            package,
            "--test",
            "real",
            "--release",
            "--locked",
            "--",
            "--ignored",
        ];
        run_command(
            cargo_command(root, &test).env("OVERSEER_AAC_LIBRARY", &library),
            &test,
        )?;
    }
    Ok(())
}

/// Makes sure that a job with the real library uses no action that can store
/// files. Only the checkout action is permitted there.
pub fn check_workflows(root: &Path) -> Result {
    let mut problems = Vec::new();
    for path in list(&root.join(".github").join("workflows"))? {
        for problem in problems_of(&read(&path)?) {
            problems.push(format!("{}: {problem}", path.display()));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn problems_of(workflow: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (name, lines) in jobs(workflow) {
        if !lines
            .iter()
            .any(|line| MARKS.iter().any(|mark| line.contains(mark)))
        {
            continue;
        }
        for line in lines {
            let line = line.trim_start_matches("- ");
            if let Some(action) = line.strip_prefix("uses:").map(str::trim)
                && !action.starts_with("actions/checkout@")
            {
                problems.push(format!(
                    "the job {name} has the real AAC library, so it must not use {action}"
                ));
            }
        }
    }
    problems
}

/// The name and the lines of each job, without the comments.
fn jobs(workflow: &str) -> Vec<(&str, Vec<&str>)> {
    let mut jobs: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in workflow.lines().skip_while(|line| *line != "jobs:").skip(1) {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        if line.starts_with("  ") && !line.starts_with("   ") {
            jobs.push((text.trim_end_matches(':'), Vec::new()));
        } else if let Some((_, lines)) = jobs.last_mut() {
            lines.push(text);
        }
    }
    jobs
}

#[cfg(test)]
mod tests {
    use super::problems_of;

    const WORKFLOW: &str = "\
on:
  push:
jobs:
  test:
    steps:
      # Not here: aac/build.sh
      - uses: actions/cache/save@1
  aac:
    steps:
      - uses: actions/checkout@1
      - run: sh aac/build.sh
";

    #[test]
    fn a_job_with_the_library_can_use_checkout() {
        assert!(problems_of(WORKFLOW).is_empty());
    }

    #[test]
    fn a_job_with_the_library_cannot_store_files() {
        for action in ["actions/upload-artifact@1", "actions/cache@1"] {
            for step in [
                format!("      - uses: {action}\n"),
                format!("      - name: Save\n        uses: {action}\n"),
            ] {
                let problems = problems_of(&(WORKFLOW.to_owned() + &step));
                assert_eq!(problems.len(), 1, "{step}");
                assert!(problems[0].contains(action));
            }
        }
    }
}
