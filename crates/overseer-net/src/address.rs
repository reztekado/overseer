// SPDX-License-Identifier: AGPL-3.0-only

//! The addresses of web servers.

use std::fmt;
use std::net::Ipv6Addr;
use std::str::FromStr;

/// The longest address that overseer accepts, in bytes.
const LONGEST: usize = 8 * 1024;

/// An address that starts with `http://` or `https://`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    secure: bool,
    /// An IPv6 address has no brackets here.
    host: String,
    port: u16,
    /// The path and the query. It starts with `/`.
    path: String,
}

/// The reason why a text is not a correct address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressError {
    /// It does not start with `http://` or `https://`.
    Scheme,
    /// The name of the server is missing, or it has characters that are not
    /// permitted.
    Host,
    /// The port is not a number from 1 to 65535.
    Port,
    /// The address contains a user name or a password.
    Login,
    /// The address is too long.
    Length,
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Scheme => "the address must start with http:// or https://",
            Self::Host => "the name of the server is not correct",
            Self::Port => "the port is not correct",
            Self::Login => "the address contains a user name, and overseer does not support this",
            Self::Length => "the address is too long",
        })
    }
}

impl std::error::Error for AddressError {}

impl Address {
    /// True for `https`.
    pub fn is_secure(&self) -> bool {
        self.secure
    }

    /// The name or the number of the server.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The TCP port.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The path and the query.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The server and the port, always with the port.
    pub(crate) fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// The value of the header `Host`, which has no usual port.
    pub(crate) fn host_header(&self) -> String {
        let authority = self.authority();
        let usual = if self.secure { ":443" } else { ":80" };
        match authority.strip_suffix(usual) {
            Some(host) => host.to_owned(),
            None => authority,
        }
    }

    /// Finds the address that a page at this address refers to.
    pub fn join(&self, reference: &str) -> Result<Self, AddressError> {
        let reference = reference.trim();
        if let Some(position) = reference.find("://")
            && reference[..position]
                .chars()
                .all(|c| c.is_ascii_alphanumeric())
        {
            return reference.parse();
        }
        if reference.starts_with("//") {
            let scheme = if self.secure { "https:" } else { "http:" };
            return format!("{scheme}{reference}").parse();
        }
        let old = self.path.split('?').next().unwrap_or("/");
        let path = if reference.starts_with('/') {
            reference.to_owned()
        } else if reference.is_empty() || reference.starts_with('#') {
            self.path.clone()
        } else if reference.starts_with('?') {
            format!("{old}{reference}")
        } else {
            let folder = old.rfind('/').map_or("/", |end| &old[..=end]);
            format!("{folder}{reference}")
        };
        Ok(Self {
            path: correct_path(&path)?,
            ..self.clone()
        })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let scheme = if self.secure { "https" } else { "http" };
        write!(f, "{scheme}://{}{}", self.host_header(), self.path)
    }
}

impl FromStr for Address {
    type Err = AddressError;

    fn from_str(text: &str) -> Result<Self, AddressError> {
        let text = text.trim();
        if text.len() > LONGEST {
            return Err(AddressError::Length);
        }
        let (scheme, rest) = text.split_once("://").ok_or(AddressError::Scheme)?;
        let secure = if scheme.eq_ignore_ascii_case("https") {
            true
        } else if scheme.eq_ignore_ascii_case("http") {
            false
        } else {
            return Err(AddressError::Scheme);
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, path) = rest.split_at(end);
        if authority.contains('@') {
            return Err(AddressError::Login);
        }
        let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
            let (host, port) = rest.split_once(']').ok_or(AddressError::Host)?;
            host.parse::<Ipv6Addr>().map_err(|_| AddressError::Host)?;
            match port.strip_prefix(':') {
                Some(port) => (host, port),
                None if port.is_empty() => (host, ""),
                None => return Err(AddressError::Port),
            }
        } else {
            let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
            let permitted = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_');
            if host.is_empty() || host.len() > 253 || !host.chars().all(permitted) {
                return Err(AddressError::Host);
            }
            (host, port)
        };
        let port = match port {
            "" if secure => 443,
            "" => 80,
            _ if !port.bytes().all(|byte| byte.is_ascii_digit()) => return Err(AddressError::Port),
            _ => match port.parse() {
                Ok(0) | Err(_) => return Err(AddressError::Port),
                Ok(port) => port,
            },
        };
        Ok(Self {
            secure,
            host: host.to_ascii_lowercase(),
            port,
            path: correct_path(path)?,
        })
    }
}

