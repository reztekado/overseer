// SPDX-License-Identifier: AGPL-3.0-only

//! Reads the text of the configuration file, and finds its errors.
//!
//! overseer never uses a default value in place of a wrong one. An error in the
//! form of the file comes alone, because the text after it is not reliable. All
//! other errors come together.

use std::ops::Range;

use toml_edit::{Document, Item, Key};

use super::definition::{self, Kind, PARTS, SETTINGS, Value};
use super::problem::{Fault, Problem};

/// The mark that some editors write at the start of a UTF-8 file.
pub const UTF8_MARK: char = '\u{feff}';

/// The values that are in the file, in the sequence of [`SETTINGS`]. The number
/// is the line.
pub type Values = Vec<Option<(Value, usize)>>;

/// Changes the bytes of the file into text. `None` if the encoding is not UTF-8.
pub fn decode(bytes: &[u8]) -> Option<&str> {
    // UTF-16 text without other characters is also correct UTF-8, but it
    // contains zeros.
    std::str::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'))
}

/// Reads the values from the text of the file.
pub fn read(text: &str) -> Result<Values, Vec<Problem>> {
    let text = text.strip_prefix(UTF8_MARK).unwrap_or(text);
    let document = Document::parse(text).map_err(|error| {
        let (line, content) = line_at(text, error.span().map_or(0, |span| span.start));
        let (fault, correct) = diagnose(content, error.message());
        vec![Problem {
            line,
            text: content.to_owned(),
            fault,
            correct,
        }]
    })?;

    let mut reader = Reader {
        text,
        values: vec![None; SETTINGS.len()],
        problems: Vec::new(),
    };
    for (name, item) in document.iter() {
        let key = document.as_table().key(name);
        match item.as_table_like() {
            Some(table) if PARTS[1..].contains(&name) => {
                for (setting, item) in table.iter() {
                    reader.setting(name, setting, table.key(setting), item);
                }
            }
            Some(_) => reader.unknown_part(name, key, item),
            None => reader.setting("", name, key, item),
        }
    }
    if reader.problems.is_empty() {
        Ok(reader.values)
    } else {
        reader.problems.sort_by_key(|problem| problem.line);
        Err(reader.problems)
    }
}

struct Reader<'a> {
    text: &'a str,
    values: Values,
    problems: Vec<Problem>,
}

impl Reader<'_> {
    fn setting(&mut self, part: &str, name: &str, key: Option<&Key>, item: &Item) {
        let position = position(key, item);
        let Some(index) = definition::find(part, name) else {
            return self.unknown_name(name, position);
        };
        let setting = &SETTINGS[index];
        // Not at the key: a value can be on a later line than its table.
        let span = item.span().unwrap_or(position.clone());
        if self.text[span.clone()].starts_with('"') && self.text[span].contains('\\') {
            let correct = self.text_between_quotes(name, item);
            return self.problem(&position, Fault::Backslash, correct);
        }
        match value(setting.kind, item) {
            Some(value) => {
                let (line, _) = line_at(self.text, position.start);
                self.values[index] = Some((value, line));
            }
            None => {
                let fault = Fault::Value {
                    name: setting.full_name(),
                    permitted: setting.kind,
                };
                let correct = format!("{name} = {}", setting.default.text());
                self.problem(&position, fault, Some(correct));
            }
        }
    }

    /// The setting with its text between single quotes, as the user typed it.
    fn text_between_quotes(&self, name: &str, item: &Item) -> Option<String> {
        let typed = self.text.get(item.span()?)?;
        let inner = typed.strip_prefix('"')?.strip_suffix('"')?;
        (!inner.contains('\'')).then(|| format!("{name} = '{inner}'"))
    }

    fn unknown_name(&mut self, name: &str, position: Range<usize>) {
        // The correct name in the wrong part, or after the wrong part.
        if let Some(setting) = SETTINGS.iter().find(|setting| setting.name == name) {
            let fault = Fault::WrongPart {
                name: name.to_owned(),
                part: setting.part,
            };
            return self.problem(&position, fault, None);
        }
        let names = SETTINGS.iter().map(|setting| setting.name);
        let correct = nearest(name, names).map(|near| {
            let (_, line) = line_at(self.text, position.start);
            line.trim().replacen(name, near, 1)
        });
        self.problem(&position, Fault::UnknownName(name.to_owned()), correct);
    }

    fn unknown_part(&mut self, name: &str, key: Option<&Key>, item: &Item) {
        let position = position(key, item);
        let near = nearest(name, PARTS[1..].iter().copied());
        let correct = near.map(|near| format!("[{near}]"));
        self.problem(&position, Fault::UnknownPart(name.to_owned()), correct);
    }

    fn problem(&mut self, position: &Range<usize>, fault: Fault, correct: Option<String>) {
        let (line, text) = line_at(self.text, position.start);
        self.problems.push(Problem {
            line,
            text: text.to_owned(),
            fault,
            correct,
        });
    }
}

