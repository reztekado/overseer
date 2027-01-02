// SPDX-License-Identifier: AGPL-3.0-only

//! The configuration file: one text file next to the program.

pub mod definition;
mod problem;
mod read;
mod watch;
mod write;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use definition::{SETTINGS, Value};
use problem::Problem;
pub use watch::{Change, Watcher};

use crate::folders::{CONFIG_FILE, Folders};
use crate::language::Language;

/// The number of old versions that overseer keeps.
const BACKUPS: usize = 10;

/// Where a value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The setting is not in the file.
    Default,
    /// The line in the file.
    File(usize),
    CommandLine,
}

/// The values of all settings, in the sequence of [`SETTINGS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings(Vec<(Value, Origin)>);

/// Why overseer cannot use the configuration file.
#[derive(Debug)]
pub enum ConfigError {
    Read(io::Error),
    Write(io::Error),
    /// The file is not UTF-8 text.
    Encoding,
    /// The file is not there, but this one is.
    SimilarName(PathBuf),
    /// The file is not there, but it was there before.
    Lost {
        backup: PathBuf,
    },
    /// `debug = { ... }`, which has no place for new settings with comments.
    NoPlace,
    Problems(Vec<Problem>),
}

impl Settings {
    fn from_file(values: read::Values) -> Self {
        let values = values.into_iter().zip(SETTINGS);
        Self(
            values
                .map(|(value, setting)| match value {
                    Some((value, line)) => (value, Origin::File(line)),
                    None => (setting.default, Origin::Default),
                })
                .collect(),
        )
    }

    /// The settings that are not in the file.
    pub fn missing(&self) -> Vec<usize> {
        let values = self.0.iter().enumerate();
        values
            .filter(|(_, (_, origin))| *origin == Origin::Default)
            .map(|(index, _)| index)
            .collect()
    }

    /// Each setting with its name, value and origin.
    pub fn iter(&self) -> impl Iterator<Item = (String, Value, Origin)> {
        let values = SETTINGS.iter().zip(&self.0);
        values.map(|(setting, (value, origin))| (setting.full_name(), *value, *origin))
    }

    /// Uses a value from the command line.
    pub fn set(&mut self, part: &str, name: &str, value: Value) {
        self.0[index(part, name)] = (value, Origin::CommandLine);
    }

    pub fn language(&self) -> Language {
        match self.value("", "language") {
            Value::Choice(code) => Language::from_code(code).unwrap_or_default(),
            _ => Language::default(),
        }
    }

    /// The time of a measurement, in seconds.
    pub fn measure_time(&self) -> u64 {
        self.whole("measure", "time_s")
    }

    pub fn debug(&self) -> bool {
        self.value("debug", "enabled") == Value::Switch(true)
    }

    /// The maximum size of the debug files, in bytes.
    pub fn debug_size(&self) -> u64 {
        self.whole("debug", "max_size_mb") * 1_000_000
    }

    fn whole(&self, part: &str, name: &str) -> u64 {
        match self.value(part, name) {
            Value::Whole(number) => number.unsigned_abs(),
            _ => unreachable!("the reader checks the kind of {part}.{name}"),
        }
    }

    fn value(&self, part: &str, name: &str) -> Value {
        self.0[index(part, name)].0
    }
}

fn index(part: &str, name: &str) -> usize {
    definition::find(part, name).expect("the code uses only settings from the list")
}

/// Reads the file. `None` if it is the first start, and there is no file.
pub fn load(folders: &Folders) -> Result<Option<Settings>, ConfigError> {
    match fs::read(folders.config()) {
        Ok(bytes) => parse(&bytes).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(similar) = similar_name(folders.program()).map_err(ConfigError::Read)? {
                return Err(ConfigError::SimilarName(similar));
            }
            match backups(folders).map_err(ConfigError::Read)?.pop() {
                Some(backup) => Err(ConfigError::Lost { backup }),
                None => Ok(None),
            }
        }
        Err(error) => Err(ConfigError::Read(error)),
    }
}

/// Keeps a copy of a correct file, if its content is new. Thus the newest copy
/// also has the changes of the user.
pub fn keep_copy(folders: &Folders) -> io::Result<()> {
    let content = fs::read(folders.config())?;
    if let Some(newest) = backups(folders)?.pop()
        && fs::read(newest)? == content
    {
        return Ok(());
    }
    backup(folders, &content)
}

/// Makes the file with the default values, and then reads it. It never
/// replaces a file.
pub fn create(folders: &Folders, language: Language) -> Result<Settings, ConfigError> {
    let text = write::new_file(language);
    // First the copy: if the user loses the file later, overseer knows that it
    // was there.
    backup(folders, text.as_bytes()).map_err(ConfigError::Write)?;
    folders
        .write_complete(&folders.config(), text.as_bytes())
        .map_err(ConfigError::Write)?;
    parse(text.as_bytes())
}

