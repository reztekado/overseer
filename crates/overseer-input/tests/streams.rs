// SPDX-License-Identifier: AGPL-3.0-only

//! The full path from a simulated station on this computer to the samples.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use overseer_input::stream::{
    Decoder, Event, Fault, Format, Item, NotDecoded, Output, Reader, Settings, Wait,
};
use overseer_net::{Error, Step};

const STEREO: &[u8] = include_bytes!("mp3/stereo-48k.mp3");
const MONO: &[u8] = include_bytes!("mp3/mono-24k.mp3");

const HEADERS: &str = "HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\nicy-name: Test\r\n";

/// Starts a server. `answer` gets the number of the connection and the path of
/// the request. The server ends with the program of the test.
fn server(
    answer: impl Fn(usize, &str, &mut TcpStream) + Send + 'static,
) -> (u16, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, requests) = channel();
    thread::spawn(move || {
        for (number, stream) in listener.incoming().enumerate() {
            let mut stream = stream.unwrap();
            let mut request = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            while !request.ends_with("\r\n\r\n") && reader.read_line(&mut request).unwrap() > 0 {}
            let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
            let _ = sender.send(request);
            answer(number, &path, &mut stream);
        }
    });
    (port, requests)
}

/// Sends data. The client can close the connection first.
fn send(stream: &mut TcpStream, data: impl AsRef<[u8]>) {
    let _ = stream.write_all(data.as_ref());
}

/// Puts a title after each `interval` bytes of audio.
fn with_titles(audio: &[u8], interval: usize) -> Vec<u8> {
    let mut stream = Vec::new();
    for (number, part) in audio.chunks(interval).enumerate() {
        stream.extend_from_slice(part);
        if part.len() == interval {
            let text = if number % 2 == 0 {
                format!("StreamTitle='Song {number}';")
            } else {
                String::new()
            };
            let size = text.len().div_ceil(16);
            stream.push(size as u8);
            stream.extend_from_slice(text.as_bytes());
            stream.resize(stream.len() + 16 * size - text.len(), 0);
        }
    }
    stream
}

fn settings() -> Settings {
    let mut settings = Settings::default();
    settings.network.data_limit = Duration::from_millis(500);
    settings
}

fn open(port: u16, path: &str, settings: Settings) -> Reader {
    let address = format!("http://127.0.0.1:{port}{path}");
    Reader::open(address.parse().unwrap(), settings).unwrap()
}

/// The next event.
fn next(reader: &Reader) -> Event {
    reader.next(Duration::from_secs(20)).unwrap().event
}

/// The fault of a reader that stops without a connection.
fn stopped(port: u16, path: &str) -> Fault {
    let settings = Settings {
        first_limit: Some(Duration::ZERO),
        ..settings()
    };
    let reader = open(port, path, settings);
    match next(&reader) {
        Event::Stopped(fault) => {
            let end = reader.next(Duration::from_secs(20));
            assert_eq!(end.unwrap_err(), Wait::End);
            fault
        }
        event => panic!("{event:?}"),
    }
}

/// The samples of a stream that has no fault.
fn samples(data: &[u8]) -> Vec<f32> {
    let mut decoder = Decoder::new(None);
    let mut samples = Vec::new();
    decoder.decode(data, |output| {
        if let Output::Audio(audio) = output
            && audio.interruption.is_none()
        {
            samples.extend_from_slice(audio.samples);
        }
    });
    assert!(samples.len() > 10_000);
    samples
}

