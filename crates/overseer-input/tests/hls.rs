// SPDX-License-Identifier: AGPL-3.0-only

//! HLS stations on this computer, with their usual faults.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use overseer_input::stream::{
    Connection, Decoder, Event, Fault, Interruption, Output, Problem, Reader, Segment, Settings,
    variants,
};
use overseer_net::{Address, Error, Stop};

const AUDIO: &[u8] = include_bytes!("mp3/stereo-48k.mp3");

const OK: &str = "HTTP/1.1 200 OK\r\n\r\n";

/// The answers for one path. The last one repeats.
type Answers = VecDeque<Vec<u8>>;

/// A server with different answers for each path.
#[derive(Clone, Default)]
struct Server {
    answers: Arc<Mutex<Vec<(String, Answers)>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn add(&self, path: &str, answers: &[&[u8]]) -> &Self {
        let answers = answers.iter().map(|answer| answer.to_vec()).collect();
        let mut all = self.answers.lock().unwrap();
        all.push((path.to_owned(), answers));
        self
    }

    /// Adds an answer without a fault.
    fn file(&self, path: &str, data: &[u8]) -> &Self {
        self.add(path, &[&[OK.as_bytes(), data].concat()])
    }

    fn lists(&self, path: &str, lists: &[String]) -> &Self {
        let answers: Vec<_> = lists.iter().map(|list| format!("{OK}{list}")).collect();
        let answers: Vec<_> = answers.iter().map(|answer| answer.as_bytes()).collect();
        self.add(path, &answers)
    }

    fn answer(&self, path: &str) -> Vec<u8> {
        let mut answers = self.answers.lock().unwrap();
        match answers.iter_mut().find(|(known, _)| known == path) {
            Some((_, answers)) if answers.len() > 1 => answers.pop_front().unwrap(),
            Some((_, answers)) => answers[0].clone(),
            None => b"HTTP/1.1 404 Not Found\r\n\r\n".to_vec(),
        }
    }

    /// Replaces the answers for one path.
    fn replace(&self, path: &str, list: &str) {
        self.answers
            .lock()
            .unwrap()
            .retain(|(known, _)| known != path);
        self.lists(path, &[list.to_owned()]);
    }

    /// Starts the server, and reads the station.
    fn open(&self, path: &str, settings: Settings) -> Reader {
        Reader::open(self.start(path), settings).unwrap()
    }

    /// Starts the server, and gives the address of this path.
    fn start(&self, path: &str) -> Address {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = self.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut request = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                while !request.ends_with("\r\n\r\n") && reader.read_line(&mut request).unwrap() > 0
                {
                }
                let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                server.requests.lock().unwrap().push(request);
                let _ = stream.write_all(&server.answer(&path));
            }
        });
        let address = format!("http://127.0.0.1:{port}{path}");
        address.parse().unwrap()
    }
}

/// Makes a media playlist with the segments `/0`, `/1` and so on.
fn list(first: usize, count: usize, end: &str) -> String {
    let head = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{first}\n");
    let part = |number| format!("#EXTINF:1,Text\n{number}\n");
    head + &(first..first + count).map(part).collect::<String>() + end
}

/// What the program gets.
#[derive(Default)]
struct Found {
    connection: Option<Box<Connection>>,
    segments: Vec<Segment>,
    problems: Vec<Problem>,
    titles: Vec<String>,
    data: Vec<u8>,
    samples: Vec<f32>,
    log: Vec<Option<Interruption>>,
    /// The fault at the end.
    fault: Option<Fault>,
}

impl Found {
    fn add(&mut self, output: Output<'_>) {
        if let Output::Audio(audio) = output {
            if self.log.last() != Some(&audio.interruption) {
                self.log.push(audio.interruption);
            }
            if audio.interruption.is_none() {
                self.samples.extend_from_slice(audio.samples);
            }
        }
    }

    fn numbers(&self) -> Vec<u64> {
        self.segments.iter().map(|segment| segment.number).collect()
    }
}

