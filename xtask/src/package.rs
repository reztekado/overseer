// SPDX-License-Identifier: AGPL-3.0-only

//! Collects the files that GitHub publishes for tests: the programs and the
//! separate AAC library, each with the licence texts of all its parts.
//!
//! The AAC library always has its own folder. Its licence does not agree with
//! the GPL, so it must never be in the folder of the programs.

use std::fs;
use std::path::{Path, PathBuf};

use crate::{Result, cargo_command, list, run_command};

/// The start of the names of licence files, in lowercase letters.
const LICENCE_NAMES: [&str; 5] = ["license", "licence", "copying", "copyright", "notice"];

/// Makes the final version of overseer and of all the test programs, and puts
/// them in a new folder in `output`, with their licence texts.
pub fn programs(root: &Path, output: &Path) -> Result {
    let build = [
        "build",
        "--release",
        "--locked",
        "--workspace",
        "--exclude",
        "xtask",
        "--bins",
        "--examples",
    ];
    let mut command = cargo_command(root, &build);
    if cfg!(windows) {
        // Without this, the programs need the Visual C++ files of Microsoft.
        command.env("RUSTFLAGS", "-C target-feature=+crt-static");
    }
    run_command(&mut command, &build)?;

    let folder = new_folder(output, &format!("overseer-test-{}", system()?))?;
    let release = root.join("target").join("release");
    let program = |name: &str| format!("{name}{}", std::env::consts::EXE_SUFFIX);
    copy(
        &release.join(program("overseer")),
        &folder.join(program("overseer")),
    )?;
    for source in examples(root)? {
        let name = program(&file_stem(&source));
        copy(&release.join("examples").join(&name), &folder.join(&name))?;
    }
    // The speech meter reads this file when it starts.
    copy(
        &root.join("speech").join("speech.safetensors"),
        &folder.join("speech.safetensors"),
    )?;
    for (language, name) in [("en", "READ-ME.txt"), ("pt", "LEIA-ME.txt")] {
        let page = root.join("doc").join(language).join("user");
        copy(&page.join("test-programs.md"), &folder.join(name))?;
    }
    copy(&root.join("LICENSE"), &folder.join("LICENSE.txt"))?;
    write(&folder.join("SOURCE.txt"), &source_text())?;

    let licences = folder.join("licenses");
    for crate_folder in list(&root.join("crates"))? {
        let name = file_name(&crate_folder);
        copy_licences(&crate_folder, &licences.join(&name))?;
        let vendor = crate_folder.join("vendor");
        if vendor.is_dir() {
            for library in list(&vendor)? {
                let target = licences.join(file_name(&library));
                if copy_licences(&library, &target)? == 0 {
                    return Err(format!("No licence text in {}", library.display()));
                }
            }
        }
    }
    copy_licences(&root.join("speech"), &licences.join("speech"))?;
    copy(
        &root.join("speech").join("README.md"),
        &licences.join("speech").join("README.md"),
    )?;
    crate_licences(
        root,
        &["--workspace", "--exclude", "xtask"],
        root,
        &licences,
    )?;
    rust_licences(root, &licences)?;
    println!("The programs are ready: {}", folder.display());
    Ok(())
}

/// Puts a compiled AAC library in a new folder in `output`, with its licence
/// texts and the source code. The licence of Fraunhofer asks for the two.
pub fn aac(root: &Path, library: &Path, output: &Path) -> Result {
    let folder = new_folder(output, &format!("overseer-aac-{}", system()?))?;
    copy(library, &folder.join(file_name(library)))?;
    let source = root.join("aac");
    copy(&source.join("README.md"), &folder.join("AAC-READ-ME.txt"))?;
    copy(&source.join("NOTICE"), &folder.join("AAC-NOTICE.txt"))?;

    let licences = folder.join("aac-licenses");
    copy(
        &source.join("LICENSE"),
        &licences.join("overseer-aac").join("LICENSE"),
    )?;
    let decoder = crate_licences(&source, &[], root, &licences)?
        .ok_or("The source code of the AAC decoder is not there")?;
    copy(
        &decoder.join("NOTICE"),
        &licences.join("fdk-aac").join("NOTICE"),
    )?;
    rust_licences(root, &licences)?;

    let code = folder.join("aac-source");
    copy_folder(&decoder, &code.join("fdk-aac"))?;
    copy_folder(&source, &code.join("aac"))?;
    println!("The AAC library is ready: {}", folder.display());
    Ok(())
}

/// The name of the system in the names of the published files. The names of
/// the AAC library use the same words.
fn system() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Ok("windows-x64"),
        ("linux", "x86_64") => Ok("linux-x64"),
        ("linux", "aarch64") => Ok("linux-arm64"),
        (os, arch) => Err(format!("There are no files for {os} on {arch}")),
    }
}

/// The source files of all the test programs.
fn examples(root: &Path) -> Result<Vec<PathBuf>> {
    let mut sources = Vec::new();
    for folder in list(&root.join("crates"))? {
        let folder = folder.join("examples");
        if folder.is_dir() {
            sources.extend(list(&folder)?);
        }
    }
    Ok(sources)
}

fn source_text() -> String {
    let commit = std::env::var("GITHUB_SHA").ok();
    let tree = commit.as_deref().unwrap_or("main");
    format!(
        "overseer\n\
         Commit: {}\n\
         Source code: https://github.com/reztekado/overseer/tree/{tree}\n\
         License: AGPL-3.0-only, in the file LICENSE.txt\n\
         The licenses of the parts from other persons are in the folder licenses.\n",
        commit.as_deref().unwrap_or("not known, a local build"),
    )
}