#[test]
fn removes_the_titles_without_damage() {
    let (port, requests) = server(|_, _, stream| {
        send(stream, HEADERS);
        send(stream, "icy-metaint: 1000\r\nicy-br: 96\r\n\r\n");
        send(stream, with_titles(STEREO, 1000));
    });
    let reader = open(port, "/live", settings());
    let mut decoder = Decoder::new(None);
    let (mut result, mut titles, mut formats) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        match next(&reader) {
            Event::Connected(connection) => {
                assert_eq!(connection.station.name.as_deref(), Some("Test"));
                assert_eq!(connection.station.bit_rate.as_deref(), Some("96"));
                assert_eq!(connection.title_interval, Some(1000));
                assert_eq!(connection.without_data, None);
                decoder.connected(connection.declared.as_deref());
            }
            Event::Data(data) => decoder.decode(&data, |output| match output {
                Output::Format(format) => formats.push(format),
                Output::Audio(audio) if audio.interruption.is_none() => {
                    assert_eq!((audio.sample_rate, audio.channels), (48_000, 2));
                    result.extend_from_slice(audio.samples);
                }
                Output::Audio(_) => {}
                Output::Title(title) => panic!("{title:?}"),
                Output::NotDecoded(reason) => panic!("{reason}"),
            }),
            Event::Title(title) if title.text.is_empty() => {}
            Event::Title(title) => titles.push(title.title.unwrap()),
            Event::Lost(fault, _) => {
                assert_eq!(fault, Fault::Closed);
                break;
            }
            event => panic!("{event:?}"),
        }
    }
    assert!(result == samples(STEREO));
    assert_eq!(formats, [Format::Mp3]);
    assert_eq!(titles.len(), 6, "{titles:?}");
    assert_eq!(titles[1], "Song 2");
    let request = requests.recv().unwrap();
    assert!(request.contains("Icy-Metadata: 1\r\n"), "{request}");
}

#[test]
fn shows_each_interruption() {
    let (port, _requests) = server(|number, _, stream| match number {
        0 => send(stream, [HEADERS.as_bytes(), b"\r\n", STEREO].concat()),
        1 => send(stream, "HTTP/1.1 503 Service Unavailable\r\n\r\n"),
        // The same format, from a different position.
        2 => send(
            stream,
            [HEADERS.as_bytes(), b"\r\n", &STEREO[3000..]].concat(),
        ),
        // A different format, and then no more data.
        _ => {
            send(stream, [HEADERS.as_bytes(), b"\r\n", MONO].concat());
            thread::sleep(Duration::from_secs(2));
        }
    });
    let reader = open(port, "/", settings());
    let mut decoder = Decoder::new(None);
    let start = Instant::now();
    let mut log = Vec::new();
    let mut add = |text: String| {
        if log.last() != Some(&text) {
            log.push(text);
        }
    };
    let mut connections = 0;
    loop {
        match next(&reader) {
            Event::Connected(connection) => {
                connections += 1;
                match connection.without_data {
                    None => assert_eq!(connections, 1),
                    Some(time) => assert!(time >= Duration::from_secs(1) && time < start.elapsed()),
                }
                decoder.connected(connection.declared.as_deref());
            }
            Event::Data(data) => decoder.decode(&data, |output| {
                if let Output::Audio(audio) = output {
                    add(format!("{} {:?}", audio.sample_rate, audio.interruption));
                }
            }),
            Event::Lost(fault, _) => {
                let stop = fault != Fault::Closed;
                add(format!("lost: {fault:?}"));
                if stop {
                    break;
                }
            }
            Event::Failed(fault, _) => add(format!("failed: {fault:?}")),
            event => panic!("{event:?}"),
        }
    }
    let no_data = Fault::Network(Error::Timeout(Step::Data));
    assert_eq!(
        log,
        [
            "48000 Some(Start)".to_owned(),
            "48000 None".to_owned(),
            "lost: Closed".to_owned(),
            "failed: Network(Status(503))".to_owned(),
            "48000 Some(Lost)".to_owned(),
            "48000 None".to_owned(),
            "lost: Closed".to_owned(),
            "24000 Some(NewFormat)".to_owned(),
            "24000 None".to_owned(),
            format!("lost: {no_data:?}"),
        ]
    );
}

