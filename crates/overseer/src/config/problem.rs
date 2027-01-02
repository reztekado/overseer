// SPDX-License-Identifier: AGPL-3.0-only

//! The errors in the configuration file, with the correct form.

use crate::language::Language;

/// One error in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The line in the file. The first line is 1.
    pub line: usize,
    /// The text of this line.
    pub text: String,
    pub fault: Fault,
    /// The line in its correct form, if overseer knows it.
    pub correct: Option<String>,
}

/// What is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    DecimalComma,
    NoQuotes,
    WrongQuotes,
    /// A backslash between double quotes is the start of a special character.
    Backslash,
    /// `True` and not `true`.
    Capital,
    NoEquals,
    NoValue,
    NoBracket,
    QuoteNotClosed,
    Duplicate,
    UnknownPart(String),
    UnknownName(String),
    /// The setting is for this part, or for the start of the file.
    WrongPart {
        name: String,
        part: &'static str,
    },
    /// The setting does not permit this value.
    Value {
        name: String,
        permitted: crate::config::definition::Kind,
    },
    /// A different error, with the English text of the TOML library.
    Syntax(String),
}

impl Problem {
    /// The full message, with the line and the correct form.
    pub fn describe(&self, file: &str, language: Language) -> String {
        let fault = self.fault.describe(language);
        let mut text = language.pick(
            format!("{file}, line {}: {fault}", self.line),
            format!("{file}, linha {}: {fault}", self.line),
        );
        text.push_str(&format!("\n  {}", self.text.trim()));
        if let Some(correct) = &self.correct {
            let write = language.pick("Write, for example:", "Escreva, por exemplo:");
            text.push_str(&format!("\n{write}\n  {correct}"));
        }
        text
    }
}

impl Fault {
    fn describe(&self, language: Language) -> String {
        match self {
            Self::DecimalComma => language
                .pick(
                    "the decimal sign must be a point.",
                    "o separador decimal deve ser um ponto.",
                )
                .into(),
            Self::NoQuotes => language
                .pick(
                    "a text must be between single quotes.",
                    "um texto deve ficar entre aspas simples.",
                )
                .into(),
            Self::WrongQuotes => language
                .pick(
                    "these quotes are not correct. Use single quotes.",
                    "estas aspas não são corretas. Use aspas simples.",
                )
                .into(),
            Self::Backslash => language
                .pick(
                    "a text with \\ must be between single quotes, not double quotes.",
                    "um texto com \\ deve ficar entre aspas simples, não duplas.",
                )
                .into(),
            Self::Capital => language
                .pick(
                    "write true and false in small letters.",
                    "escreva true e false em letras minúsculas.",
                )
                .into(),
            Self::NoEquals => language
                .pick(
                    "there must be an equals sign between the name and the value.",
                    "deve haver um sinal de igual entre o nome e o valor.",
                )
                .into(),
            Self::NoValue => language
                .pick("the value is missing.", "falta o valor.")
                .into(),
            Self::NoBracket => language
                .pick(
                    "the name of a part must be between [ and ].",
                    "o nome de uma parte deve ficar entre [ e ].",
                )
                .into(),
            Self::QuoteNotClosed => language
                .pick(
                    "the quote at the end of the text is missing or wrong.",
                    "falta a aspa no fim do texto, ou ela está errada.",
                )
                .into(),
            Self::Duplicate => language
                .pick(
                    "this name is in the file two times. Remove one of them.",
                    "este nome aparece duas vezes no arquivo. Remova um deles.",
                )
                .into(),
            Self::UnknownPart(name) => language.pick(
                format!("there is no part with the name {name}."),
                format!("não há uma parte com o nome {name}."),
            ),
            Self::UnknownName(name) => language.pick(
                format!("there is no setting with the name {name}."),
                format!("não há uma configuração com o nome {name}."),
            ),
            Self::WrongPart { name, part: "" } => language.pick(
                format!("{name} must be at the start of the file, before the first part."),
                format!("{name} deve ficar no início do arquivo, antes da primeira parte."),
            ),
            Self::WrongPart { name, part } => language.pick(
                format!("{name} must be in the part [{part}]."),
                format!("{name} deve ficar na parte [{part}]."),
            ),
            Self::Value { name, permitted } => {
                let permitted = permitted.describe(language);
                language.pick(
                    format!("the value of {name} is not permitted. Permitted: {permitted}."),
                    format!("o valor de {name} não é permitido. Permitido: {permitted}."),
                )
            }
            Self::Syntax(message) => language.pick(
                format!("the form of this line is not correct ({message})."),
                format!("a forma desta linha não é correta ({message})."),
            ),
        }
    }
}
