// SPDX-License-Identifier: AGPL-3.0-only

//! The command line.

use std::ffi::OsString;
use std::time::Duration;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Arg, ArgAction, ArgMatches, Command, value_parser};

use crate::language::Language;

/// The longest measurement: 31 days.
const MAX_TIME: u64 = 31 * 86_400;

/// What the user asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    pub task: Task,
    /// `--language`
    pub language: Option<Language>,
    /// `--debug`
    pub debug: bool,
}

/// The command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// No command: overseer starts and waits.
    Wait,
    Measure {
        source: String,
        time: Option<Duration>,
    },
    ConfigCheck,
    ConfigShow,
    ConfigPath,
    ConfigUpdate,
}

/// The program must only show a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    /// The user asked for the help or the version.
    Help(String),
    Error(String),
}

/// Reads the command line. The first argument is the program.
pub fn parse(args: &[OsString], language: Language) -> Result<Invocation, Text> {
    let matches = match command(language).try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(error) => {
            return Err(match error.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => Text::Help(error.to_string()),
                // `overseer config` needs one more word.
                ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
                    Text::Error(error.to_string())
                }
                _ => Text::Error(explain(&error, language)),
            });
        }
    };
    let task = match matches.subcommand() {
        None => Task::Wait,
        Some(("measure", measure)) => measure_task(measure, language)?,
        Some(("config", config)) => match config.subcommand_name() {
            Some("show") => Task::ConfigShow,
            Some("path") => Task::ConfigPath,
            Some("update") => Task::ConfigUpdate,
            _ => Task::ConfigCheck,
        },
        Some((name, _)) => unreachable!("the command {name} has no task"),
    };
    Ok(Invocation {
        task,
        language: matches
            .get_one::<String>("language")
            .and_then(|code| Language::from_code(code)),
        debug: matches.get_flag("debug"),
    })
}

/// Finds `--language` before the full command line is known, so that the help
/// and the errors also use it.
pub fn find_language(args: &[OsString]) -> Option<Language> {
    let mut args = args.iter().filter_map(|arg| arg.to_str());
    while let Some(arg) = args.next() {
        if arg == "--language" {
            return Language::from_code(args.next()?);
        }
        if let Some(code) = arg.strip_prefix("--language=") {
            return Language::from_code(code);
        }
    }
    None
}

fn measure_task(matches: &ArgMatches, language: Language) -> Result<Task, Text> {
    let source = matches
        .get_one::<String>("source")
        .expect("clap makes sure that the source is there")
        .clone();
    let time = matches
        .get_one::<String>("time")
        .map(|text| {
            time(text).ok_or_else(|| {
                Text::Error(language.pick(
                    format!(
                        "The time {text} is not correct. Use seconds, minutes or hours, for example 30s, 10m or 2h. The maximum is 744h."
                    ),
                    format!(
                        "O tempo {text} não é correto. Use segundos, minutos ou horas, por exemplo 30s, 10m ou 2h. O máximo é 744h."
                    ),
                ))
            })
        })
        .transpose()?;
    Ok(Task::Measure { source, time })
}

/// Reads a time such as `30s`, `10m` or `2h`.
fn time(text: &str) -> Option<Duration> {
    let unit = text.chars().last()?;
    let factor = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return None,
    };
    let number = &text[..text.len() - 1];
    if !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let seconds = number.parse::<u64>().ok()?.checked_mul(factor)?;
    (1..=MAX_TIME)
        .contains(&seconds)
        .then(|| Duration::from_secs(seconds))
}