fn position(key: Option<&Key>, item: &Item) -> Range<usize> {
    key.and_then(Key::span)
        .or_else(|| item.span())
        .unwrap_or(0..0)
}

fn value(kind: Kind, item: &Item) -> Option<Value> {
    match kind {
        Kind::Switch => item.as_bool().map(Value::Switch),
        Kind::Whole { min, max } => item
            .as_integer()
            .filter(|number| (min..=max).contains(number))
            .map(Value::Whole),
        Kind::Choice(choices) => {
            let text = item.as_str()?;
            let choice = choices.iter().find(|choice| **choice == text)?;
            Some(Value::Choice(choice))
        }
    }
}

/// The number and the text of the line at this position.
fn line_at(text: &str, position: usize) -> (usize, &str) {
    let position = position.min(text.len());
    let start = text[..position].rfind('\n').map_or(0, |end| end + 1);
    let line = text[..start].matches('\n').count() + 1;
    let content = text[start..].lines().next().unwrap_or_default();
    (line, content)
}

/// Finds the usual errors of a person who changes the file in Notepad.
/// `message` is the text of the TOML library.
fn diagnose(line: &str, message: &str) -> (Fault, Option<String>) {
    let line = line.trim();
    if message.contains("duplicate key") {
        return (Fault::Duplicate, None);
    }
    if let Some(part) = line.strip_prefix('[') {
        let part = without_comment(part);
        let correct = (!part.contains(']')).then(|| format!("[{part}]"));
        return match correct {
            Some(_) => (Fault::NoBracket, correct),
            None => (Fault::Syntax(message.to_owned()), None),
        };
    }
    let Some((name, value)) = line.split_once('=') else {
        let parts = line.split_once([':', ' ', '\t']);
        let correct = parts.map(|(name, value)| format!("{} = {}", name.trim(), value.trim()));
        return (Fault::NoEquals, correct);
    };
    let name = name.trim();
    let value = without_comment(value);
    let correct = |value: &str| Some(format!("{name} = {value}"));
    let quoted = |text: &str| {
        let text = text.trim_matches(QUOTES);
        (!text.contains('\'')).then(|| format!("{name} = '{text}'"))
    };
    let small = value.to_ascii_lowercase();
    let first = value.chars().next();
    match first {
        None => (Fault::NoValue, None),
        Some('"') if value.contains('\\') => (Fault::Backslash, quoted(value)),
        Some('"' | '\'') => (Fault::QuoteNotClosed, quoted(value)),
        Some(first) if QUOTES.contains(&first) => (Fault::WrongQuotes, quoted(value)),
        _ if small == "true" || small == "false" => (Fault::Capital, correct(&small)),
        _ if decimal_comma(value) => (Fault::DecimalComma, correct(&value.replace(',', "."))),
        Some(first) if first.is_alphabetic() => (Fault::NoQuotes, quoted(value)),
        _ => (Fault::Syntax(message.to_owned()), None),
    }
}

/// All the signs that an editor can use as quotes.
const QUOTES: &[char] = &['"', '\'', '“', '”', '„', '‘', '’', '‚', '«', '»', '`', '´'];

fn without_comment(text: &str) -> &str {
    text.split('#').next().unwrap_or_default().trim()
}

fn decimal_comma(value: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    value
        .strip_prefix(['-', '+'])
        .unwrap_or(value)
        .split_once(',')
        .is_some_and(|(whole, decimals)| digits(whole) && digits(decimals))
}

/// The name that is almost the same, if there is one.
fn nearest<'a>(name: &str, names: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let small = name.to_lowercase();
    names
        .map(|candidate| (distance(&small, candidate), candidate))
        .filter(|(distance, candidate)| *distance <= 2 && *distance < candidate.len() / 2)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// The number of typing errors between two names: a character that is not there,