#[test]
fn reads_playlists_and_old_servers() {
    let (port, _requests) = server(|_, path, stream| match path {
        "/list.pls" => send(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: audio/x-scpls\r\n\r\n\
             [playlist]\nFile1=ftp://a/\nFile2=/missing\nFile3=next.m3u\nFile4=/never\n",
        ),
        "/next.m3u" => send(stream, "HTTP/1.1 302 Found\r\nLocation: /moved.m3u\r\n\r\n"),
        "/moved.m3u" => send(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: audio/x-mpegurl\r\n\r\n/;stream.mp3\n",
        ),
        "/;stream.mp3" => {
            send(
                stream,
                "ICY 200 OK\r\nicy-notice1:<BR>\r\ncontent-type:text/plain; x\r\n\r\n",
            );
        }
        _ => send(stream, "HTTP/1.1 404 Not Found\r\n\r\n"),
    });
    // The last answer has no data.
    assert_eq!(
        stopped(port, "/list.pls"),
        Fault::Network(Error::Status(404))
    );
    assert_eq!(stopped(port, "/next.m3u"), Fault::Closed);

    let (port, _requests) = server(|_, path, stream| match path {
        "/a.m3u" => send(stream, "HTTP/1.1 302 Found\r\nLocation: /b.m3u\r\n\r\n"),
        "/b.m3u" => send(stream, "HTTP/1.1 200 OK\r\n\r\n#EXTM3U\n/;\n"),
        _ => {
            send(stream, "ICY 200 OK\r\nicy-metaint:500\r\n\r\n");
            send(stream, with_titles(MONO, 500));
        }
    });
    let Event::Connected(connection) = next(&open(port, "/a.m3u", settings())) else {
        panic!("no connection");
    };
    assert_eq!(connection.address.path(), "/;");
    let before: Vec<_> = connection.before.iter().map(|a| a.path()).collect();
    assert_eq!(before, ["/a.m3u", "/b.m3u"]);
    assert_eq!(connection.declared, None);
}

#[test]
fn refuses_what_is_not_a_stream() {
    let (port, _requests) = server(|_, path, stream| {
        send(stream, "HTTP/1.1 200 OK\r\n");
        send(
            stream,
            match path {
                "/page" => "Content-Type: text/html\r\n\r\n<html></html>",
                "/other" => "Content-Type: audio/mpeg\r\n\r\n\n<!DOCTYPE html>",
                "/hls" => "\r\n#EXTM3U\n#EXT-X-TARGETDURATION:6\na.ts\n",
                "/empty.m3u" => "\r\n#EXTM3U\n",
                "/loop.m3u" => "\r\n#EXTM3U\nloop.m3u\nloop.m3u\nloop.m3u\n",
                "/titles" => "icy-metaint: many\r\n\r\ndata",
                _ => "\r\n",
            },
        );
    });
    for (path, fault) in [
        ("/page", Fault::NotAudio("text/html".to_owned())),
        ("/other", Fault::NotAudio("audio/mpeg".to_owned())),
        ("/hls", Fault::Hls),
        ("/empty.m3u", Fault::Playlist),
        ("/loop.m3u", Fault::Playlist),
        ("/titles", Fault::TitleInterval("many".to_owned())),
        ("/", Fault::Closed),
    ] {
        assert_eq!(stopped(port, path), fault, "{path}");
    }
}

#[test]
fn limits_a_playlist() {
    let (port, _requests) = server(|_, _, stream| {
        send(stream, "HTTP/1.1 200 OK\r\n\r\n#EXTM3U\n");
        for _ in 0..100 {
            send(stream, [b'#'; 1024]);
        }
    });
    assert_eq!(stopped(port, "/"), Fault::Playlist);
}

