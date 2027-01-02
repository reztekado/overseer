// SPDX-License-Identifier: AGPL-3.0-only

//! The thread that reads a station.

use std::fmt;
use std::net::SocketAddr;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use overseer_net::{Address, Bytes, Client, Error, Response, Stop, Times};

use super::playlist::{self, Playlist, is_playlist, media_type};
use super::titles::{Part, Splitter, Title};

/// The queue between the reader and the program. At 320 kbit/s and with the
/// usual blocks of 1400 bytes, this is 17 s. The largest block has 64 kB.
const QUEUE: usize = 500;

/// The largest playlist, in bytes.
const PLAYLIST: usize = 64 * 1024;

/// This number of bytes is sufficient to recognize a playlist or a page.
const START: usize = 64;

/// A playlist can contain the address of a different playlist.
const PLAYLIST_DEPTH: usize = 3;

/// The largest number of requests for one attempt, without the redirects.
const REQUESTS: usize = 20;

/// The times between two attempts. The last one repeats.
const DELAYS: [Duration; 6] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(16),
    Duration::from_secs(30),
];

/// After this time, a connection was good, and the next delay is the shortest.
const GOOD: Duration = Duration::from_secs(30);

/// The settings of a [`Reader`].
#[derive(Clone, Debug)]
pub struct Settings {
    /// The settings of the connections.
    pub network: overseer_net::Settings,
    /// The reader stops if there is no first connection after this time. After
    /// the first connection, it continues without an end. `None` is no limit.
    pub first_limit: Option<Duration>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            network: overseer_net::Settings::default(),
            first_limit: Some(Duration::from_secs(30)),
        }
    }
}

/// The reason why there is no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The network or the server has an error.
    Network(Error),
    /// The server closed the connection. A live stream has no end.
    Closed,
    /// The address gives a page, and not audio. The value is its type.
    NotAudio(String),
    /// The playlist has no address, or too many steps.
    Playlist,
    /// The address is an HLS stream. overseer does not support it yet.
    Hls,
    /// The server gives an incorrect distance between the titles. Without it,
    /// the audio cannot be separated.
    TitleInterval(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(error) => error.fmt(f),
            Self::Closed => f.write_str("the server closed the connection"),
            Self::NotAudio(kind) => write!(f, "the address gives no audio, but {kind}"),
            Self::Playlist => f.write_str("the playlist has no correct address"),
            Self::Hls => {
                f.write_str("the address is an HLS stream, which overseer cannot read yet")
            }
            Self::TitleInterval(value) => {
                write!(
                    f,
                    "the server gives an incorrect distance between the titles: {value}"
                )
            }
        }
    }
}

impl std::error::Error for Fault {}

/// What the server tells about the station. The texts are safe to show, but they
/// are not checked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Station {
    /// The name.
    pub name: Option<String>,
    /// A description.
    pub description: Option<String>,
    /// The type of music or programme.
    pub genre: Option<String>,
    /// The web page.
    pub url: Option<String>,
    /// The bit rate in kbit/s.
    pub bit_rate: Option<String>,
    /// More data about the audio, for example `samplerate=44100`.
    pub audio: Option<String>,
    /// The name of the server program.
    pub server: Option<String>,
}

/// A new connection.
#[derive(Clone, Debug)]
pub struct Connection {
    /// The address that gives the audio.
    pub address: Address,
    /// The addresses before it, in their sequence: playlists and redirects.
    pub before: Vec<Address>,
    /// The numeric address of the server, or of the proxy.
    pub peer: SocketAddr,
    /// The duration of each step of the last request.
    pub times: Times,
    /// The type of the data that the server declares.
    pub declared: Option<String>,
    /// The number of audio bytes between two blocks with titles.
    pub title_interval: Option<usize>,
    /// What the server tells about the station.
    pub station: Station,
    /// The time without data before this connection, or `None` for the first
    /// one. The missing audio is not exactly the same: many servers first send
    /// some seconds from the past.
    pub without_data: Option<Duration>,
}

/// What occurred in the stream.
#[derive(Clone, Debug)]
pub enum Event {
    /// There is a new connection. Data is missing before it, but not for the
    /// first one.
    Connected(Box<Connection>),
    /// Audio data, without the titles.
    Data(Bytes),
    /// The station sent a title. It belongs to the position between the audio
    /// data before and after it. Many stations repeat the same title.
    Title(Title),
    /// There is a block that is not a usual title. The audio is possibly damaged.
    UnknownBlock,
    /// An attempt to connect failed. The next one starts after this time.
    Failed(Fault, Duration),
    /// The connection ended. The next attempt starts after this time.
    Lost(Fault, Duration),
    /// The program did not read the queue for this time, and the reader had to
    /// wait. No data is missing, but the times of the data are not those of the
    /// server.
    Waited(Duration),
    /// The reader stopped, and there are no more events.
    Stopped(Fault),
}

/// An event with its time.
#[derive(Clone, Debug)]
pub struct Item {
    /// The moment when the event occurred.
    pub at: Instant,
    /// The event.
    pub event: Event,
}

