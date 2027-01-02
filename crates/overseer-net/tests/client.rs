// SPDX-License-Identifier: AGPL-3.0-only

//! The client with a simulated server on this computer.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use overseer_net::{Address, Client, Error, Settings, Step, Stop};
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::{ServerConfig, ServerConnection, StreamOwned};

/// A server that gives one answer to each connection. Its result is the list of
/// the requests.
fn server<F>(connections: usize, answer: F) -> (u16, JoinHandle<Vec<String>>)
where
    F: Fn(usize, &mut TcpStream) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = thread::spawn(move || {
        (0..connections)
            .map(|number| {
                let (mut stream, _) = listener.accept().unwrap();
                let request = read_request(&stream);
                answer(number, &mut stream);
                request
            })
            .collect()
    });
    (port, thread)
}

fn read_request(stream: impl Read) -> String {
    let mut request = String::new();
    let mut reader = BufReader::with_capacity(1, stream);
    while !request.ends_with("\r\n\r\n") && reader.read_line(&mut request).unwrap() > 0 {}
    request
}

fn send(stream: &mut impl Write, data: &[u8]) {
    // The client can close the connection first.
    let _ = stream.write_all(data);
}

fn client(change: impl FnOnce(&mut Settings)) -> Client {
    let mut settings = Settings {
        data_limit: Duration::from_millis(500),
        ..Settings::default()
    };
    change(&mut settings);
    Client::new(settings, Stop::default()).unwrap()
}

fn address(port: u16, path: &str) -> Address {
    format!("http://127.0.0.1:{port}{path}").parse().unwrap()
}

/// The data, and the error at its end.
fn read_all(response: &mut overseer_net::Response<'_>) -> (Vec<u8>, Option<Error>) {
    let mut data = Vec::new();
    loop {
        match response.read() {
            Ok(Some(block)) => data.extend_from_slice(&block),
            Ok(None) => return (data, None),
            Err(error) => return (data, Some(error)),
        }
    }
}

#[test]
fn reads_an_answer() {
    let (port, server) = server(1, |_, stream| {
        send(
            stream,
            b"HTTP/1.1 200 OK\r\nicy-name: R\xe1dio \r\nicy-url:\r\n\
              transfer-encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n",
        );
    });
    let client = client(|_| {});
    let mut response = client
        .get(&address(port, "/a b?c=1"), &[("icy-metadata", "1")])
        .unwrap();
    assert_eq!(response.header("icy-name").unwrap(), "Rádio");
    assert_eq!(response.header("icy-url"), None);
    assert_eq!(response.peer().port(), port);
    assert!(response.times().encryption.is_none());
    assert_eq!(read_all(&mut response), (b"abcde".to_vec(), None));
    drop(response);
    let request = server.join().unwrap().remove(0);
    assert!(
        request.starts_with("GET /a%20b?c=1 HTTP/1.1\r\n"),
        "{request}"
    );
    for line in [
        format!("Host: 127.0.0.1:{port}\r\n"),
        "Icy-Metadata: 1\r\n".to_owned(),
        "Connection: close\r\n".to_owned(),
    ] {
        assert!(request.contains(&line), "{request}");
    }
}

#[test]
fn reads_an_old_server() {
    let (port, server) = server(1, |_, stream| {
        send(
            stream,
            b"ICY 200 OK\r\nicy-notice1:<BR>Text<BR>\r\nicy-metaint:8192\r\n\
              bad header\r\ncontent-type:audio/mpeg\r\n\r\nICY data",
        );
    });
    let client = client(|_| {});
    let mut response = client.get(&address(port, "/"), &[]).unwrap();
    assert_eq!(response.header("icy-metaint").unwrap(), "8192");
    assert_eq!(read_all(&mut response), (b"ICY data".to_vec(), None));
    server.join().unwrap();
}

#[test]
fn follows_new_addresses() {
    let (port, server) = server(3, |number, stream| match number {
        0 => send(stream, b"HTTP/1.1 302 Found\r\nlocation: ../b/\r\n\r\n"),
        1 => send(
            stream,
            b"HTTP/1.0 301 Moved\r\nLocation: /c\r\ncontent-length: 0\r\n\r\n",
        ),
        _ => send(stream, b"HTTP/1.1 200 OK\r\ncontent-length: 1\r\n\r\nx"),
    });
    let client = client(|_| {});
    let mut response = client.get(&address(port, "/a/a"), &[]).unwrap();
    assert_eq!(response.address(), &address(port, "/c"));
    assert_eq!(
        response.redirects(),
        [address(port, "/a/a"), address(port, "/b/")]
    );
    assert_eq!(read_all(&mut response).0, b"x");
    server.join().unwrap();
}