/// Reads until the first connection ends.
fn read(reader: &Reader) -> Found {
    let mut found = Found::default();
    let mut decoder = Decoder::new(None);
    loop {
        match reader.next(Duration::from_secs(30)).unwrap().event {
            Event::Connected(connection) => {
                decoder.connected(connection.declared.as_deref());
                found.connection = Some(connection);
            }
            Event::Segment(segment) => {
                decoder.segment(&segment, |output| found.add(output));
                found.segments.push(*segment);
            }
            Event::Data(data) => {
                decoder.decode(&data, |output| found.add(output));
                found.data.extend_from_slice(&data);
            }
            Event::Title(title) => found.titles.extend(title.title),
            Event::Problem(problem) => found.problems.push(problem),
            Event::Lost(fault, _) | Event::Stopped(fault) => {
                decoder.finish(|output| found.add(output));
                found.fault = Some(fault);
                return found;
            }
            event => panic!("{event:?}"),
        }
    }
}

/// The samples of the audio without HLS.
fn direct(data: &[u8]) -> Vec<f32> {
    let mut found = Found::default();
    let mut decoder = Decoder::new(None);
    decoder.decode(data, |output| found.add(output));
    decoder.finish(|output| found.add(output));
    assert!(found.samples.len() > 10_000);
    found.samples
}

/// Divides the audio into segments, not at the start of a frame.
fn segments(count: usize) -> Vec<&'static [u8]> {
    AUDIO.chunks(AUDIO.len().div_ceil(count)).collect()
}

const START: Option<Interruption> = Some(Interruption::Start);
const LOST: Option<Interruption> = Some(Interruption::Lost);

/// A master playlist, then a recording with tags and initial data.
#[test]
fn reads_a_recording() {
    let server = Server::default();
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=64000\nlow.m3u8\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=96000,CODECS=\"mp4a.40.34\"\nx/missing.m3u8\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=96000,CODECS=\"mp4a.40.34\"\nx/high.m3u8\n";
    server.file("/live", master.as_bytes());
    server.file("/x/high.m3u8", list(7, 3, "#EXT-X-ENDLIST\n").as_bytes());
    // Each segment has a time, and the first one also has a title.
    let parts = segments(3);
    for (number, part) in parts.iter().enumerate() {
        let time = (90_000 + number as u64 * 45_000).to_be_bytes();
        let mut tag = b"PRIV\0\0\0\x35\0\0com.apple.streaming.transportStreamTimestamp\0".to_vec();
        tag.extend(time);
        if number == 0 {
            tag.extend(b"TIT2\0\0\0\x05\0\0\x03Song");
        }
        let data = [
            b"ID3\x04\0\0\0\0\0".as_slice(),
            &[tag.len() as u8],
            &tag,
            part,
        ]
        .concat();
        server.file(&format!("/x/{}", number + 7), &data);
    }
    let found = read(&server.open("/live", Settings::default()));
    assert_eq!(found.fault, Some(Fault::Ended));
    assert_eq!(found.numbers(), [7, 8, 9]);
    assert_eq!(found.titles, ["Song"]);
    assert_eq!(found.segments[1].title.as_deref(), Some("Text"));
    let times: Vec<_> = found.segments.iter().map(|segment| segment.time).collect();
    assert_eq!(times, [Some(1.0), Some(1.5), Some(2.0)]);
    assert!(found.data == AUDIO);
    let connection = found.connection.unwrap();
    assert_eq!(connection.address.path(), "/x/high.m3u8");
    let hls = connection.hls.unwrap();
    assert_eq!((hls.variants.len(), hls.selected), (3, Some(2)));
    assert!(hls.recording);

    let settings = Settings {
        largest_bit_rate: Some(64_000),
        first_limit: Some(Duration::ZERO),
        ..Settings::default()
    };
    let found = read(&server.open("/live", settings));
    assert_eq!(found.fault, Some(Fault::Network(Error::Status(404))));
}

