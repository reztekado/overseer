// SPDX-License-Identifier: AGPL-3.0-only

//! The steps from a name to a connection.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{self, ClientConfig};

use crate::error::{Step, reason};
use crate::{Address, Error, Settings, Stop};

/// The time until the next address of the server gets an attempt too.
const NEXT_ATTEMPT: Duration = Duration::from_millis(250);

/// The largest answer of a proxy.
const PROXY_ANSWER: usize = 8 * 1024;

/// The duration of each step of a connection. With a proxy, the first two steps
/// are those to the proxy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    /// The search for the name of the server.
    pub name: Duration,
    /// The TCP connection.
    pub connect: Duration,
    /// The start of the encryption, or `None` for `http`.
    pub encryption: Option<Duration>,
    /// From the request to the headers of the answer.
    pub answer: Duration,
}

/// The two types of connection.
pub(crate) trait Connection: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Connection for T {}

/// An open connection, before the request.
pub(crate) struct Open {
    pub(crate) connection: Box<dyn Connection>,
    /// The address of the server, or that of the proxy.
    pub(crate) peer: SocketAddr,
    /// The answer has no value yet.
    pub(crate) times: Times,
}

pub(crate) async fn open(
    address: &Address,
    settings: &Settings,
    encryption: &Arc<ClientConfig>,
    stop: &Stop,
) -> Result<Open, Error> {
    let first = settings.proxy.as_ref().unwrap_or(address);
    let mut times = Times::default();

    let start = Instant::now();
    let late = Error::Timeout(Step::Name);
    let addresses = stop
        .limit(settings.name_limit, late, find(first.host(), first.port()))
        .await?;
    times.name = start.elapsed();

    let start = Instant::now();
    let late = Error::Timeout(Step::Connect);
    let mut stream = stop
        .limit(settings.connect_limit, late.clone(), connect(addresses))
        .await?;
    let peer = stream
        .peer_addr()
        .map_err(|error| Error::Connect(reason(&error)))?;
    // Only small requests go to the server, so a delay has no use.
    let _ = stream.set_nodelay(true);
    times.connect = start.elapsed();
    if settings.proxy.is_some() {
        stop.limit(
            settings.connect_limit,
            late,
            ask_proxy(&mut stream, address),
        )
        .await?;
    }

    if !address.is_secure() {
        return Ok(Open {
            connection: Box::new(stream),
            peer,
            times,
        });
    }
    let start = Instant::now();
    let name = ServerName::try_from(address.host().to_owned())
        .map_err(|error| Error::Encryption(reason(&error)))?;
    let connector = TlsConnector::from(Arc::clone(encryption));
    let stream = stop
        .limit(
            settings.connect_limit,
            Error::Timeout(Step::Encryption),
            async {
                connector
                    .connect(name, stream)
                    .await
                    .map_err(|error| encryption_error(&error))
            },
        )
        .await?;
    times.encryption = Some(start.elapsed());
    Ok(Open {
        connection: Box::new(stream),
        peer,
        times,
    })
}

/// The addresses for a name. IPv6 and IPv4 addresses alternate, and the first
/// one is that which the system prefers.
async fn find(host: &str, port: u16) -> Result<Vec<SocketAddr>, Error> {
    let found: Vec<_> = tokio::net::lookup_host((host, port))
        .await
        .map_err(|error| Error::Name(reason(&error)))?
        .collect();
    let preferred = found.first().is_some_and(SocketAddr::is_ipv6);
    let (first, second): (Vec<_>, Vec<_>) = found
        .into_iter()
        .partition(|address| address.is_ipv6() == preferred);
    let mut second = second.into_iter();
    let mut addresses = Vec::new();
    for address in first {
        addresses.push(address);
        addresses.extend(second.next());
    }
    addresses.extend(second);
    if addresses.is_empty() {
        return Err(Error::Name("the name has no address".to_owned()));
    }
    Ok(addresses)
}

/// Uses the first address that answers. Each address starts a short time after
/// the one before it, or immediately if that one failed.
async fn connect(addresses: Vec<SocketAddr>) -> Result<TcpStream, Error> {
    let mut addresses = addresses.into_iter();
    let mut attempts = JoinSet::new();
    let mut last = String::new();
    loop {
        let more = match addresses.next() {
            Some(address) => {
                attempts.spawn(TcpStream::connect(address));
                true
            }
            None => false,
        };
        // After the last address, there is no time limit here.
        let result = if more && addresses.len() > 0 {
            match tokio::time::timeout(NEXT_ATTEMPT, attempts.join_next()).await {
                Ok(result) => result,
                Err(_) => continue,
            }
        } else {
            attempts.join_next().await
        };
        match result {
            Some(Ok(Ok(stream))) => return Ok(stream),
            Some(Ok(Err(error))) => last = reason(&error),
            Some(Err(error)) => last = reason(&error),
            None if !more => return Err(Error::Connect(last)),
            None => {}
        }
    }
}

/// Asks the proxy for a connection to the server.
async fn ask_proxy(stream: &mut TcpStream, address: &Address) -> Result<(), Error> {
    let error = |error: std::io::Error| Error::Proxy(reason(&error));
    let server = address.authority();
    let request = format!("CONNECT {server} HTTP/1.1\r\nHost: {server}\r\n\r\n");
    stream.write_all(request.as_bytes()).await.map_err(error)?;
    // The server sends nothing before our request. One byte at a time is slow,
    // but it never reads too much.
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        if answer.len() == PROXY_ANSWER {
            return Err(Error::Proxy("the answer is too long".to_owned()));
        }
        answer.push(stream.read_u8().await.map_err(error)?);
    }
    let line = answer.split(|byte| *byte == b'\r').next();
    let line = crate::clean_text(line.unwrap_or_default());
    let code = line
        .strip_prefix("HTTP/1.")
        .and_then(|line| line.split(' ').nth(1));
    match code {
        Some(code) if code.len() == 3 && code.starts_with('2') => Ok(()),
        _ => Err(Error::Proxy(line)),
    }
}

fn encryption_error(error: &std::io::Error) -> Error {
    let certificate = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .is_some_and(|inner| matches!(inner, rustls::Error::InvalidCertificate(_)));
    let reason = reason(error);
    if certificate {
        Error::Certificate(reason)
    } else {
        Error::Encryption(reason)
    }
}
