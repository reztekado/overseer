// SPDX-License-Identifier: AGPL-3.0-only

//! The errors of a connection.

use std::fmt;

use crate::AddressError;

/// The reason why a connection failed or ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The system did not find the name of the server.
    Name(String),
    /// The server did not accept the TCP connection.
    Connect(String),
    /// The proxy did not make the connection.
    Proxy(String),
    /// The certificate of the server is not correct.
    Certificate(String),
    /// The encrypted connection failed for a different reason.
    Encryption(String),
    /// The server sent no correct HTTP answer.
    Http(String),
    /// The server answered with an HTTP code that is not a success.
    Status(u16),
    /// The server sent the client to an incorrect address.
    Redirect(AddressError),
    /// The server sent the client to more addresses than permitted.
    TooManyRedirects,
    /// The server sent no answer or no data for the permitted time.
    Timeout(Step),
    /// The connection stopped before the end of the data.
    Interrupted(String),
    /// The operating system refused a necessary function.
    System(String),
    /// [`Stop::stop`](crate::Stop::stop) was called.
    Stopped,
}

/// The step that was too slow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The search for the name of the server.
    Name,
    /// The TCP connection, with the answer of a proxy.
    Connect,
    /// The start of the encryption.
    Encryption,
    /// The answer to the request.
    Answer,
    /// The data after the answer.
    Data,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(reason) => write!(f, "the name of the server was not found: {reason}"),
            Self::Connect(reason) => write!(f, "no connection to the server: {reason}"),
            Self::Proxy(reason) => write!(f, "the proxy made no connection: {reason}"),
            Self::Certificate(reason) => {
                write!(f, "the certificate of the server is not correct: {reason}")
            }
            Self::Encryption(reason) => write!(f, "the encryption failed: {reason}"),
            Self::Http(reason) => write!(f, "the answer of the server is not correct: {reason}"),
            Self::Status(code) => write!(f, "the server answered with the error {code}"),
            Self::Redirect(reason) => {
                write!(f, "the server gave an incorrect new address: {reason}")
            }
            Self::TooManyRedirects => f.write_str("the server gave too many new addresses"),
            Self::Timeout(step) => write!(
                f,
                "the time limit ended during {}",
                match step {
                    Step::Name => "the search for the name of the server",
                    Step::Connect => "the connection",
                    Step::Encryption => "the start of the encryption",
                    Step::Answer => "the wait for the answer",
                    Step::Data => "the wait for data",
                }
            ),
            Self::Interrupted(reason) => write!(f, "the connection was interrupted: {reason}"),
            Self::System(reason) => write!(f, "the operating system gave an error: {reason}"),
            Self::Stopped => f.write_str("the connection was stopped"),
        }
    }
}

impl std::error::Error for Error {}

/// The text of an error with its causes. Some errors of hyper tell the real
/// reason only in the cause. The text can contain data from the server.
pub(crate) fn reason(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        let more = error.to_string();
        if !text.contains(&more) {
            text = format!("{text}: {more}");
        }
        cause = error.source();
    }
    crate::clean_text(text.as_bytes())
}