/// Adds the settings that are not in the file. Gives their names.
pub fn update(folders: &Folders, language: Language) -> Result<Vec<String>, ConfigError> {
    let bytes = fs::read(folders.config()).map_err(ConfigError::Read)?;
    let before = parse(&bytes)?;
    let missing = before.missing();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let text = read::decode(&bytes).ok_or(ConfigError::Encoding)?;
    if !write::has_usual_parts(text) {
        return Err(ConfigError::NoPlace);
    }
    let new = write::add_settings(text, &missing, language)
        .map_err(|error| ConfigError::Write(io::Error::other(error.to_string())))?;
    // The new text must be correct, and must not change a value.
    let after = parse(new.as_bytes())?;
    let same = before.iter().zip(after.iter()).all(|(a, b)| a.1 == b.1);
    if !same || !after.missing().is_empty() {
        return Err(ConfigError::Write(io::Error::other(
            "the new file is not correct",
        )));
    }
    backup(folders, &bytes).map_err(ConfigError::Write)?;
    folders
        .write_complete(&folders.config(), new.as_bytes())
        .map_err(ConfigError::Write)?;
    Ok(missing
        .iter()
        .map(|index| SETTINGS[*index].full_name())
        .collect())
}

fn parse(bytes: &[u8]) -> Result<Settings, ConfigError> {
    let text = read::decode(bytes).ok_or(ConfigError::Encoding)?;
    read::read(text)
        .map(Settings::from_file)
        .map_err(ConfigError::Problems)
}

/// Finds a file such as `overseer-config.txt.txt`. Notepad adds `.txt` to a name
/// if it is not there, and Windows does not show it.
fn similar_name(folder: &Path) -> io::Result<Option<PathBuf>> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("overseer-config") {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// The copies of the file, from old to new.
fn backups(folders: &Folders) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(folders.config_backup()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut paths = entries
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "txt"));
    // The names start with the time, so this is the correct sequence.
    paths.sort();
    Ok(paths)
}

/// Keeps a copy of the file, and removes the oldest copies.
fn backup(folders: &Folders, content: &[u8]) -> io::Result<()> {
    fs::create_dir_all(folders.config_backup())?;
    let name = format!("{}-{CONFIG_FILE}", crate::time::file_name());
    fs::write(folders.config_backup().join(name), content)?;
    let mut paths = backups(folders)?;
    for path in paths.drain(..paths.len().saturating_sub(BACKUPS)) {
        fs::remove_file(path)?;
    }
    Ok(())
}

impl ConfigError {
    /// The message for the user.
    pub fn describe(&self, language: Language) -> String {
        match self {
            Self::Read(error) => language.pick(
                format!("overseer cannot read {CONFIG_FILE}: {error}"),
                format!("O overseer não consegue ler {CONFIG_FILE}: {error}"),
            ),
            Self::Write(error) => language.pick(
                format!("overseer cannot write {CONFIG_FILE}: {error}"),
                format!("O overseer não consegue gravar {CONFIG_FILE}: {error}"),
            ),
            Self::Encoding => language.pick(
                format!(
                    "{CONFIG_FILE} is not UTF-8 text.\nIn Notepad, use \"Save as\" and select the encoding UTF-8."
                ),
                format!(
                    "{CONFIG_FILE} não é um texto em UTF-8.\nNo Bloco de Notas, use \"Salvar como\" e selecione a codificação UTF-8."
                ),
            ),
            Self::SimilarName(path) => {
                let path = path.display();
                language.pick(
                    format!(
                        "overseer found {path}, but the name must be {CONFIG_FILE}.\nCorrect the name of the file. Windows can hide the last part of a name."
                    ),
                    format!(
                        "O overseer achou {path}, mas o nome deve ser {CONFIG_FILE}.\nCorrija o nome do arquivo. O Windows pode ocultar o fim de um nome."
                    ),
                )
            }
            Self::Lost { backup } => {
                let backup = backup.display();
                language.pick(
                    format!(
                        "{CONFIG_FILE} is not there any more. The newest copy is:\n  {backup}\nCopy it next to the program file with the name {CONFIG_FILE}.\nTo start with the default values, delete the folder of the copies."
                    ),
                    format!(
                        "{CONFIG_FILE} não está mais no lugar. A cópia mais nova é:\n  {backup}\nCopie-a para o lado do programa com o nome {CONFIG_FILE}.\nPara começar com os valores padrão, apague a pasta das cópias."
                    ),
                )
            }
            Self::NoPlace => language.pick(
                format!(
                    "overseer cannot add settings to {CONFIG_FILE}, because a part is on one line.\nWrite each part as [name], with one setting on each line."
                ),
                format!(
                    "O overseer não consegue adicionar configurações a {CONFIG_FILE}, porque uma parte está em uma só linha.\nEscreva cada parte como [nome], com uma configuração por linha."
                ),
            ),
            Self::Problems(problems) => problems
                .iter()
                .map(|problem| problem.describe(CONFIG_FILE, language))
                .collect::<Vec<_>>()
                .join("\n\n"),
        }
    }
}
