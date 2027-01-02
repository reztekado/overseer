// SPDX-License-Identifier: AGPL-3.0-only

//! HTTP requests that wait for their result.

use std::fmt;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Empty};
use hyper::body::{Bytes, Incoming};
use hyper::client::conn::http1;
use hyper::header::{ACCEPT, CONNECTION, HOST, HeaderName, HeaderValue, LOCATION, USER_AGENT};
use hyper::{HeaderMap, Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use rustls_platform_verifier::{BuilderVerifierExt, Verifier};
use tokio::runtime::Runtime;
use tokio_rustls::rustls::ClientConfig;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::CertificateDer;

use crate::connect::{self, Open};
use crate::error::{Step, reason};
use crate::old_server::OldServer;
use crate::{Address, Error, Stop, Times, clean_text};

/// The largest size of the headers, and of one block of data.
const BUFFER: usize = 64 * 1024;

/// The settings of a [`Client`].
#[derive(Clone, Debug)]
pub struct Settings {
    /// The longest search for the name of the server.
    pub name_limit: Duration,
    /// The longest time for each of these steps: the TCP connection, the answer
    /// of the proxy, and the start of the encryption.
    pub connect_limit: Duration,
    /// The longest time without data: before the answer, and between two blocks.
    pub data_limit: Duration,
    /// The largest number of new addresses that a server can give.
    pub redirects: usize,
    /// An HTTP proxy. Its address must start with `http://`.
    pub proxy: Option<Address>,
    /// Certificates that the client accepts together with those of the operating
    /// system, in the DER format.
    pub certificates: Vec<Vec<u8>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name_limit: Duration::from_secs(5),
            connect_limit: Duration::from_secs(10),
            data_limit: Duration::from_secs(10),
            redirects: 10,
            proxy: None,
            certificates: Vec::new(),
        }
    }
}

/// Makes HTTP requests. Each request uses a new connection.
pub struct Client {
    /// Always has a value, until the drop.
    runtime: Option<Runtime>,
    settings: Settings,
    encryption: Arc<ClientConfig>,
    stop: Stop,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

/// The answer to a request. It closes the connection when it goes away.
pub struct Response<'a> {
    client: &'a Client,
    status: u16,
    headers: HeaderMap,
    body: Incoming,
    address: Address,
    redirects: Vec<Address>,
    peer: SocketAddr,
    times: Times,
}

