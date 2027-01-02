// SPDX-License-Identifier: AGPL-3.0-only

//! Writes the configuration file. It keeps the comments, the sequence and the
//! line ends of the user.

use toml_edit::{DocumentMut, Item, Table, TomlError};

use super::definition::{PARTS, SETTINGS, Setting, Value};
use super::read::UTF8_MARK;
use crate::language::Language;

/// The line ends of a new file: Notepad and the other tools of each system
/// expect them.
const WINDOWS_LINES: bool = cfg!(windows);

/// The text of a new file, with the default values.
pub fn new_file(language: Language) -> String {
    let mut text = header(language).to_owned();
    for part in PARTS {
        text.push('\n');
        if !part.is_empty() {
            text.push_str(&format!("[{part}]\n"));
        }
        let settings = SETTINGS.iter().filter(|setting| setting.part == *part);
        for (index, setting) in settings.enumerate() {
            if index > 0 {
                text.push('\n');
            }
            let value = match setting.name {
                "language" => language.pick(Value::Choice("en"), Value::Choice("pt")),
                _ => setting.default,
            };
            text.push_str(&setting.comment(language));
            text.push_str(&format!("{} = {}\n", setting.name, value.text()));
        }
    }
    with_lines(&text, WINDOWS_LINES)
}

fn header(language: Language) -> &'static str {
    language.pick(
        "\
# overseer configuration
#
# You can change this file with Notepad or a different text editor.
# - A line that starts with # is a comment. overseer ignores it.
# - Write text between single quotes: 'Radio One'
# - Write decimals with a point: -23.0
# - After you save the file, overseer reads it again in a few seconds.
# - Do not write passwords in this file.
",
        "\
# Configuração do overseer
#
# Você pode mudar este arquivo com o Bloco de Notas ou outro editor de texto.
# - Uma linha que começa com # é um comentário. O overseer a ignora.
# - Escreva textos entre aspas simples: 'Rádio Um'
# - Escreva decimais com ponto: -23.0
# - Depois que você salva o arquivo, o overseer o lê de novo em poucos segundos.
# - Não escreva senhas neste arquivo.
",
    )
}

/// Adds the settings that are not in the file, with their comments and default
/// values. `missing` contains their positions in [`SETTINGS`].
pub fn add_settings(
    text: &str,
    missing: &[usize],
    language: Language,
) -> Result<String, TomlError> {
    let marked = text.starts_with(UTF8_MARK);
    let windows = text.matches("\r\n").count() * 2 > text.matches('\n').count();
    let mut document: DocumentMut = text.parse()?;
    for index in missing {
        let setting = &SETTINGS[*index];
        let table = if setting.part.is_empty() {
            document.as_table_mut()
        } else {
            // The reader accepted the file, so a part is always a table.
            document
                .entry(setting.part)
                .or_insert_with(|| {
                    let mut table = Table::new();
                    table.decor_mut().set_prefix("\n");
                    Item::Table(table)
                })
                .as_table_mut()
                .expect("add_settings has only files with usual parts")
        };
        add(table, setting, language);
    }
    // The library writes Linux line ends, and removes the mark.
    let mut output = with_lines(&document.to_string(), windows);
    if marked {
        output.insert(0, UTF8_MARK);
    }
    Ok(output)
}

/// A part such as `debug = { enabled = true }` has no place for comments.
pub fn has_usual_parts(text: &str) -> bool {
    text.parse::<DocumentMut>().is_ok_and(|document| {
        PARTS[1..].iter().all(|part| {
            document
                .get(part)
                .is_none_or(|item| item.as_table().is_some_and(|table| !table.is_dotted()))
        })
    })
}

fn add(table: &mut Table, setting: &Setting, language: Language) {
    let value = match setting.default {
        Value::Switch(value) => toml_edit::value(value),
        Value::Whole(value) => toml_edit::value(value),
        Value::Choice(value) => toml_edit::value(value),
    };
    // An empty line before the comment, but not directly after the part name.
    let line = if table.is_empty() { "" } else { "\n" };
    let comment = format!("{line}{}", setting.comment(language));
    table.insert(setting.name, value);
    if let Some(mut key) = table.key_mut(setting.name) {
        key.leaf_decor_mut().set_prefix(comment);
    }
}

fn with_lines(text: &str, windows: bool) -> String {
    let text = text.replace("\r\n", "\n");
    if windows {
        text.replace('\n', "\r\n")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::super::definition::find;
    use super::super::read::read;
    use super::*;

    #[test]
    fn a_new_file_has_all_settings() {
        for language in [Language::English, Language::Portuguese] {
            let text = new_file(language);
            let values = read(&text).unwrap();
            for (setting, value) in SETTINGS.iter().zip(values) {
                let (value, _) = value.expect("the setting is in the file");
                if setting.name == "language" {
                    assert_eq!(
                        value,
                        language.pick(Value::Choice("en"), Value::Choice("pt"))
                    );
                } else {
                    assert_eq!(value, setting.default);
                }
            }
        }
    }

    #[test]
    fn new_settings_keep_the_text_of_the_user() {
        let user = "\u{feff}# My file\r\nlanguage = 'pt'   # mine\r\n\r\n# Look here\r\n[debug]\r\nenabled = true\r\n\r\n# The end\r\n";
        let missing = [
            find("measure", "time_s").unwrap(),
            find("debug", "max_size_mb").unwrap(),
        ];
        let text = add_settings(user, &missing, Language::English).unwrap();
        // Only new lines: each line of the user is there, in the same sequence.
        let mut lines = text.split_inclusive('\n');
        for line in user.split_inclusive('\n') {
            assert!(lines.any(|new| new == line), "{line:?} in\n{text}");
        }
        assert!(!text.replace("\r\n", "").contains('\n'), "{text:?}");
        let values = read(&text).unwrap();
        assert!(values.iter().all(Option::is_some), "{text}");
        for index in missing {
            assert_eq!(values[index].unwrap().0, SETTINGS[index].default);
        }
        // A second time changes nothing.
        assert_eq!(add_settings(&text, &[], Language::English).unwrap(), text);
    }

    #[test]
    fn a_new_setting_at_the_start_stays_before_the_parts() {
        let index = find("", "language").unwrap();
        let text = add_settings("[debug]\nenabled = true\n", &[index], Language::English).unwrap();
        assert!(read(&text).unwrap().iter().flatten().count() == 2, "{text}");
    }

    #[test]
    fn finds_parts_without_a_place_for_comments() {
        assert!(has_usual_parts("[debug]\nenabled = true"));
        assert!(!has_usual_parts("debug = { enabled = true }"));
        assert!(!has_usual_parts("debug.enabled = true"));
    }
}
