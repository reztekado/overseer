// SPDX-License-Identifier: AGPL-3.0-only

//! The overseer program: command line, start and stop.
//!
//! This is the base of the program. It has the commands, the configuration file,
//! the logs and the debug mode, and it measures test signals. The streams, the
//! FM stations and the web page come later.

mod cli;
mod config;
mod console;
mod exit;
mod folders;
mod language;
mod log;
mod measure;
mod stop;
mod system;
#[cfg(test)]
mod test_folder;
mod time;

use std::ffi::OsString;
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;
use std::time::Duration;

use cli::{Invocation, Task, Text};
use config::definition::Value;
use config::{Change, ConfigError, Origin, Settings, Watcher};
use exit::Exit;
use folders::{CONFIG_FILE, FolderError, Folders, Lock};
use language::Language;
use log::{DebugStart, Log};
use measure::Signal;
use stop::{Listener, Stop};

/// The time between two checks of the configuration file.
const CONFIG_INTERVAL: Duration = Duration::from_secs(2);

fn main() -> ExitCode {
    // An error in overseer must not leave the terminal in the wrong mode.
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |information| {
        stop::restore_terminal();
        usual(information);
    }));
    panic::catch_unwind(run).unwrap_or(Exit::Internal).into()
}

fn run() -> Exit {
    let args: Vec<OsString> = std::env::args_os().collect();
    let folders = match Folders::find() {
        Ok(folders) => folders,
        Err(error) => {
            console::message(&format!("overseer cannot find its program file: {error}"));
            return Exit::Usage;
        }
    };
    // The help and the errors of the command line also use the language of the
    // configuration file. An error in the file gives its message later.
    let language = cli::find_language(&args).unwrap_or_else(|| {
        config::load(&folders)
            .ok()
            .flatten()
            .map(|settings| settings.language())
            .unwrap_or_default()
    });
    let invocation = match cli::parse(&args, language) {
        Ok(invocation) => invocation,
        Err(Text::Help(text)) => {
            console::result(&text);
            return Exit::Success;
        }
        Err(Text::Error(text)) => {
            console::message(&text);
            return Exit::Usage;
        }
    };
    match &invocation.task {
        Task::ConfigCheck | Task::ConfigShow => show_config(&folders, &invocation, language),
        Task::ConfigPath => show_paths(&folders, language),
        Task::ConfigUpdate => update_config(&folders, language),
        Task::Measure { source, time } => match Signal::from_source(source) {
            Some(signal) => match Session::start(&folders, &invocation, language) {
                Ok(session) => session.finish(|session| session.measure(signal, source, *time)),
                Err(exit) => exit,
            },
            None => {
                console::message(&language.pick(
                    format!("This version cannot measure {source}. It has only these test signals: sim:tone, sim:noise, sim:silence."),
                    format!("Esta versão não consegue medir {source}. Ela só tem estes sinais de teste: sim:tone, sim:noise, sim:silence."),
                ));
                Exit::Usage
            }
        },
        Task::Wait => match Session::start(&folders, &invocation, language) {
            Ok(session) => session.finish(Session::wait),
            Err(exit) => exit,
        },
    }
}

/// `overseer config check` and `overseer config show`. They write nothing.
fn show_config(folders: &Folders, invocation: &Invocation, language: Language) -> Exit {
    let path = folders.config();
    let path = path.display();
    let mut settings = match config::load(folders) {
        Ok(Some(settings)) => settings,
        Ok(None) => {
            console::result(&language.pick(
                format!("There is no {path} yet. overseer makes it at the first start."),
                format!("{path} ainda não existe. O overseer o cria na primeira execução."),
            ));
            return Exit::Success;
        }
        Err(error) => {
            console::message(&error.describe(language));
            return Exit::Usage;
        }
    };
    if invocation.task == Task::ConfigCheck {
        console::result(&language.pick(
            format!("{path} is correct."),
            format!("{path} está correto."),
        ));
        if let Some(text) = missing(&settings, language) {
            console::result(&text);
        }
        return Exit::Success;
    }
    apply_options(&mut settings, invocation);
    for (name, value, origin) in settings.iter() {
        let origin = match origin {
            Origin::Default => language
                .pick(
                    "default value, not in the file",
                    "valor padrão, não está no arquivo",
                )
                .to_owned(),
            Origin::File(line) => language.pick(
                format!("file, line {line}"),
                format!("arquivo, linha {line}"),
            ),
            Origin::CommandLine => language.pick("command line", "linha de comando").to_owned(),
        };
        console::result(&format!("{name} = {}  ({origin})", value.text()));
    }
    Exit::Success
}