#[test]
fn refuses_incorrect_answers() {
    /// An answer, and the test of its error.
    type Case = (&'static [u8], fn(&Error) -> bool);
    let answers: [Case; 7] = [
        (b"HTTP/1.1 404 Not Found\r\n\r\n", |e| {
            *e == Error::Status(404)
        }),
        (b"ICY 401 Service Unavailable\r\n\r\n", |e| {
            *e == Error::Status(401)
        }),
        (b"HTTP/1.1 302 Found\r\n\r\n", |e| *e == Error::Status(302)),
        (
            b"HTTP/1.1 302 Found\r\nlocation: file:///etc/passwd\r\n\r\n",
            |e| matches!(e, Error::Redirect(_)),
        ),
        (b"HTTP/1.1 302 Found\r\nlocation: /again\r\n\r\n", |e| {
            *e == Error::TooManyRedirects
        }),
        (b"SSH-2.0-server\r\n", |e| matches!(e, Error::Http(_))),
        (b"", |e| matches!(e, Error::Http(_))),
    ];
    let client = client(|settings| settings.redirects = 0);
    for (answer, correct) in answers {
        let (port, server) = server(1, move |_, stream| send(stream, answer));
        let error = client.get(&address(port, "/"), &[]).unwrap_err();
        assert!(correct(&error), "{error:?}");
        server.join().unwrap();
    }
}

#[test]
fn limits_the_headers() {
    let (port, server) = server(1, |_, stream| {
        send(stream, b"HTTP/1.1 200 OK\r\nx: ");
        for _ in 0..1000 {
            send(stream, &[b'a'; 1024]);
        }
    });
    let client = client(|_| {});
    let error = client.get(&address(port, "/"), &[]).unwrap_err();
    assert!(matches!(error, Error::Http(_)), "{error:?}");
    server.join().unwrap();
}

#[test]
fn limits_the_time() {
    let (port, server) = server(2, |number, stream| {
        if number == 1 {
            send(stream, b"HTTP/1.1 200 OK\r\n\r\nabc");
        }
        // Until the client closes the connection.
        let _ = stream.read(&mut [0]);
    });
    let client = client(|_| {});
    let start = Instant::now();
    let error = client.get(&address(port, "/"), &[]).unwrap_err();
    assert_eq!(error, Error::Timeout(Step::Answer));
    let mut response = client.get(&address(port, "/"), &[]).unwrap();
    assert_eq!(
        read_all(&mut response),
        (b"abc".to_vec(), Some(Error::Timeout(Step::Data)))
    );
    assert!(start.elapsed() >= Duration::from_secs(1));
    drop(response);
    drop(client);
    server.join().unwrap();
}

#[test]
fn finds_an_incomplete_answer() {
    let (port, server) = server(1, |_, stream| {
        send(stream, b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nabc");
    });
    let client = client(|_| {});
    let mut response = client.get(&address(port, "/"), &[]).unwrap();
    let (data, error) = read_all(&mut response);
    assert_eq!(data, b"abc");
    assert!(matches!(error, Some(Error::Interrupted(_))), "{error:?}");
    server.join().unwrap();
}

#[test]
fn a_different_thread_can_stop_the_client() {
    let (port, server) = server(1, |_, stream| {
        let _ = stream.read(&mut [0]);
    });
    let stop = Stop::default();
    let settings = Settings {
        data_limit: Duration::from_secs(60),
        ..Settings::default()
    };
    let client = Client::new(settings, stop.clone()).unwrap();
    let start = Instant::now();
    let thread = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        stop.stop();
    });
    let error = client.get(&address(port, "/"), &[]).unwrap_err();
    assert_eq!(error, Error::Stopped);
    assert_eq!(client.sleep(Duration::from_secs(60)), Err(Error::Stopped));
    assert!(start.elapsed() < Duration::from_secs(30));
    drop(client);
    thread.join().unwrap();
    server.join().unwrap();
}

#[test]
fn shows_a_connection_that_fails() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let error = client(|_| {}).get(&address(port, "/"), &[]).unwrap_err();
    assert!(matches!(error, Error::Connect(_)), "{error:?}");
}

#[test]
fn uses_a_proxy() {
    let (port, server) = server(2, |number, stream| {
        if number == 1 {
            return send(stream, b"HTTP/1.1 403 Forbidden\r\n\r\n");
        }
        send(stream, b"HTTP/1.1 200 Connection established\r\n\r\n");
        let request = read_request(&mut *stream);
        assert!(request.contains("Host: radio.example\r\n"), "{request}");
        send(stream, b"HTTP/1.1 200 OK\r\ncontent-length: 1\r\n\r\nx");
    });
    let client = client(|settings| settings.proxy = Some(address(port, "/")));
    let station = "http://radio.example/live".parse().unwrap();
    let mut response = client.get(&station, &[]).unwrap();
    assert_eq!(read_all(&mut response).0, b"x");
    drop(response);
    let error = client.get(&station, &[]).unwrap_err();
    assert_eq!(error, Error::Proxy("HTTP/1.1 403 Forbidden".to_owned()));
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("CONNECT radio.example:80 HTTP/1.1\r\n"));
}

/// A server with a certificate that only the test knows.
#[test]
fn examines_the_certificate() {
    let key = rcgen::generate_simple_self_signed(["localhost".to_owned()]).unwrap();
    let certificate = key.cert.der().to_vec();
    let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(certificate.clone())],
            PrivateKeyDer::try_from(key.signing_key.serialize_der()).unwrap(),
        )
        .unwrap();
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        for _ in 0..3 {
            let (stream, _) = listener.accept().unwrap();
            let connection = ServerConnection::new(Arc::clone(&config)).unwrap();
            let mut stream = StreamOwned::new(connection, stream);
            let mut first = [0];
            if stream.read_exact(&mut first).is_ok() {
                read_request(&mut stream);
                send(
                    &mut stream,
                    b"HTTP/1.1 200 OK\r\ncontent-length: 1\r\n\r\nx",
                );
            }
        }
    });

    let known = client(|settings| settings.certificates = vec![certificate]);
    let address: Address = format!("https://localhost:{port}/").parse().unwrap();
    let mut response = known.get(&address, &[]).unwrap();
    assert!(response.times().encryption.is_some());
    assert_eq!(read_all(&mut response).0, b"x");
    drop(response);

    // The certificate is for a different name.
    let other: Address = format!("https://127.0.0.1:{port}/").parse().unwrap();
    let error = known.get(&other, &[]).unwrap_err();
    assert!(matches!(error, Error::Certificate(_)), "{error:?}");

    let error = client(|_| {}).get(&address, &[]).unwrap_err();
    assert!(matches!(error, Error::Certificate(_)), "{error:?}");
    server.join().unwrap();
}
