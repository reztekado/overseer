// SPDX-License-Identifier: AGPL-3.0-only

//! The list of all settings.
//!
//! The reader, the writer and the comments in the file all use this list. To
//! add a setting, add it here, and add a function to [`super::Settings`].

use crate::language::Language;

/// The values that a setting permits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `true` or `false`.
    Switch,
    /// A whole number.
    Whole { min: i64, max: i64 },
    /// One of these texts.
    Choice(&'static [&'static str]),
}

/// The value of a setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Switch(bool),
    Whole(i64),
    Choice(&'static str),
}

/// One setting.
#[derive(Debug)]
pub struct Setting {
    /// The part of the file, or an empty text for the start of the file.
    pub part: &'static str,
    /// The name, with its unit.
    pub name: &'static str,
    pub kind: Kind,
    pub default: Value,
    /// The task of the setting, in English and in Portuguese.
    comment: [&'static str; 2],
    /// When a change has an effect.
    effect: Effect,
}

#[derive(Clone, Copy, Debug)]
enum Effect {
    /// In a few seconds.
    Immediate,
    /// At the next measurement.
    NextMeasurement,
}

/// The parts of the file, in their sequence. The settings at the start of the
/// file come before them.
pub const PARTS: &[&str] = &["", "measure", "debug"];

/// All settings. Those of one part are one after the other.
pub const SETTINGS: &[Setting] = &[
    Setting {
        part: "",
        name: "language",
        kind: Kind::Choice(Language::CODES),
        default: Value::Choice("en"),
        comment: [
            "Language of the messages: 'en' is English, 'pt' is Portuguese.",
            "Idioma das mensagens: 'en' é inglês, 'pt' é português.",
        ],
        effect: Effect::Immediate,
    },
    Setting {
        part: "measure",
        name: "time_s",
        kind: Kind::Whole {
            min: 1,
            max: 2_678_400,
        },
        default: Value::Whole(600),
        comment: [
            "Time of a measurement, in seconds, if the command has no --time.",
            "Tempo de uma medição, em segundos, se o comando não tem --time.",
        ],
        effect: Effect::NextMeasurement,
    },
    Setting {
        part: "debug",
        name: "enabled",
        kind: Kind::Switch,
        default: Value::Switch(false),
        comment: [
            "Debug mode: writes more logs and files, to find a fault.",
            "Modo de depuração: grava mais logs e arquivos, para achar uma falha.",
        ],
        effect: Effect::Immediate,
    },
    Setting {
        part: "debug",
        name: "max_size_mb",
        kind: Kind::Whole {
            min: 100,
            max: 100_000,
        },
        default: Value::Whole(1000),
        comment: [
            "Maximum size of all debug files together, in MB.",
            "Tamanho máximo de todos os arquivos de depuração juntos, em MB.",
        ],
        effect: Effect::Immediate,
    },
];

impl Kind {
    /// The permitted values, as a text.
    pub fn describe(self, language: Language) -> String {
        match self {
            Self::Switch => language.pick("true or false", "true ou false").to_owned(),
            Self::Whole { min, max } => language.pick(
                format!("Whole number, {min} to {max}"),
                format!("Número inteiro, de {min} a {max}"),
            ),
            Self::Choice(choices) => choices
                .iter()
                .map(|choice| format!("'{choice}'"))
                .collect::<Vec<_>>()
                .join(language.pick(" or ", " ou ")),
        }
    }
}

impl Value {
    /// The value as it is in the file.
    pub fn text(self) -> String {
        match self {
            Self::Switch(value) => value.to_string(),
            Self::Whole(value) => value.to_string(),
            Self::Choice(value) => format!("'{value}'"),
        }
    }
}

impl Setting {
    /// The name with its part, for example `debug.enabled`.
    pub fn full_name(&self) -> String {
        if self.part.is_empty() {
            self.name.to_owned()
        } else {
            format!("{}.{}", self.part, self.name)
        }
    }

    /// The comment for the file. Each line starts with `#`.
    pub fn comment(&self, language: Language) -> String {
        let [english, portuguese] = self.comment;
        let task = language.pick(english, portuguese);
        let permitted = self.kind.describe(language);
        let default = self.default.text();
        let default = language.pick(
            format!("Default: {default}"),
            format!("Valor padrão: {default}"),
        );
        let effect = match self.effect {
            Effect::Immediate => language.pick(
                "A change has an effect in a few seconds.",
                "Uma mudança tem efeito em poucos segundos.",
            ),
            Effect::NextMeasurement => language.pick(
                "A change has an effect at the next measurement.",
                "Uma mudança tem efeito na próxima medição.",
            ),
        };
        format!("# {task}\n# {permitted}. {default}\n# {effect}\n")
    }
}

/// Finds a setting.
pub fn find(part: &str, name: &str) -> Option<usize> {
    SETTINGS
        .iter()
        .position(|setting| setting.part == part && setting.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_correct() {
        for (index, setting) in SETTINGS.iter().enumerate() {
            let name = setting.full_name();
            assert_eq!(find(setting.part, setting.name), Some(index), "{name}");
            assert!(PARTS.contains(&setting.part), "{name}");
            match (setting.kind, setting.default) {
                (Kind::Switch, Value::Switch(_)) => {}
                (Kind::Whole { min, max }, Value::Whole(value)) => {
                    assert!((min..=max).contains(&value), "{name}");
                }
                (Kind::Choice(choices), Value::Choice(value)) => {
                    assert!(choices.contains(&value), "{name}");
                }
                _ => panic!("the default value of {name} has a different kind"),
            }
        }
    }
}
