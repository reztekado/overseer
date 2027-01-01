// SPDX-License-Identifier: AGPL-3.0-only

//! Reads the header of a file with the format *safetensors*.
//!
//! The header is JSON, but only with objects, lists, texts without special
//! characters, and positive whole numbers. All other contents are an error.

/// An object in an object in the header.
const DEEPEST: usize = 3;

/// A part of the header.
#[derive(Debug, PartialEq)]
pub enum Value {
    Text(String),
    Number(usize),
    List(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// `None` if the header is not correct. Spaces can follow it.
    pub fn read(header: &[u8]) -> Option<Self> {
        let mut reader = Reader(header);
        let value = reader.value(DEEPEST)?;
        reader.skip_spaces();
        reader.0.is_empty().then_some(value)
    }

    /// An entry of an object.
    pub fn get(&self, name: &str) -> Option<&Self> {
        let Self::Object(entries) = self else {
            return None;
        };
        let (_, value) = entries.iter().find(|(key, _)| key == name)?;
        Some(value)
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// A list of two numbers.
    pub fn pair(&self) -> Option<[usize; 2]> {
        match self {
            Self::List(values) => match values[..] {
                [Self::Number(a), Self::Number(b)] => Some([a, b]),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The part of the header that is not read yet.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn skip_spaces(&mut self) {
        self.0 = self.0.trim_ascii_start();
    }

    /// Removes this character if it is the next one.
    fn take(&mut self, character: u8) -> Option<()> {
        self.skip_spaces();
        self.0 = self.0.strip_prefix(&[character])?;
        Some(())
    }

    /// Removes the next bytes for which `is_part` is true.
    fn take_while(&mut self, is_part: impl Fn(u8) -> bool) -> Option<&str> {
        let end = self.0.iter().position(|&x| !is_part(x))?;
        let (part, rest) = self.0.split_at(end);
        self.0 = rest;
        str::from_utf8(part).ok()
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        self.skip_spaces();
        let depth = depth.checked_sub(1);
        match self.0.first()? {
            b'"' => self.text().map(Value::Text),
            b'[' => self
                .list(b'[', b']', |reader| reader.value(depth?))
                .map(Value::List),
            b'{' => self
                .list(b'{', b'}', |reader| {
                    let name = reader.text()?;
                    reader.take(b':')?;
                    Some((name, reader.value(depth?)?))
                })
                .map(Value::Object),
            _ => {
                let digits = self.take_while(|x| x.is_ascii_digit())?;
                digits.parse().ok().map(Value::Number)
            }
        }
    }

    fn text(&mut self) -> Option<String> {
        self.take(b'"')?;
        let text = self
            .take_while(|x| x != b'"' && x != b'\\' && x >= b' ')?
            .to_owned();
        self.take(b'"')?;
        Some(text)
    }

    fn list<T>(
        &mut self,
        start: u8,
        end: u8,
        mut entry: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        self.take(start)?;
        let mut entries = Vec::new();
        if self.take(end).is_some() {
            return Some(entries);
        }
        loop {
            entries.push(entry(self)?);
            if self.take(end).is_some() {
                return Some(entries);
            }
            self.take(b',')?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Value;

    #[test]
    fn reads_objects_lists_texts_and_numbers() {
        let header = br#" {"a": {"b":[1, 20],"c" : "text"}, "d": []}  "#;
        let header = Value::read(header).unwrap();
        let a = header.get("a").unwrap();
        assert_eq!(a.get("b").unwrap().pair(), Some([1, 20]));
        assert_eq!(a.get("c").unwrap().text(), Some("text"));
        assert_eq!(header.get("d"), Some(&Value::List(Vec::new())));
        assert!(header.get("e").is_none() && a.get("c").unwrap().pair().is_none());
    }

    #[test]
    fn incorrect_headers_give_nothing() {
        let deep = "[".repeat(100_000);
        for header in [
            "",
            "{",
            "}",
            "12",
            "{} {}",
            "[1,]",
            "[1 2]",
            "[-1]",
            "[1.5]",
            "[99999999999999999999999]",
            "{\"a\"}",
            "{\"a\": }",
            "{\"a: 1}",
            "[\"a\\n\"]",
            "[[[[1]]]]",
            &deep,
        ] {
            assert_eq!(Value::read(header.as_bytes()), None, "{header:.20}");
        }
    }
}