fn command(language: Language) -> Command {
    let pick = |english: &'static str, portuguese: &'static str| language.pick(english, portuguese);
    let template = pick(
        "{about}\n\nUsage: {usage}\n\n{all-args}{after-help}",
        "{about}\n\nUso: {usage}\n\n{all-args}{after-help}",
    );
    let options = pick("Options", "Opções");
    let arguments = pick("Arguments", "Argumentos");
    let commands = pick("Commands", "Comandos");
    // The same options for the program and for each command.
    let help = || {
        Arg::new("help")
            .long("help")
            .short('h')
            .action(ArgAction::Help)
            .help(pick("Show this help", "Mostrar esta ajuda"))
            .help_heading(options)
    };
    let base = |name: &'static str, usage: &'static str, about: &'static str| {
        Command::new(name)
            .about(about)
            .override_usage(usage)
            .help_template(template)
            .subcommand_help_heading(commands)
            .disable_help_flag(true)
            .disable_help_subcommand(true)
            .arg(help())
    };

    let measure = base(
        "measure",
        pick(
            "overseer measure [options] <source>",
            "overseer measure [opções] <fonte>",
        ),
        pick(
            "Measure one source and write a report",
            "Medir uma fonte e gravar um relatório",
        ),
    )
    .arg(
        Arg::new("source")
            .required(true)
            .value_name(pick("source", "fonte"))
            .help(pick(
                "The source. This version has only test signals: sim:tone, sim:noise, sim:silence",
                "A fonte. Esta versão só tem sinais de teste: sim:tone, sim:noise, sim:silence",
            ))
            .help_heading(arguments),
    )
    .arg(
        Arg::new("time")
            .long("time")
            .value_name(pick("time", "tempo"))
            .help(pick(
                "The time of the measurement, for example 30s, 10m or 2h",
                "O tempo da medição, por exemplo 30s, 10m ou 2h",
            ))
            .help_heading(options),
    );

    let config = base(
        "config",
        pick("overseer config <command>", "overseer config <comando>"),
        pick(
            "Check, show or update the configuration file",
            "Verificar, mostrar ou atualizar o arquivo de configuração",
        ),
    )
    .subcommand_required(true)
    .arg_required_else_help(true)
    .subcommand(base(
        "check",
        "overseer config check",
        pick("Look for errors in the file", "Procurar erros no arquivo"),
    ))
    .subcommand(base(
        "show",
        "overseer config show",
        pick(
            "Show each setting and its origin",
            "Mostrar cada configuração e sua origem",
        ),
    ))
    .subcommand(base(
        "path",
        "overseer config path",
        pick("Show where the files are", "Mostrar onde estão os arquivos"),
    ))
    .subcommand(base(
        "update",
        "overseer config update",
        pick(
            "Add the settings that are not in the file",
            "Adicionar as configurações que não estão no arquivo",
        ),
    ));

    base(
        "overseer",
        pick(
            "overseer [options] [command]",
            "overseer [opções] [comando]",
        ),
        pick(
            "overseer measures and analyzes FM stations and internet audio streams",
            "O overseer mede e analisa estações FM e streams de áudio na internet",
        ),
    )
    .version(env!("CARGO_PKG_VERSION"))
    .disable_version_flag(true)
    .arg(
        Arg::new("version")
            .long("version")
            .short('V')
            .action(ArgAction::Version)
            .help(pick("Show the version", "Mostrar a versão"))
            .help_heading(options),
    )
    .arg(
        Arg::new("language")
            .long("language")
            .global(true)
            .value_name("en|pt")
            .value_parser(clap::builder::PossibleValuesParser::new(Language::CODES))
            .hide_possible_values(true)
            .help(pick(
                "English or Portuguese, for this start",
                "Inglês ou português, para esta execução",
            ))
            .help_heading(options),
    )
    .arg(
        Arg::new("debug")
            .long("debug")
            .global(true)
            .action(ArgAction::SetTrue)
            .value_parser(value_parser!(bool))
            .help(pick(
                "Write more logs and files, to find a fault",
                "Gravar mais logs e arquivos, para achar uma falha",
            ))
            .help_heading(options),
    )
    .subcommand(measure)
    .subcommand(config)
    .after_help(pick(
        "With no command, overseer starts and waits. Press q to stop it.",
        "Sem um comando, o overseer inicia e aguarda. Tecle q para parar.",
    ))
}