/// Removes the fragment and the steps `.` and `..`, and writes the characters
/// that a request cannot contain as `%` and two digits.
fn correct_path(path: &str) -> Result<String, AddressError> {
    let path = path.split('#').next().unwrap_or_default();
    let (path, query) = match path.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (path, None),
    };
    let mut parts = Vec::new();
    let mut names = path.strip_prefix('/').unwrap_or(path).split('/').peekable();
    while let Some(name) = names.next() {
        let last = names.peek().is_none();
        match name {
            "." | ".." => {
                if name == ".." {
                    parts.pop();
                }
                if last {
                    parts.push("");
                }
            }
            name => parts.push(name),
        }
    }
    let mut result = String::from("/");
    encode(&parts.join("/"), &mut result);
    if let Some(query) = query {
        result.push('?');
        encode(query, &mut result);
    }
    if result.len() > LONGEST {
        return Err(AddressError::Length);
    }
    Ok(result)
}

fn encode(text: &str, result: &mut String) {
    for byte in text.bytes() {
        if byte.is_ascii_graphic() && !b"\"<>\\^`{|}".contains(&byte) {
            result.push(byte.into());
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Address, AddressError};

    fn address(text: &str) -> Address {
        text.parse().expect(text)
    }

    #[test]
    fn reads_the_parts() {
        let a = address("HTTPS://Radio.Example.com:8443/live;a.mp3?x=1#part");
        assert!(a.is_secure());
        assert_eq!((a.host(), a.port()), ("radio.example.com", 8443));
        assert_eq!(a.path(), "/live;a.mp3?x=1");
        assert_eq!(
            address("http://example.com").to_string(),
            "http://example.com/"
        );
        assert_eq!(
            address("http://example.com:443/").to_string(),
            "http://example.com:443/"
        );
        assert_eq!(address("http://a?b").path(), "/?b");
        let a = address("http://[::1]:8000/;");
        assert_eq!((a.host(), a.port()), ("::1", 8000));
        assert_eq!(a.to_string(), "http://[::1]:8000/;");
    }

    #[test]
    fn a_request_cannot_contain_other_lines() {
        assert_eq!(
            address("http://a/b\r\nc d").path(),
            "/b%0D%0Ac%20d",
            "each special character is a code"
        );
        assert_eq!(address("http://a/rádio%20").path(), "/r%C3%A1dio%20");
    }

    #[test]
    fn refuses_incorrect_addresses() {
        for (text, error) in [
            ("example.com/live", AddressError::Scheme),
            ("file:///etc/passwd", AddressError::Scheme),
            ("http://", AddressError::Host),
            ("http:///a", AddressError::Host),
            ("http://a b/", AddressError::Host),
            ("http://rádio.example/", AddressError::Host),
            ("http://[::1/", AddressError::Host),
            ("http://a:0/", AddressError::Port),
            ("http://a:+8/", AddressError::Port),
            ("http://a:70000/", AddressError::Port),
            ("http://user:word@a/", AddressError::Login),
        ] {
            assert_eq!(text.parse::<Address>(), Err(error), "{text}");
        }
        let long = format!("http://a/{}", "a".repeat(9000));
        assert_eq!(long.parse::<Address>(), Err(AddressError::Length));
    }

    #[test]
    fn joins_references() {
        let base = address("https://a.example/x/y/list.m3u?k=1");
        for (reference, result) in [
            ("http://b.example:8000/", "http://b.example:8000/"),
            ("//b.example/z", "https://b.example/z"),
            ("/z", "https://a.example/z"),
            ("live.mp3", "https://a.example/x/y/live.mp3"),
            ("../live.mp3", "https://a.example/x/live.mp3"),
            ("../../../../live", "https://a.example/live"),
            ("./", "https://a.example/x/y/"),
            ("?k=2", "https://a.example/x/y/list.m3u?k=2"),
            ("/go?to=http://c/", "https://a.example/go?to=http://c/"),
        ] {
            assert_eq!(base.join(reference).unwrap().to_string(), result);
        }
        assert_eq!(base.join("ftp://b/"), Err(AddressError::Scheme));
    }
}