fn show_paths(folders: &Folders, language: Language) -> Exit {
    for (name, path) in [
        (
            language.pick("Program", "Programa"),
            folders.program().to_owned(),
        ),
        (
            language.pick("Configuration", "Configuração"),
            folders.config(),
        ),
        (
            language.pick("Old configurations", "Configurações antigas"),
            folders.config_backup(),
        ),
        (language.pick("Reports", "Relatórios"), folders.reports()),
        (language.pick("Logs", "Logs"), folders.logs()),
        (
            language.pick("Debug files", "Arquivos de depuração"),
            folders.debug(),
        ),
    ] {
        console::result(&format!("{name}: {}", path.display()));
    }
    Exit::Success
}

fn update_config(folders: &Folders, language: Language) -> Exit {
    let _lock = match folders.lock() {
        Ok(lock) => lock,
        Err(error) => return folder_error(&error, language),
    };
    let result = match config::load(folders) {
        Ok(Some(_)) => config::update(folders, language),
        Ok(None) => config::create(folders, language).map(|_| Vec::new()),
        Err(error) => Err(error),
    };
    match result {
        Ok(names) if names.is_empty() => {
            console::result(language.pick(
                "The configuration file has all the settings.",
                "O arquivo de configuração tem todas as configurações.",
            ));
            Exit::Success
        }
        Ok(names) => {
            let names = names.join(", ");
            console::result(&language.pick(
                format!("overseer added these settings, with their default values: {names}"),
                format!("O overseer adicionou estas configurações, com os valores padrão: {names}"),
            ));
            Exit::Success
        }
        Err(error) => {
            console::message(&error.describe(language));
            Exit::Usage
        }
    }
}

/// The settings that are not in the file, as a message.
fn missing(settings: &Settings, language: Language) -> Option<String> {
    let names: Vec<String> = settings
        .iter()
        .filter(|(_, _, origin)| *origin == Origin::Default)
        .map(|(name, value, _)| format!("{name} = {}", value.text()))
        .collect();
    if names.is_empty() {
        return None;
    }
    let names = names.join(", ");
    Some(language.pick(
        format!("These settings are not in the file, so overseer uses their default values: {names}\nTo add them, use: overseer config update"),
        format!("Estas configurações não estão no arquivo, e o overseer usa os valores padrão: {names}\nPara adicioná-las, use: overseer config update"),
    ))
}

/// The command line has priority over the file.
fn apply_options(settings: &mut Settings, invocation: &Invocation) {
    if let Some(language) = invocation.language {
        let code = language.pick("en", "pt");
        settings.set("", "language", Value::Choice(code));
    }
    if invocation.debug {
        settings.set("debug", "enabled", Value::Switch(true));
    }
}

fn folder_error(error: &FolderError, language: Language) -> Exit {
    console::message(&match error {
        FolderError::InUse(path) => {
            let path = path.display();
            language.pick(
                format!("A different overseer already uses {path}. Stop it first, or copy the program to a different folder."),
                format!("Outro overseer já usa {path}. Pare-o primeiro, ou copie o programa para outra pasta."),
            )
        }
        FolderError::Write(path, error) => {
            let path = path.display();
            language.pick(
                format!("overseer cannot write {path}: {error}\nMove the program to a folder where you can write, for example in your documents or on a USB drive."),
                format!("O overseer não consegue gravar {path}: {error}\nMova o programa para uma pasta em que você possa gravar, por exemplo nos seus documentos ou em um pendrive."),
            )
        }
    });
    Exit::Usage
}

/// The parts that operate while overseer measures or waits.
struct Session {
    folders: Folders,
    invocation: Invocation,
    settings: Settings,
    language: Language,
    log: Log,
    stop: Stop,
    listener: Listener,
    _lock: Lock,
}