impl fmt::Debug for Response<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Response")
            .field("address", &self.address)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Prepares the client. `stop` can end its operations from a different
    /// thread.
    pub fn new(settings: Settings, stop: Stop) -> Result<Self, Error> {
        let system = |reason: String| Error::System(reason);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| system(reason(&error)))?;
        let provider = Arc::new(aws_lc_rs::default_provider());
        let builder = ClientConfig::builder_with_provider(Arc::clone(&provider))
            .with_safe_default_protocol_versions()
            .map_err(|error| system(reason(&error)))?;
        let builder = if settings.certificates.is_empty() {
            builder.with_platform_verifier()
        } else {
            let more = settings
                .certificates
                .iter()
                .map(|certificate| CertificateDer::from(certificate.clone()));
            Verifier::new_with_extra_roots(more, provider).map(|verifier| {
                builder
                    .dangerous()
                    .with_custom_certificate_verifier(Arc::new(verifier))
            })
        };
        let encryption = builder
            .map_err(|error| system(reason(&error)))?
            .with_no_client_auth();
        Ok(Self {
            runtime: Some(runtime),
            settings,
            encryption: Arc::new(encryption),
            stop,
        })
    }

    /// Gets a page, also if the server sends the client to a different address.
    /// An answer that is not a success is an error.
    ///
    /// `headers` contains more headers for the request. Their names must have
    /// small letters.
    ///
    /// # Panics
    ///
    /// If a name or a value in `headers` is not permitted in HTTP.
    pub fn get(
        &self,
        address: &Address,
        headers: &[(&'static str, &str)],
    ) -> Result<Response<'_>, Error> {
        let mut address = address.clone();
        let mut redirects = Vec::new();
        loop {
            let (response, peer, times) = self.wait(self.request(&address, headers))?;
            let (head, body) = response.into_parts();
            let next = match head.status {
                StatusCode::MOVED_PERMANENTLY
                | StatusCode::FOUND
                | StatusCode::SEE_OTHER
                | StatusCode::TEMPORARY_REDIRECT
                | StatusCode::PERMANENT_REDIRECT => head.headers.get(LOCATION),
                status if status.is_success() => {
                    return Ok(Response {
                        client: self,
                        status: head.status.as_u16(),
                        headers: head.headers,
                        body,
                        address,
                        redirects,
                        peer,
                        times,
                    });
                }
                _ => None,
            };
            let Some(next) = next else {
                return Err(Error::Status(head.status.as_u16()));
            };
            let next = address
                .join(&String::from_utf8_lossy(next.as_bytes()))
                .map_err(Error::Redirect)?;
            if redirects.len() == self.settings.redirects {
                return Err(Error::TooManyRedirects);
            }
            redirects.push(std::mem::replace(&mut address, next));
        }
    }

    /// Waits. Gives an error if the stop ended the time.
    pub fn sleep(&self, time: Duration) -> Result<(), Error> {
        let limit = time + Duration::from_secs(1);
        let sleep = async {
            tokio::time::sleep(time).await;
            Ok(())
        };
        self.wait(async { self.stop.limit(limit, Error::Stopped, sleep).await })
    }

    fn wait<T>(&self, operation: impl Future<Output = T>) -> T {
        self.runtime
            .as_ref()
            .expect("the runtime is there until the drop")
            .block_on(operation)
    }

    async fn request(
        &self,
        address: &Address,
        headers: &[(&'static str, &str)],
    ) -> Result<(hyper::Response<Incoming>, SocketAddr, Times), Error> {
        let Open {
            connection,
            peer,
            mut times,
        } = connect::open(address, &self.settings, &self.encryption, &self.stop).await?;
        let http = |error: hyper::Error| Error::Http(reason(&error));

        let mut request = Request::new(Empty::<Bytes>::new());
        *request.method_mut() = Method::GET;
        *request.uri_mut() = address
            .path()
            .parse()
            .map_err(|_| Error::Http("the path of the address is not correct".to_owned()))?;
        let map = request.headers_mut();
        let host = HeaderValue::try_from(address.host_header())
            .map_err(|_| Error::Http("the server name is not correct".to_owned()))?;
        map.insert(HOST, host);
        let name = concat!("overseer/", env!("CARGO_PKG_VERSION"));
        map.insert(USER_AGENT, HeaderValue::from_static(name));
        map.insert(ACCEPT, HeaderValue::from_static("*/*"));
        map.insert(CONNECTION, HeaderValue::from_static("close"));
        for (name, value) in headers {
            map.insert(
                HeaderName::from_static(name),
                HeaderValue::from_str(value).expect("the value is permitted in HTTP"),
            );
        }

        let start = Instant::now();
        let late = Error::Timeout(Step::Answer);
        let exchange = async {
            // Old servers do not obey all the rules of HTTP.
            let (mut sender, connection) = http1::Builder::new()
                .allow_spaces_after_header_name_in_responses(true)
                .allow_obsolete_multiline_headers_in_responses(true)
                .ignore_invalid_headers_in_responses(true)
                .title_case_headers(true)
                .max_buf_size(BUFFER)
                .handshake(TokioIo::new(OldServer::new(connection)))
                .await
                .map_err(http)?;
            // Its errors also arrive with the data.
            tokio::spawn(connection);
            sender.send_request(request).await.map_err(http)
        };
        let response = self
            .stop
            .limit(self.settings.data_limit, late, exchange)
            .await?;
        times.answer = start.elapsed();
        Ok((response, peer, times))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // The search for a name has no end that we can control. Do not wait.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Response<'_> {
    /// The HTTP code. It is always a success, for example 200.
    pub fn status(&self) -> u16 {
        self.status
    }

    /// The address that gave the data, after all the redirects.
    pub fn address(&self) -> &Address {
        &self.address
    }

    /// The addresses before the last one, in their sequence.
    pub fn redirects(&self) -> &[Address] {
        &self.redirects
    }

    /// The numeric address of the server, or of the proxy.
    pub fn peer(&self) -> SocketAddr {
        self.peer
    }

    /// The duration of each step of the last request.
    pub fn times(&self) -> Times {
        self.times
    }

    /// The value of a header, as a text that is safe to show. The name must have
    /// small letters. An empty header gives `None`.
    pub fn header(&self, name: &str) -> Option<String> {
        let value = self.headers.get(name)?;
        Some(clean_text(value.as_bytes())).filter(|text| !text.is_empty())
    }

    /// Waits for the next data. At the end, the result is `None`.
    pub fn read(&mut self) -> Result<Option<Bytes>, Error> {
        let Self { client, body, .. } = self;
        let late = Error::Timeout(Step::Data);
        let read = async {
            loop {
                match body.frame().await {
                    None => return Ok(None),
                    Some(Err(error)) => return Err(Error::Interrupted(reason(&error))),
                    Some(Ok(frame)) => match frame.into_data() {
                        Ok(data) if !data.is_empty() => return Ok(Some(data)),
                        _ => {}
                    },
                }
            }
        };
        client.wait(client.stop.limit(client.settings.data_limit, late, read))
    }
}