/// Copies the licence texts of all the crates from other persons that `folder`
/// uses on this system. Gives the source folder of the AAC decoder, which comes
/// from a Git repository, if `folder` uses it.
fn crate_licences(
    folder: &Path,
    options: &[&str],
    root: &Path,
    target: &Path,
) -> Result<Option<PathBuf>> {
    let mut args = vec![
        "tree", "--locked", "--edges", "normal", "--prefix", "none", "--format", "{p}",
    ];
    args.extend(options);
    let output = cargo_command(folder, &args)
        .output()
        .map_err(|error| format!("Cannot start cargo tree: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let root = root.display().to_string();
    let home = cargo_home()?;
    let mut decoder = None;
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        // For example: "tokio v1.55.1", and then the source if it is not crates.io.
        let Some((name, rest)) = line.split_once(" v") else {
            continue;
        };
        if rest.contains(&root) {
            continue;
        }
        if name == "aac" {
            decoder = Some(decoder_folder(&home, rest)?);
            continue;
        }
        let version = rest.split(' ').next().unwrap_or_default();
        let name = format!("{name}-{version}");
        let mut count = 0;
        for registry in list(&home.join("registry").join("src"))? {
            let source = registry.join(&name);
            if source.is_dir() {
                count += copy_licences(&source, &target.join(&name))?;
            }
        }
        if count == 0 {
            return Err(format!("No licence text for the crate {name}"));
        }
    }
    Ok(decoder)
}

/// The main folder of the decoder repository. Cargo names the folder with the
/// start of the commit, as at the end of `package`: "0.1.0 (https://...#ec82feb3)".
fn decoder_folder(home: &Path, package: &str) -> Result<PathBuf> {
    let commit = package
        .split_once('#')
        .map(|(_, commit)| commit.split(')').next().unwrap_or_default())
        .filter(|commit| !commit.is_empty())
        .ok_or_else(|| format!("No commit in {package}"))?;
    for repository in list(&home.join("git").join("checkouts"))? {
        for folder in list(&repository)? {
            let name = file_name(&folder);
            if commit.starts_with(&name) || name.starts_with(commit) {
                return Ok(folder);
            }
        }
    }
    Err(format!("Cargo has no source code for the commit {commit}"))
}

fn cargo_home() -> Result<PathBuf> {
    if let Some(home) = std::env::var_os("CARGO_HOME") {
        return Ok(home.into());
    }
    std::env::home_dir()
        .map(|home| home.join(".cargo"))
        .ok_or_else(|| "Cannot find the folder of Cargo".to_owned())
}

/// Copies the licence texts of the Rust standard library.
fn rust_licences(root: &Path, target: &Path) -> Result {
    let output = std::process::Command::new("rustc")
        .args(["--print", "sysroot"])
        .current_dir(root)
        .output()
        .map_err(|error| format!("Cannot start rustc: {error}"))?;
    let sysroot = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let source = Path::new(&sysroot).join("share").join("doc").join("rust");
    let target = target.join("rust");
    let name = "COPYRIGHT-library.html";
    copy(&source.join(name), &target.join(name))?;
    copy_folder(&source.join("licenses"), &target.join("licenses"))
}

/// Copies the licence texts that are directly in `source`, and counts them.
fn copy_licences(source: &Path, target: &Path) -> Result<usize> {
    let mut count = 0;
    for path in list(source)? {
        let name = file_name(&path);
        if path.is_file() && is_licence(&name) {
            copy(&path, &target.join(name))?;
            count += 1;
        }
    }
    Ok(count)
}

fn is_licence(name: &str) -> bool {
    let name = name.to_lowercase();
    LICENCE_NAMES.iter().any(|start| name.starts_with(start))
}

/// Makes an empty folder. An old folder with this name disappears.
fn new_folder(output: &Path, name: &str) -> Result<PathBuf> {
    let folder = output.join(name);
    if folder.exists() {
        fs::remove_dir_all(&folder)
            .map_err(|error| format!("Cannot remove {}: {error}", folder.display()))?;
    }
    fs::create_dir_all(&folder)
        .map_err(|error| format!("Cannot make {}: {error}", folder.display()))?;
    Ok(folder)
}

/// Copies a folder, but not the data of Git and the results of Cargo.
fn copy_folder(source: &Path, target: &Path) -> Result {
    for path in list(source)? {
        let name = file_name(&path);
        if path.is_dir() {
            if name != ".git" && name != "target" {
                copy_folder(&path, &target.join(name))?;
            }
        } else if name != ".git" && name != ".cargo-ok" {
            copy(&path, &target.join(name))?;
        }
    }
    Ok(())
}

fn copy(source: &Path, target: &Path) -> Result {
    let error = |error| {
        format!(
            "Cannot copy {} to {}: {error}",
            source.display(),
            target.display()
        )
    };
    if let Some(folder) = target.parent() {
        fs::create_dir_all(folder).map_err(error)?;
    }
    fs::copy(source, target).map(|_| ()).map_err(error)
}

fn write(path: &Path, text: &str) -> Result {
    fs::write(path, text).map_err(|error| format!("Cannot write {}: {error}", path.display()))
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::is_licence;

    #[test]
    fn finds_licence_files() {
        for name in [
            "LICENSE-MIT",
            "license-apache-2.0",
            "COPYING.Xiph",
            "NOTICE",
        ] {
            assert!(is_licence(name), "{name}");
        }
        assert!(!is_licence("README.md"));
    }
}