/// The reason why [`Reader::next`] has no event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// There was no event in the permitted time.
    Late,
    /// The reader stopped.
    End,
}

/// Reads a station until the drop.
#[derive(Debug)]
pub struct Reader {
    /// Always has a value, until the drop.
    queue: Option<Receiver<Item>>,
    stop: Stop,
    thread: Option<JoinHandle<()>>,
}

impl Reader {
    /// Starts a thread that reads this address. It can be the address of the
    /// stream, or of an M3U or PLS playlist.
    pub fn open(address: Address, settings: Settings) -> Result<Self, Error> {
        let stop = Stop::default();
        let client = Client::new(settings.network, stop.clone())?;
        let (sender, queue) = sync_channel(QUEUE);
        let task = Task {
            client,
            address,
            first_limit: settings.first_limit,
            queue: sender,
            last_data: None,
        };
        let thread = std::thread::Builder::new()
            .name("stream".to_owned())
            .spawn(move || task.run())
            .map_err(|error| Error::System(error.to_string()))?;
        Ok(Self {
            queue: Some(queue),
            stop,
            thread: Some(thread),
        })
    }

    /// Waits for the next event, but not longer than the limit.
    pub fn next(&self, limit: Duration) -> Result<Item, Wait> {
        let queue = self.queue.as_ref().ok_or(Wait::End)?;
        queue.recv_timeout(limit).map_err(|error| match error {
            RecvTimeoutError::Timeout => Wait::Late,
            RecvTimeoutError::Disconnected => Wait::End,
        })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.stop();
        // A thread that waits for the queue continues without it.
        drop(self.queue.take());
        if let Some(thread) = self.thread.take() {
            // The thread has no result. A panic was already shown.
            let _ = thread.join();
        }
    }
}

/// The reason why the thread stops.
struct End;

struct Task {
    client: Client,
    address: Address,
    first_limit: Option<Duration>,
    queue: SyncSender<Item>,
    /// The time of the last data, of all the connections.
    last_data: Option<Instant>,
}

/// An open stream, with its first data.
struct Stream<'a> {
    response: Response<'a>,
    first: Bytes,
    splitter: Splitter,
    connection: Box<Connection>,
}

impl Task {
    fn run(mut self) {
        // The program stopped the reader, or the error was sent.
        let _ = self.read();
    }

    fn read(&mut self) -> Result<(), End> {
        let start = Instant::now();
        let mut attempt = 0;
        let mut connected = false;
        loop {
            let result = {
                let Self {
                    client, address, ..
                } = self;
                find(client, address)
            };
            let delay = DELAYS[attempt.min(DELAYS.len() - 1)];
            attempt += 1;
            match result {
                Ok(stream) => {
                    connected = true;
                    let connection_start = Instant::now();
                    let Stream {
                        response,
                        first,
                        splitter,
                        mut connection,
                    } = stream;
                    connection.without_data = self.last_data.map(|last| last.elapsed());
                    let (queue, last_data) = (&self.queue, &mut self.last_data);
                    send(queue, Event::Connected(connection))?;
                    let fault = copy(queue, last_data, response, first, splitter)?;
                    if fault == Fault::Network(Error::Stopped) {
                        return Err(End);
                    }
                    let mut delay = delay;
                    if connection_start.elapsed() >= GOOD {
                        delay = DELAYS[0];
                        attempt = 1;
                    }
                    send(queue, Event::Lost(fault, delay))?;
                    self.client.sleep(delay).map_err(|_| End)?;
                }
                Err(Fault::Network(Error::Stopped)) => return Err(End),
                Err(fault) => {
                    let late = self
                        .first_limit
                        .is_some_and(|limit| start.elapsed() + delay > limit);
                    // A different attempt cannot change these results.
                    let constant = matches!(fault, Fault::Hls);
                    if !connected && (late || constant) {
                        return send(&self.queue, Event::Stopped(fault));
                    }
                    send(&self.queue, Event::Failed(fault, delay))?;
                    self.client.sleep(delay).map_err(|_| End)?;
                }
            }
        }
    }
}

/// Puts an event in the queue. If the queue is full, it waits. The server then
/// keeps the data for some time, and ends the connection if this is too long.
fn send(queue: &SyncSender<Item>, event: Event) -> Result<(), End> {
    let at = Instant::now();
    match queue.try_send(Item { at, event }) {
        Ok(()) => Ok(()),
        Err(TrySendError::Disconnected(_)) => Err(End),
        Err(TrySendError::Full(item)) => {
            queue.send(item).map_err(|_| End)?;
            let event = Event::Waited(at.elapsed());
            let at = Instant::now();
            queue.send(Item { at, event }).map_err(|_| End)
        }
    }
}