/// The user selects a version that the reader does not select itself.
#[test]
fn reads_the_selected_version() {
    let server = Server::default();
    let master = |key: u32| {
        format!(
            "#EXTM3U\n\
             #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"One\",DEFAULT=YES,URI=\"one?{key}\"\n\
             #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Two\",LANGUAGE=\"pt\",URI=\"two?{key}\"\n\
             #EXT-X-STREAM-INF:BANDWIDTH=128000,AUDIO=\"a\"\none?{key}\n\
             #EXT-X-STREAM-INF:BANDWIDTH=64000\nlow?{key}\n"
        )
    };
    // The addresses change with each request.
    server.lists("/live", &[master(1), master(2), master(3), master(4)]);
    for path in ["/two?2", "/low?3"] {
        server.lists(path, &[list(0, 1, "#EXT-X-ENDLIST\n")]);
    }
    server.file("/0", AUDIO);
    let address = server.start("/live");
    let network = overseer_net::Settings::default();
    let list = variants(&address, network, Stop::default()).unwrap();
    let names: Vec<_> = list
        .iter()
        .map(|variant| (variant.audio_name.as_deref(), variant.bit_rate))
        .collect();
    let expected = [
        (Some("One"), 128_000),
        (Some("Two"), 128_000),
        (None, 64_000),
    ];
    assert_eq!(names, expected);
    assert_eq!(list[1].language.as_deref(), Some("pt"));

    let open = |index: usize, bit_rate| {
        let mut variant = list[index].clone();
        variant.bit_rate = bit_rate;
        let settings = Settings {
            variant: Some(variant),
            first_limit: Some(Duration::ZERO),
            ..Settings::default()
        };
        read(&Reader::open(address.clone(), settings).unwrap())
    };
    for (index, path) in [(1, "/two?2"), (2, "/low?3")] {
        let found = open(index, list[index].bit_rate);
        assert_eq!(found.fault, Some(Fault::Ended));
        let connection = found.connection.unwrap();
        assert_eq!(
            connection.address.to_string(),
            address.join(path).unwrap().to_string()
        );
        assert_eq!(connection.hls.unwrap().selected, Some(index));
    }

    // The station does not have this version any more.
    server.replace(
        "/live",
        &master(5).replace("two", "new").replace("Two", "New"),
    );
    assert_eq!(open(1, 128_000).fault, Some(Fault::NoVariant));

    // An address without versions.
    server.lists("/one", &[self::list(0, 1, "#EXT-X-ENDLIST\n")]);
    let network = overseer_net::Settings::default();
    let one = variants(&address.join("/one").unwrap(), network, Stop::default());
    assert_eq!(one, Ok(Vec::new()));
}

#[test]
fn follows_a_live_stream() {
    let server = Server::default();
    let parts = segments(6);
    for (number, part) in parts.iter().enumerate() {
        server.file(&format!("/{number}"), part);
    }
    let lists = [
        list(0, 4, ""),
        // No change, and then an old copy.
        list(0, 4, ""),
        list(0, 3, ""),
        list(1, 4, ""),
        list(2, 4, "#EXT-X-ENDLIST\n"),
    ];
    server.lists("/live", &lists);
    let found = read(&server.open("/live", Settings::default()));
    assert_eq!(found.fault, Some(Fault::Ended));
    // The first segment is too far from the end.
    assert_eq!(found.numbers(), [1, 2, 3, 4, 5]);
    assert!(found.segments.iter().all(|segment| !segment.interrupted));
    assert!(found.data == parts[1..].concat());
    assert!(found.samples == direct(&parts[1..].concat()));
    assert_eq!(found.log, [START, None]);
    assert!(
        found
            .problems
            .iter()
            .all(|problem| matches!(problem, Problem::Late(_))),
        "{:?}",
        found.problems
    );
}

/// The server closes the connection in the middle of a segment. The next attempt
/// continues at the same byte.
#[test]
fn an_interrupted_segment_loses_no_data() {
    let server = Server::default();
    let parts = segments(3);
    let length = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        parts[1].len()
    );
    let half = [length.as_bytes(), &parts[1][..parts[1].len() / 2]].concat();
    server.lists("/live", &[list(0, 3, "#EXT-X-ENDLIST\n")]);
    server.file("/0", parts[0]).file("/2", parts[2]);
    server.add("/1", &[&half, &[OK.as_bytes(), parts[1]].concat()]);
    let found = read(&server.open("/live", Settings::default()));
    assert!(found.data == AUDIO);
    assert_eq!(found.numbers(), [0, 1, 2]);
    assert_eq!(found.log, [START, None]);
    assert!(
        matches!(
            found.problems.as_slice(),
            [Problem::Segment {
                number: 1,
                again: true,
                ..
            }]
        ),
        "{:?}",
        found.problems
    );
}