impl Session {
    fn start(folders: &Folders, invocation: &Invocation, language: Language) -> Result<Self, Exit> {
        let lock = folders
            .lock()
            .map_err(|error| folder_error(&error, language))?;
        let log = Log::start(&folders.logs())
            .map_err(|error| folder_error(&FolderError::Write(folders.logs(), error), language))?;
        log.info(
            "start",
            &format!(
                "overseer {} on {} {}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        );
        let result =
            Self::load_settings(folders, invocation, language, &log).and_then(|settings| {
                let stop = Stop::default();
                let listener = Listener::start(&stop).map_err(|error| {
                    log.error("stop-signal", &error);
                    console::message(&language.pick(
                        format!("overseer cannot receive the signals of the system: {error}"),
                        format!("O overseer não consegue receber os sinais do sistema: {error}"),
                    ));
                    Exit::Internal
                })?;
                Ok((settings, stop, listener))
            });
        match result {
            Ok((settings, stop, listener)) => Ok(Self {
                folders: folders.clone(),
                invocation: invocation.clone(),
                language: settings.language(),
                settings,
                log,
                stop,
                listener,
                _lock: lock,
            }),
            Err(exit) => {
                log.info("end", &format!("code {}", exit.code()));
                log.end();
                Err(exit)
            }
        }
    }

    fn load_settings(
        folders: &Folders,
        invocation: &Invocation,
        language: Language,
        log: &Log,
    ) -> Result<Settings, Exit> {
        // --debug operates also if the file has an error.
        if invocation.debug {
            start_debug(folders, log, DEBUG_SIZE_WITHOUT_FILE);
        }
        let loaded = match config::load(folders) {
            Ok(Some(settings)) => Ok(settings),
            Ok(None) => config::create(folders, language).inspect(|_| {
                let path = folders.config();
                let path = path.display();
                log.info("config-new", "made the configuration file");
                console::message(&language.pick(
                    format!("overseer made its configuration file: {path}"),
                    format!("O overseer criou o seu arquivo de configuração: {path}"),
                ));
            }),
            Err(error) => Err(error),
        };
        let mut settings = loaded.map_err(|error| {
            log.error("config-error", &error.describe(Language::English));
            console::message(&error.describe(language));
            if !matches!(error, ConfigError::Write(_)) {
                console::message(language.pick(
                    "overseer did not start. Correct this, and start overseer again.",
                    "O overseer não iniciou. Corrija isto, e inicie o overseer de novo.",
                ));
            }
            Exit::Usage
        })?;
        if let Err(error) = config::keep_copy(folders) {
            log.warning("config-copy", &error.to_string());
        }
        if let Some(text) = missing(&settings, language) {
            log.warning(
                "config-missing",
                &missing(&settings, Language::English).unwrap_or_default(),
            );
            console::message(&text);
        }
        apply_options(&mut settings, invocation);
        if log.debug_mode() {
            log.set_debug_size(settings.debug_size());
        } else if settings.debug() {
            start_debug(folders, log, settings.debug_size());
        }
        Ok(settings)
    }

    /// Does the task, and then closes all parts in the correct sequence. The log
    /// also gets an internal error.
    fn finish(mut self, task: impl FnOnce(&mut Self) -> Exit) -> Exit {
        if self.log.debug_mode() {
            console::message(self.language.pick(
                "Debug mode is on. It writes more files.",
                "O modo de depuração está ligado. Ele grava mais arquivos.",
            ));
        }
        let result = panic::catch_unwind(AssertUnwindSafe(|| task(&mut self)));
        let Self {
            log,
            listener,
            language,
            ..
        } = self;
        drop(listener);
        let exit = result.unwrap_or_else(|cause| {
            let text = cause
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| cause.downcast_ref::<&str>().copied())
                .unwrap_or("no text");
            log.error("internal-error", text);
            console::message(language.pick(
                "overseer stopped because of an internal error. The log contains the details.",
                "O overseer parou por causa de um erro interno. O log contém os detalhes.",
            ));
            Exit::Internal
        });
        log.info("end", &format!("code {}", exit.code()));
        log.end();
        exit
    }

    fn measure(&mut self, signal: Signal, source: &str, time: Option<Duration>) -> Exit {
        let language = self.language;
        let time = time.unwrap_or_else(|| Duration::from_secs(self.settings.measure_time()));
        self.log.info(
            "measure-start",
            &format!("source {source}, time {} s", time.as_secs()),
        );
        self.log.debug("settings", || {
            let settings: Vec<String> = self
                .settings
                .iter()
                .map(|(name, value, origin)| format!("{name} = {} ({origin:?})", value.text()))
                .collect();
            settings.join(", ")
        });
        self.stop_message();
        let report = match measure::measure(signal, source, time, language, &self.stop, &self.log) {
            Ok(report) => report,
            Err(error) => {
                self.log.error("measure-error", &error);
                console::message(&error);
                return Exit::Internal;
            }
        };
        self.log.info(
            "measure-end",
            &format!("measured {} s", report.time.measured_s),
        );
        if report.time.measured_s == 0.0 {
            console::message(language.pick("Nothing was measured.", "Nada foi medido."));
            return Exit::NotMeasured;
        }
        console::result(&measure::describe(&report, language));

        let name = format!("{}-measure.json", time::file_name());
        let path = self.folders.reports().join(name);
        let written = report
            .to_json()
            .map_err(std::io::Error::other)
            .and_then(|json| self.folders.write_complete(&path, json.as_bytes()));
        let path = path.display();
        match written {
            Ok(()) => {
                self.log.info("report", &path.to_string());
                console::message(
                    &language.pick(format!("Report: {path}"), format!("Relatório: {path}")),
                );
                Exit::Success
            }
            Err(error) => {
                self.log.error("report-error", &format!("{path}: {error}"));
                console::message(&language.pick(
                    format!("overseer cannot write the report {path}: {error}"),
                    format!("O overseer não consegue gravar o relatório {path}: {error}"),
                ));
                Exit::Internal
            }
        }
    }

    /// Waits until the user stops overseer. No source operates.
    fn wait(&mut self) -> Exit {
        console::message(self.language.pick(
            "overseer operates, and no source is active. This version does not have the web page yet.",
            "O overseer está em operação, e nenhuma fonte está ativa. Esta versão ainda não tem a página web.",
        ));
        self.stop_message();
        let mut watcher = Watcher::new(&self.folders);
        while !self.stop.wait(CONFIG_INTERVAL) {
            match watcher.check() {
                None => {}
                Some(Change::Settings(settings)) => self.change_settings(settings),
                Some(Change::Error(error)) => {
                    self.log
                        .error("config-error", &error.describe(Language::English));
                    console::message(&error.describe(self.language));
                    console::message(self.language.pick(
                        "overseer continues with the last correct configuration.",
                        "O overseer continua com a última configuração correta.",
                    ));
                }
                Some(Change::Removed) => {
                    self.log.warning("config-removed", "the file is not there");
                    console::message(&self.language.pick(
                        format!("{CONFIG_FILE} is not there any more. overseer continues with the last configuration."),
                        format!("{CONFIG_FILE} não está mais no lugar. O overseer continua com a última configuração."),
                    ));
                }
            }
        }
        Exit::Success
    }

    fn change_settings(&mut self, mut settings: Settings) {
        apply_options(&mut settings, &self.invocation);
        let changes: Vec<String> = self
            .settings
            .iter()
            .zip(settings.iter())
            .filter(|(old, new)| old.1 != new.1)
            .map(|(_, (name, value, _))| format!("{name} = {}", value.text()))
            .collect();
        let size = settings.debug_size();
        match (self.log.debug_mode(), settings.debug()) {
            (false, true) => start_debug(&self.folders, &self.log, size),
            (true, false) => self.log.stop_debug(),
            (true, true) => self.log.set_debug_size(size),
            (false, false) => {}
        }
        self.language = settings.language();
        self.settings = settings;
        let changes = if changes.is_empty() {
            self.language
                .pick("no value is different", "nenhum valor é diferente")
                .to_owned()
        } else {
            changes.join(", ")
        };
        self.log.info("config-change", &changes);
        console::message(&self.language.pick(
            format!("overseer read the configuration file again: {changes}"),
            format!("O overseer leu o arquivo de configuração de novo: {changes}"),
        ));
    }

    fn stop_message(&self) {
        let text = if self.listener.has_keys() {
            self.language
                .pick("Press q to stop.", "Tecle q para parar.")
        } else {
            self.language
                .pick("Press Ctrl+C to stop.", "Tecle Ctrl+C para parar.")
        };
        console::message(text);
    }
}

/// The limit before overseer knows the configuration file, in bytes.
const DEBUG_SIZE_WITHOUT_FILE: u64 = 1_000_000_000;

fn start_debug(folders: &Folders, log: &Log, max_size: u64) {
    log.start_debug(DebugStart {
        folder: folders.debug(),
        max_size,
        system: system::describe(),
        config: std::fs::read(folders.config()).unwrap_or_default(),
    });
    log.info("debug-start", "debug mode is on");
}