/// Copies the data to the queue, until the connection ends.
fn copy(
    queue: &SyncSender<Item>,
    last_data: &mut Option<Instant>,
    mut response: Response<'_>,
    first: Bytes,
    mut splitter: Splitter,
) -> Result<Fault, End> {
    let mut data = first;
    loop {
        *last_data = Some(Instant::now());
        while let Some(part) = splitter.next(&mut data) {
            let event = match part {
                Part::Audio(data) => Event::Data(data),
                Part::Title(title) => Event::Title(title),
                Part::Unknown => Event::UnknownBlock,
            };
            send(queue, event)?;
        }
        data = match response.read() {
            Ok(Some(data)) => data,
            Ok(None) => return Ok(Fault::Closed),
            Err(error) => return Ok(Fault::Network(error)),
        };
    }
}

/// Finds the stream. Reads the playlists, and tries each of their addresses.
fn find<'a>(client: &'a Client, address: &Address) -> Result<Stream<'a>, Fault> {
    /// An address that gets an attempt, and the playlists before it.
    struct Candidate {
        address: Address,
        before: Vec<Address>,
        depth: usize,
    }
    // The last one is the next.
    let mut candidates = vec![Candidate {
        address: address.clone(),
        before: Vec::new(),
        depth: 0,
    }];
    let mut first_fault = None;
    for _ in 0..REQUESTS {
        let Some(Candidate {
            address,
            before,
            depth,
        }) = candidates.pop()
        else {
            break;
        };
        match open(client, &address, before) {
            Ok(Opened::Stream(stream)) => return Ok(*stream),
            Ok(Opened::Playlist(addresses, before)) if depth < PLAYLIST_DEPTH => {
                // The sequence of the playlist is from the best to the last.
                for address in addresses.into_iter().rev() {
                    candidates.push(Candidate {
                        address,
                        before: before.clone(),
                        depth: depth + 1,
                    });
                }
            }
            Ok(Opened::Playlist(..)) => {
                first_fault.get_or_insert(Fault::Playlist);
            }
            Err(Fault::Network(Error::Stopped)) => return Err(Fault::Network(Error::Stopped)),
            Err(fault) => {
                first_fault.get_or_insert(fault);
            }
        }
    }
    Err(first_fault.unwrap_or(Fault::Playlist))
}

enum Opened<'a> {
    Stream(Box<Stream<'a>>),
    /// The correct addresses of a playlist, and all the addresses before them.
    Playlist(Vec<Address>, Vec<Address>),
}

fn open<'a>(
    client: &'a Client,
    address: &Address,
    mut before: Vec<Address>,
) -> Result<Opened<'a>, Fault> {
    let mut response = client
        .get(address, &[("icy-metadata", "1")])
        .map_err(Fault::Network)?;
    let declared = response.header("content-type");
    let mut first = response
        .read()
        .map_err(Fault::Network)?
        .ok_or(Fault::Closed)?;
    // The first block can be very short.
    while first.len() < START
        && let Some(more) = response.read().map_err(Fault::Network)?
    {
        first = Bytes::from([first, more].concat());
    }
    before.extend_from_slice(response.redirects());
    let address = response.address().clone();

    if is_playlist(&first, declared.as_deref(), address.path()) {
        let data = read_playlist(&mut response, &first)?;
        return match playlist::read(&data) {
            Playlist::Hls => Err(Fault::Hls),
            Playlist::Addresses(addresses) => {
                let addresses = addresses
                    .iter()
                    .filter_map(|next| address.join(next).ok())
                    .collect();
                before.push(address);
                Ok(Opened::Playlist(addresses, before))
            }
        };
    }
    let text = declared
        .as_deref()
        .is_some_and(|declared| media_type(declared).starts_with("text/"));
    if text || first.trim_ascii_start().starts_with(b"<") {
        let kind = declared.unwrap_or_else(|| "a page".to_owned());
        return Err(Fault::NotAudio(kind));
    }

    let interval = response.header("icy-metaint");
    let splitter = Splitter::new(interval.as_deref())
        .ok_or_else(|| Fault::TitleInterval(interval.unwrap_or_default()))?;
    let connection = Box::new(Connection {
        address,
        before,
        peer: response.peer(),
        times: response.times(),
        declared,
        title_interval: splitter.interval(),
        station: Station {
            name: response.header("icy-name"),
            description: response.header("icy-description"),
            genre: response.header("icy-genre"),
            url: response.header("icy-url"),
            bit_rate: response.header("icy-br"),
            audio: response.header("ice-audio-info"),
            server: response.header("server"),
        },
        without_data: None,
    });
    Ok(Opened::Stream(Box::new(Stream {
        response,
        first,
        splitter,
        connection,
    })))
}

fn read_playlist(response: &mut Response<'_>, first: &[u8]) -> Result<Vec<u8>, Fault> {
    let start = Instant::now();
    let mut data = first.to_vec();
    // A server can send a playlist very slowly, but not without an end.
    while data.len() <= PLAYLIST && start.elapsed() < DELAYS[4] {
        match response.read().map_err(Fault::Network)? {
            Some(more) => data.extend_from_slice(&more),
            None => return Ok(data),
        }
    }
    Err(Fault::Playlist)
}
