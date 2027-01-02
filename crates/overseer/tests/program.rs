// SPDX-License-Identifier: AGPL-3.0-only

//! Tests of the full program, as the user starts it.
//!
//! The key q needs a real terminal, so these tests do not include it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// The program in its own folder, because its files go next to it.
struct Installation {
    folder: PathBuf,
    program: PathBuf,
}

impl Installation {
    fn new(name: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("program-{name}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let source = Path::new(env!("CARGO_BIN_EXE_overseer"));
        let program = folder.join(source.file_name().unwrap());
        // Not a copy: Linux refuses to start a file while a different test
        // thread still has it open to write.
        fs::hard_link(source, &program).unwrap();
        Self { folder, program }
    }

    fn command(&self, line: &str) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(line.split_whitespace())
            // The files must not go to the current folder.
            .current_dir(env!("CARGO_TARGET_TMPDIR"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Starts the program, and waits for its end.
    fn run(&self, line: &str, code: i32) -> (String, String) {
        let output = self.command(line).output().unwrap();
        check(line, &output, code)
    }

    /// Starts the program without a command. It waits until something stops it.
    fn start(&self, line: &str) -> Child {
        let child = self.command(line).spawn().unwrap();
        wait_until(|| self.config().exists());
        child
    }

    fn config(&self) -> PathBuf {
        self.folder.join("overseer-config.txt")
    }

    fn data(&self) -> PathBuf {
        self.folder.join("overseer-data")
    }

    fn change_config(&self, old: &str, new: &str) {
        let text = fs::read_to_string(self.config()).unwrap();
        assert!(text.contains(old), "{text}");
        fs::write(self.config(), text.replace(old, new)).unwrap();
    }

    fn log(&self) -> String {
        fs::read_to_string(self.data().join("logs/overseer.log")).unwrap_or_default()
    }

    fn reports(&self) -> Vec<Value> {
        let mut paths = names(&self.data().join("reports"));
        paths.sort();
        paths
            .iter()
            .map(|path| serde_json::from_slice(&fs::read(path).unwrap()).unwrap())
            .collect()
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn check(line: &str, output: &Output, code: i32) -> (String, String) {
    let results = String::from_utf8(output.stdout.clone()).unwrap();
    let messages = String::from_utf8(output.stderr.clone()).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "overseer {line}\n{results}\n{messages}"
    );
    (results, messages)
}

fn names(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
        .unwrap_or_default()
}

fn wait_until(condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "it took too long"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Measures the tone for 10 seconds of audio.
const TONE: &str = "measure sim:tone --time 10s";

#[test]
fn measures_a_test_signal_and_writes_a_report() {
    let overseer = Installation::new("report");
    let (results, messages) = overseer.run(TONE, 0);
    assert!(
        results.contains("Integrated loudness  -23.0 LUFS"),
        "{results}"
    );
    assert!(messages.contains("Report: "), "{messages}");

    let reports = overseer.reports();
    assert_eq!(reports.len(), 1);
    let report = &reports[0];
    assert_eq!(report["source"], "sim:tone");
    assert_eq!(report["time"]["measured_s"], 10.0);
    assert_eq!(report["debug_mode"], false);
    let loudness = &report["audio"]["integrated_loudness_lufs"];
    assert!((loudness.as_f64().unwrap() + 23.0).abs() < 0.1);

    assert!(overseer.log().contains(" INFO end code 0\n"));
    assert_eq!(names(&overseer.data().join("debug")).len(), 0);
}

#[test]
fn all_files_are_next_to_the_program() {
    let overseer = Installation::new("files");
    overseer.run(TONE, 0);
    let mut files: Vec<_> = names(&overseer.folder)
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let program = overseer.program.file_name().unwrap().to_string_lossy();
    let mut expected = [&program, "overseer-config.txt", "overseer-data"];
    expected.sort_unstable();
    assert_eq!(files, expected);
}

#[test]
fn the_debug_mode_does_not_change_the_results() {
    let overseer = Installation::new("debug");
    overseer.run("measure sim:noise --time 20s", 0);
    overseer.run("measure sim:noise --time 20s --debug", 0);
    let reports = overseer.reports();
    assert_eq!(reports[0]["audio"], reports[1]["audio"]);
    assert_eq!(reports[1]["debug_mode"], true);

    let sessions = names(&overseer.data().join("debug"));
    assert_eq!(sessions.len(), 1);
    let read = |name: &str| fs::read_to_string(sessions[0].join(name)).unwrap();
    assert!(read("debug-00001.log").contains(" DEBUG settings "));
    assert_eq!(
        read("config.txt"),
        fs::read_to_string(overseer.config()).unwrap()
    );
    let system: Value = serde_json::from_str(&read("system.json")).unwrap();
    assert!(system["instructions"].is_string());
}

#[test]
fn a_wrong_command_has_code_2_and_writes_nothing() {
    let overseer = Installation::new("usage");
    for line in [
        "mesure",
        "config",
        "measure",
        "measure sim:tone --time 10",
        "measure sim:unknown",
        "measure https://example.com/radio",
        "--language fr",
    ] {
        let (results, messages) = overseer.run(line, 2);
        assert!(results.is_empty() && !messages.is_empty(), "{line}");
    }
    assert_eq!(names(&overseer.folder).len(), 1);
}

#[test]
fn speaks_portuguese_from_the_option_and_from_the_file() {
    let overseer = Installation::new("language");
    let (results, _) = overseer.run("--help --language pt", 0);
    assert!(results.contains("Opções:"), "{results}");
    overseer.run(TONE, 0);
    overseer.change_config("language = 'en'", "language = 'pt'");
    let (results, _) = overseer.run(TONE, 0);
    assert!(results.contains("Loudness integrado"), "{results}");
    let (results, _) = overseer.run(&format!("{TONE} --language en"), 0);
    assert!(results.contains("Integrated loudness"), "{results}");
}

#[test]
fn the_file_gives_the_time() {
    let overseer = Installation::new("time");
    overseer.run(TONE, 0);
    overseer.change_config("time_s = 600", "time_s = 3");
    overseer.run("measure sim:silence", 0);
    let report = overseer.reports().pop().unwrap();
    assert_eq!(report["time"]["measured_s"], 3.0);
    assert!(report["audio"]["integrated_loudness_lufs"].is_null());
}

#[test]
fn an_error_in_the_file_stops_the_start() {
    let overseer = Installation::new("config-error");
    overseer.run(TONE, 0);
    overseer.change_config("time_s = 600", "time_s = ten");
    for line in ["config check", TONE, ""] {
        let (_, messages) = overseer.run(line, 2);
        assert!(
            messages.contains("overseer-config.txt, line 19"),
            "{messages}"
        );
    }
    assert_eq!(overseer.reports().len(), 1);
    assert!(overseer.log().contains(" ERROR config-error "));
}

#[test]
fn a_lost_file_does_not_become_a_new_one() {
    let overseer = Installation::new("config-lost");
    overseer.run(TONE, 0);
    overseer.change_config("language = 'en'", "language = 'pt'");
    let content = fs::read(overseer.config()).unwrap();
    overseer.run(TONE, 0);

    let wrong = overseer.folder.join("overseer-config.txt.txt");
    fs::rename(overseer.config(), &wrong).unwrap();
    let (_, messages) = overseer.run(TONE, 2);
    assert!(messages.contains("overseer-config.txt.txt"), "{messages}");

    fs::remove_file(wrong).unwrap();
    let (_, messages) = overseer.run(TONE, 2);
    let copy = names(&overseer.data().join("config-backup"))
        .into_iter()
        .max()
        .unwrap();
    assert!(messages.contains(&copy.display().to_string()), "{messages}");
    assert!(!overseer.config().exists());
    // The newest copy has the change of the user.
    assert_eq!(fs::read(copy).unwrap(), content);
}

#[test]
fn adds_new_settings_and_keeps_the_text_of_the_user() {
    let overseer = Installation::new("config-update");
    fs::write(
        overseer.config(),
        "# my note\nlanguage = 'en' # here\n[debug]\nenabled = false\n",
    )
    .unwrap();
    let (results, _) = overseer.run("config check", 0);
    assert!(results.contains("measure.time_s = 600"), "{results}");
    overseer.run("config update", 0);
    let text = fs::read_to_string(overseer.config()).unwrap();
    assert!(
        text.starts_with("# my note\nlanguage = 'en' # here\n"),
        "{text}"
    );
    assert!(text.contains("max_size_mb = 1000"), "{text}");
    let (results, _) = overseer.run("config check", 0);
    assert!(!results.contains("measure.time_s"), "{results}");
}

#[test]
fn only_one_overseer_uses_a_folder() {
    let overseer = Installation::new("lock");
    let mut first = overseer.start("");
    let (_, messages) = overseer.run(TONE, 2);
    let stopped = first.try_wait().unwrap();
    first.kill().unwrap();
    first.wait().unwrap();
    assert!(messages.contains("already uses"), "{messages}");
    assert!(stopped.is_none());
    // The system releases the folder, also after a crash.
    overseer.run(TONE, 0);
}

#[cfg(unix)]
mod signals {
    use super::*;

    fn signal(child: &Child, name: &str) {
        let status = Command::new("sh")
            .args(["-c", &format!("kill -{name} {}", child.id())])
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn a_signal_stops_the_wait() {
        for name in ["INT", "TERM"] {
            let overseer = Installation::new(&format!("signal-{name}"));
            let child = overseer.start("");
            // The signals operate a short time after the file is there.
            std::thread::sleep(Duration::from_millis(500));
            signal(&child, name);
            check("", &child.wait_with_output().unwrap(), 0);
            assert!(overseer.log().ends_with(" INFO end code 0\n"));
        }
    }

    #[test]
    fn a_stopped_measurement_has_a_report() {
        let overseer = Installation::new("signal-measure");
        let child = overseer.start("measure sim:tone --time 744h");
        std::thread::sleep(Duration::from_millis(500));
        signal(&child, "INT");
        check("measure", &child.wait_with_output().unwrap(), 0);
        let report = overseer.reports().pop().unwrap();
        assert_eq!(report["time"]["stopped_by_user"], true);
        assert!(report["time"]["measured_s"].as_f64().unwrap() > 0.0);
    }

    #[test]
    fn reads_the_changed_file_while_it_operates() {
        let overseer = Installation::new("signal-config");
        let child = overseer.start("");
        std::thread::sleep(Duration::from_millis(500));
        let debug = overseer.data().join("debug");
        overseer.change_config("enabled = false", "enabled = true");
        wait_until(|| names(&debug).len() == 1);
        // An error does not stop overseer.
        overseer.change_config("language = 'en'", "language = en");
        wait_until(|| overseer.log().contains(" ERROR config-error "));
        overseer.change_config("language = en", "language = 'pt'");
        // One check finds the change, and the next one uses it.
        std::thread::sleep(Duration::from_secs(5));
        signal(&child, "INT");
        let (_, messages) = check("", &child.wait_with_output().unwrap(), 0);
        assert!(
            messages.contains("continues with the last correct configuration"),
            "{messages}"
        );
        assert!(
            messages.contains("O overseer leu o arquivo de configuração de novo: language = 'pt'"),
            "{messages}"
        );
    }
}