/// The message for an error in the command line.
fn explain(error: &clap::Error, language: Language) -> String {
    let context = |kind| match error.get(kind) {
        Some(ContextValue::String(text)) => text.clone(),
        Some(ContextValue::Strings(texts)) => texts.join(" "),
        _ => String::new(),
    };
    let arg = context(ContextKind::InvalidArg);
    let text = match error.kind() {
        ErrorKind::UnknownArgument => language.pick(
            format!("overseer does not know {arg}."),
            format!("O overseer não conhece {arg}."),
        ),
        ErrorKind::InvalidSubcommand => {
            let name = context(ContextKind::InvalidSubcommand);
            language.pick(
                format!("There is no command {name}."),
                format!("Não há um comando {name}."),
            )
        }
        ErrorKind::InvalidValue => {
            let value = context(ContextKind::InvalidValue);
            if value.is_empty() {
                language.pick(
                    format!("The value of {arg} is missing."),
                    format!("Falta o valor de {arg}."),
                )
            } else {
                language.pick(
                    format!("The value {value} is not correct for {arg}."),
                    format!("O valor {value} não é correto para {arg}."),
                )
            }
        }
        ErrorKind::MissingRequiredArgument => language.pick(
            format!("This is missing: {arg}."),
            format!("Falta isto: {arg}."),
        ),
        ErrorKind::ArgumentConflict => language.pick(
            format!("{arg} is there two times."),
            format!("{arg} aparece duas vezes."),
        ),
        // The other errors are rare. They have the English text of clap.
        _ => error.to_string().trim().to_owned(),
    };
    let help = language.pick(
        "For the help, use: overseer --help",
        "Para a ajuda, use: overseer --help --language pt",
    );
    format!("{text}\n{help}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<OsString> {
        std::iter::once("overseer")
            .chain(line.split_whitespace())
            .map(OsString::from)
            .collect()
    }

    fn task(line: &str) -> Task {
        parse(&args(line), Language::English).unwrap().task
    }

    fn error(line: &str) -> String {
        match parse(&args(line), Language::English) {
            Err(Text::Error(text)) => text,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn the_definition_is_correct() {
        command(Language::English).debug_assert();
        command(Language::Portuguese).debug_assert();
    }

    #[test]
    fn reads_the_commands() {
        assert_eq!(task(""), Task::Wait);
        assert_eq!(task("config check"), Task::ConfigCheck);
        assert_eq!(task("config update"), Task::ConfigUpdate);
        assert_eq!(
            task("measure sim:tone --time 10m"),
            Task::Measure {
                source: "sim:tone".into(),
                time: Some(Duration::from_secs(600))
            }
        );
    }

    #[test]
    fn the_options_can_be_after_the_command() {
        let invocation = parse(
            &args("measure sim:tone --debug --language pt"),
            Language::English,
        )
        .unwrap();
        assert!(invocation.debug);
        assert_eq!(invocation.language, Some(Language::Portuguese));
    }

    #[test]
    fn reads_a_time_with_its_unit() {
        assert_eq!(time("30s"), Some(Duration::from_secs(30)));
        assert_eq!(time("2h"), Some(Duration::from_secs(7200)));
        for wrong in [
            "",
            "s",
            "0s",
            "-5s",
            "5",
            "1.5m",
            "5 m",
            "745h",
            "99999999999999999999h",
            "5é",
        ] {
            assert_eq!(time(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn explains_the_errors() {
        for (line, text) in [
            ("--fast", "overseer does not know --fast."),
            ("mesure", "There is no command mesure."),
            ("measure", "This is missing: <source>."),
            (
                "--language fr",
                "The value fr is not correct for --language <en|pt>.",
            ),
            ("--language", "The value of --language <en|pt> is missing."),
            ("measure a --time 5", "The time 5 is not correct."),
        ] {
            assert!(error(line).starts_with(text), "{line}: {}", error(line));
        }
    }

    #[test]
    fn finds_the_language_for_the_help() {
        assert_eq!(
            find_language(&args("--help --language pt")),
            Some(Language::Portuguese)
        );
        assert_eq!(
            find_language(&args("--language=pt --help")),
            Some(Language::Portuguese)
        );
        assert_eq!(find_language(&args("--language")), None);
        let Err(Text::Help(help)) = parse(&args("--help"), Language::Portuguese) else {
            panic!("no help");
        };
        for word in ["Uso:", "Comandos:", "Opções:", "measure"] {
            assert!(help.contains(word), "{help}");
        }
        assert!(!help.contains("Options"), "{help}");
    }
}