/// too many, wrong, or exchanged with the next one (optimal string alignment).
fn distance(first: &str, second: &str) -> usize {
    let first: Vec<char> = first.chars().collect();
    let second: Vec<char> = second.chars().collect();
    let mut rows = vec![vec![0; second.len() + 1]; first.len() + 1];
    for i in 0..=first.len() {
        for j in 0..=second.len() {
            rows[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let wrong = usize::from(first[i - 1] != second[j - 1]);
                let mut errors = (rows[i - 1][j - 1] + wrong)
                    .min(rows[i - 1][j] + 1)
                    .min(rows[i][j - 1] + 1);
                if i > 1 && j > 1 && first[i - 1] == second[j - 2] && first[i - 2] == second[j - 1]
                {
                    errors = errors.min(rows[i - 2][j - 2] + 1);
                }
                errors
            };
        }
    }
    rows[first.len()][second.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problems(text: &str) -> Vec<Problem> {
        read(text).expect_err(text)
    }

    /// The only problem, and the correct form.
    fn problem(text: &str) -> (usize, Fault, Option<String>) {
        let mut problems = problems(text);
        assert_eq!(problems.len(), 1, "{text}: {problems:?}");
        let problem = problems.remove(0);
        (problem.line, problem.fault, problem.correct)
    }

    fn is(text: &str, line: usize, fault: Fault, correct: Option<&str>) {
        let expected = (line, fault, correct.map(str::to_owned));
        assert_eq!(problem(text), expected, "{text}");
    }

    #[test]
    fn reads_values_and_their_lines() {
        let values = read("language = 'pt'\n\n[debug]\nenabled = true # note\n").unwrap();
        let language = definition::find("", "language").unwrap();
        let enabled = definition::find("debug", "enabled").unwrap();
        assert_eq!(values[language], Some((Value::Choice("pt"), 1)));
        assert_eq!(values[enabled], Some((Value::Switch(true), 4)));
        assert_eq!(values.iter().flatten().count(), 2);
    }

    #[test]
    fn accepts_windows_line_ends_and_the_utf8_mark() {
        let windows = "\u{feff}language = 'pt'\r\n\r\n[measure]\r\ntime_s = 5\r\n";
        let linux = "language = 'pt'\n\n[measure]\ntime_s = 5\n";
        assert_eq!(read(windows).unwrap(), read(linux).unwrap());
    }

    #[test]
    fn refuses_other_encodings() {
        assert!(decode("name = 'Rádio'".as_bytes()).is_some());
        // Windows-1252, and UTF-16 with and without its mark
        assert!(decode(b"name = 'R\xe1dio'").is_none());
        assert!(decode(b"\xff\xfea\0=\0").is_none());
        assert!(decode(b"a\0=\0").is_none());
    }

    #[test]
    fn explains_the_usual_errors_of_form() {
        let text = |value: &str| format!("# note\r\n[measure]\r\ntime_s = {value}\r\n");
        is(
            &text("-23,5"),
            3,
            Fault::DecimalComma,
            Some("time_s = -23.5"),
        );
        is(&text("abc"), 3, Fault::NoQuotes, Some("time_s = 'abc'"));
        is(
            &text("“abc”"),
            3,
            Fault::WrongQuotes,
            Some("time_s = 'abc'"),
        );
        is(
            &text("'abc"),
            3,
            Fault::QuoteNotClosed,
            Some("time_s = 'abc'"),
        );
        is(&text("True"), 3, Fault::Capital, Some("time_s = true"));
        is(&text(""), 3, Fault::NoValue, None);
        is("time_s 5", 1, Fault::NoEquals, Some("time_s = 5"));
        is("time_s: 5", 1, Fault::NoEquals, Some("time_s = 5"));
        is(
            "\n[measure\ntime_s = 5",
            2,
            Fault::NoBracket,
            Some("[measure]"),
        );
        is(
            "language = 'en'\nlanguage = 'pt'",
            2,
            Fault::Duplicate,
            None,
        );
    }

    #[test]
    fn refuses_a_backslash_in_double_quotes() {
        // The TOML library refuses the first one. It reads \t in the second one
        // as a tab, without an error.
        for path in ["C:\\Users", "D:\\temp"] {
            let correct = format!("language = '{path}'");
            is(
                &format!("language = \"{path}\""),
                1,
                Fault::Backslash,
                Some(&correct),
            );
        }
    }

    #[test]
    fn finds_all_wrong_names_and_values_together() {
        let text = "Language = 'en'\ntime_s = 5\n[measure]\ntime_s = 0\n[debug]\nenabled = 'yes'\nport = 1\n[debgu]\nenabled = true\n";
        let faults: Vec<_> = problems(text)
            .into_iter()
            .map(|problem| (problem.line, problem.fault, problem.correct))
            .collect();
        let value = |name: &str| {
            let (part, setting) = name.split_once('.').unwrap();
            Fault::Value {
                name: name.into(),
                permitted: SETTINGS[definition::find(part, setting).unwrap()].kind,
            }
        };
        assert_eq!(
            faults,
            [
                (
                    1,
                    Fault::UnknownName("Language".into()),
                    Some("language = 'en'".into())
                ),
                (
                    2,
                    Fault::WrongPart {
                        name: "time_s".into(),
                        part: "measure"
                    },
                    None
                ),
                (4, value("measure.time_s"), Some("time_s = 600".into())),
                (6, value("debug.enabled"), Some("enabled = false".into())),
                (7, Fault::UnknownName("port".into()), None),
                (
                    8,
                    Fault::UnknownPart("debgu".into()),
                    Some("[debug]".into())
                ),
            ]
        );
    }

    #[test]
    fn no_text_causes_a_panic() {
        // Each start of a correct file, and each character changed.
        let text = "\u{feff}language = 'pt'\r\n[debug]\r\nenabled = true # é\r\n";
        for (index, _) in text.char_indices() {
            let _ = read(&text[..index]);
            for sign in ["", "\"", "'", "[", "=", "\\", "\u{201c}", "\n", ","] {
                let _ = read(&format!("{}{sign}{}", &text[..index], &text[index..]));
            }
        }
    }
}