#[test]
fn a_slow_program_loses_no_data() {
    let data: Vec<u8> = (0..50_000_000_u32).map(|n| (n % 253) as u8).collect();
    let sent = data.clone();
    let (port, _requests) = server(move |_, _, stream| {
        send(stream, HEADERS);
        send(stream, "\r\n");
        // Large blocks fill the queue and the buffers of the system.
        send(stream, &sent);
    });
    let mut wanted = settings();
    wanted.network.data_limit = Duration::from_secs(20);
    let reader = open(port, "/", wanted);
    thread::sleep(Duration::from_secs(1));
    let mut received = Vec::new();
    let mut waited = Duration::ZERO;
    loop {
        match next(&reader) {
            Event::Data(data) => received.extend_from_slice(&data),
            Event::Waited(time) => waited += time,
            Event::Connected(_) => {}
            Event::Lost(..) => break,
            event => panic!("{event:?}"),
        }
    }
    assert!(received == data);
    assert!(waited > Duration::from_millis(100), "{waited:?}");
}

#[test]
fn a_reader_stops_quickly() {
    let (port, _requests) = server(|number, _, stream| {
        send(stream, HEADERS);
        send(stream, "\r\n");
        let end = Instant::now() + Duration::from_secs(3);
        // The first connection fills the queue, and the second one is silent.
        while number == 0 && Instant::now() < end && stream.write_all(&[1; 65536]).is_ok() {}
        send(stream, [1; 64]);
        if number == 1 {
            thread::sleep(Duration::from_secs(30));
        }
    });
    let mut wanted = settings();
    wanted.network.data_limit = Duration::from_secs(60);
    for _ in 0..2 {
        let reader = open(port, "/", wanted.clone());
        assert!(matches!(next(&reader), Event::Connected(_)));
        thread::sleep(Duration::from_millis(500));
        let start = Instant::now();
        drop(reader);
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}

#[test]
fn an_event_has_a_time_limit() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let reader = open(listener.local_addr().unwrap().port(), "/", settings());
    let result: Result<Item, Wait> = reader.next(Duration::from_millis(50));
    assert_eq!(result.unwrap_err(), Wait::Late);
}

#[test]
fn tells_which_audio_it_cannot_decode() {
    let adts = {
        let mut frame = vec![0xff, 0xf1, 0x50, 0x80, 0x19, 0x00, 0xfc];
        frame.resize(200, 0);
        frame.repeat(4)
    };
    let noise: Vec<u8> = (0..70_000_u32).map(|n| (n % 251) as u8).collect();
    for (data, declared, format, reason) in [
        (
            adts.as_slice(),
            "audio/mpeg",
            Format::Adts,
            NotDecoded::NoAacLibrary,
        ),
        (
            b"\0\0\0\x18ftypM4A ",
            "audio/mp4",
            Format::Mp4,
            NotDecoded::Format(Format::Mp4),
        ),
        (
            &noise,
            "audio/wav",
            Format::Unknown,
            NotDecoded::Format(Format::Unknown),
        ),
    ] {
        let mut decoder = Decoder::new(None);
        decoder.connected(Some(declared));
        let mut log = Vec::new();
        for part in data.chunks(1460).chain([[0; 100].as_slice()]) {
            decoder.decode(part, |output| log.push(format!("{output:?}")));
        }
        assert_eq!(
            log,
            [
                format!("{:?}", Output::Format(format)),
                format!("{:?}", Output::NotDecoded(reason))
            ]
        );
    }
}

/// The search does not find this format, but the decoder does.
#[test]
fn decodes_a_free_bit_rate() {
    let data = include_bytes!("mp3/free-44k.mp3");
    let mut decoder = Decoder::new(None);
    decoder.connected(Some("audio/mpeg"));
    let mut count = 0;
    for part in data.repeat(6).chunks(1460) {
        decoder.decode(part, |output| {
            if let Output::Audio(audio) = output
                && audio.interruption.is_none()
            {
                assert_eq!((audio.sample_rate, audio.bit_rate), (44_100, None));
                count += 1;
            }
        });
    }
    assert!(count > 100, "{count}");
}