#[test]
fn shows_each_missing_segment() {
    let server = Server::default();
    let parts = segments(6);
    for number in [0, 1, 3, 5] {
        server.file(&format!("/{number}"), parts[number]);
    }
    // The segment 2 has an error, and the segment 4 is never in the playlist.
    let lists = [list(0, 4, ""), list(5, 1, "#EXT-X-ENDLIST\n")];
    server.lists("/live", &lists);
    let found = read(&server.open("/live", Settings::default()));
    assert_eq!(found.numbers(), [1, 3, 5]);
    let interrupted: Vec<_> = found.segments.iter().map(|s| s.interrupted).collect();
    assert_eq!(interrupted, [false, true, true]);
    // MP3 frames use data from the frames before them, so that the first ones
    // after a loss are also damaged.
    let damaged = Some(Interruption::Damaged);
    let log: Vec<_> = found.log.iter().filter(|log| **log != damaged).collect();
    assert_eq!(log, [&START, &None, &LOST, &None, &LOST, &None]);
    let segment = |again| Problem::Segment {
        number: 2,
        fault: Fault::Network(Error::Status(404)),
        again,
    };
    assert_eq!(
        found.problems,
        [
            segment(true),
            segment(true),
            segment(false),
            Problem::Missed(1)
        ]
    );
}

#[test]
fn reads_parts_of_a_file() {
    let list = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MAP:URI=\"file\",BYTERANGE=\"500@0\"\n\
         #EXTINF:1,\n#EXT-X-BYTERANGE:1000@500\nfile\n\
         #EXTINF:1,\n#EXT-X-BYTERANGE:{}\nfile\n#EXT-X-ENDLIST\n",
        AUDIO.len() - 1500
    );
    // One server ignores the range, and the other one obeys it.
    let server = Server::default();
    server.file("/live", list.as_bytes()).file("/file", AUDIO);
    let found = read(&server.open("/live", Settings::default()));
    assert!(found.data == AUDIO);
    let requests = server.requests.lock().unwrap().join("");
    assert!(requests.contains("Range: bytes=500-1499\r\n"), "{requests}");

    let server = Server::default();
    let part = |range: std::ops::Range<usize>| {
        let head = "HTTP/1.1 206 Partial Content\r\n\r\n";
        [head.as_bytes(), &AUDIO[range]].concat()
    };
    let parts = [part(0..500), part(500..1500), part(1500..AUDIO.len())];
    let parts: Vec<_> = parts.iter().map(Vec::as_slice).collect();
    server.file("/live", list.as_bytes()).add("/file", &parts);
    let found = read(&server.open("/live", Settings::default()));
    assert!(found.data == AUDIO);
}

#[test]
fn finds_a_station_that_stops_or_starts_again() {
    let server = Server::default();
    for (number, part) in segments(3).iter().enumerate() {
        server.file(&format!("/{}", number + 50), part);
    }
    server.lists("/stops", &[list(50, 3, "")]);
    server.lists("/restarts", &[list(50, 3, ""), list(0, 2, "")]);
    let found = read(&server.open("/restarts", Settings::default()));
    assert_eq!(found.fault, Some(Fault::Restarted));
    assert_eq!(found.numbers(), [50, 51, 52]);
    let found = read(&server.open("/stops", Settings::default()));
    assert_eq!(found.fault, Some(Fault::NoSegments));
    assert!(
        matches!(found.problems.as_slice(), [Problem::Late(time)]
            if *time > Duration::from_millis(1500) && *time < Duration::from_secs(5)),
        "{:?}",
        found.problems
    );
}

#[test]
fn refuses_what_it_cannot_read() {
    let server = Server::default();
    let key = "#EXT-X-KEY:METHOD=AES-128,URI=\"key\"\n";
    let encrypted = list(0, 1, "#EXT-X-ENDLIST\n").replace("#EXTINF", &format!("{key}#EXTINF"));
    server.file("/encrypted", encrypted.as_bytes());
    server.file("/damaged", b"#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:1,\na\n");
    server.file("/loop", b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\n/loop\n");
    for (path, fault) in [
        ("/encrypted", Fault::Encrypted),
        ("/damaged", Fault::Playlist),
        ("/loop", Fault::Playlist),
    ] {
        let settings = Settings {
            first_limit: Some(Duration::ZERO),
            ..Settings::default()
        };
        let found = read(&server.open(path, settings));
        assert_eq!(found.fault, Some(fault), "{path}");
    }
}
