// SPDX-License-Identifier: AGPL-3.0-only

//! The tests with a real JACK server and a virtual sound card, and with the JACK
//! interface of PipeWire.
//!
//! Use `cargo xtask test-jack`, which starts servers only for the test.

#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ::jack as api;
use overseer_sound::jack::Jack;
use overseer_sound::simulated::sample;
use overseer_sound::{
    Block, Encoding, End, Error, Event, InputRequest, InputStream, LossCause, PathState,
    SoundSystem,
};

/// The program of the test that supplies the known samples.
const PLAYER: &str = "known";
const PLAYER_CHANNELS: usize = 2;

#[test]
#[ignore = "use cargo xtask test-jack"]
fn jack_server() {
    let rate_hz = variable("OVERSEER_TEST_RATE").parse().unwrap();
    let system = Jack::new().unwrap();
    let player = Player::start(rate_hz);

    lists_the_devices(&system, rate_hz);
    refuses_an_incorrect_request(&system, rate_hz);
    gives_identical_samples(&system, rate_hz);
    finds_a_different_source(&system, &player, rate_hz);
    finds_a_loss(&system, &player, rate_hz);
    finds_the_quick_mode(&system, rate_hz);
    finds_a_disconnection(&system, &player, rate_hz);
    finds_the_end_of_the_program(&system, player, rate_hz);

    let mut stream = system.open_input(&request("system", rate_hz)).unwrap();
    assert_eq!(stream.actual().path, PathState::Direct);
    read_until(&mut stream, Event::Samples);
    stop_the_server();
    read_until(&mut stream, Event::Ended(End::Stopped));
    drop(stream);
    assert!(matches!(
        system.devices(),
        Err(Error::SystemNotAvailable { .. })
    ));
}

#[test]
#[ignore = "use cargo xtask test-jack"]
fn interface_of_pipewire() {
    let rate_hz = 48_000;
    let system = Jack::new().unwrap();
    let player = Player::start(rate_hz);
    gives_identical_samples(&system, rate_hz);

    let mut stream = system.open_input(&request(PLAYER, rate_hz)).unwrap();
    read_until(&mut stream, Event::Samples);
    force_rate("96000");
    read_until(&mut stream, Event::Ended(End::RateChanged(96_000)));
    drop(stream);
    force_rate("0");
    finds_the_end_of_the_program(&system, player, rate_hz);

    let player = Player::start(rate_hz);
    let mut stream = system.open_input(&request(PLAYER, rate_hz)).unwrap();
    read_until(&mut stream, Event::Samples);
    stop_the_server();
    read_until(&mut stream, Event::Ended(End::Stopped));
    drop(player);
}

fn lists_the_devices(system: &Jack, rate_hz: u32) {
    let devices = system.devices().unwrap();
    println!("{devices:#?}");
    for (name, channels) in [
        ("system", 2),
        ("system:capture_1", 1),
        ("system:capture_2", 1),
        ("known", 2),
        ("known:out_2", 1),
    ] {
        let device = devices.iter().find(|device| device.name == name).unwrap();
        assert_eq!(device.channels, channels);
        assert_eq!(device.rates_hz, [rate_hz]);
        assert_eq!(device.address().to_string(), format!("audio:jack:{name}"));
    }
}

fn refuses_an_incorrect_request(system: &Jack, rate_hz: u32) {
    assert_eq!(
        system
            .open_input(&request("system:x", rate_hz))
            .unwrap_err(),
        Error::DeviceNotFound("system:x".to_owned())
    );
    assert_eq!(
        system.open_input(&request("system", 44_100)).unwrap_err(),
        Error::Rate {
            requested: 44_100,
            available: vec![rate_hz]
        }
    );
    let mut many = request("system:capture_1", rate_hz);
    many.channels = 2;
    assert_eq!(
        system.open_input(&many).unwrap_err(),
        Error::Channels {
            requested: 2,
            available: 1
        }
    );
}

/// The samples of a different program. They must be equal, and in the correct
/// channel, but the path is not the one of a sound card.
fn gives_identical_samples(system: &Jack, rate_hz: u32) {
    let frames = u64::from(2 * rate_hz);
    let positions: HashMap<_, _> = (0..u64::from(30 * rate_hz))
        .map(|n| ([0, 1].map(|channel| known(n, channel).to_bits()), n))
        .collect();
    // The computer of the test can be too slow. JACK then tells a loss.
    for _ in 0..3 {
        let mut stream = system.open_input(&request(PLAYER, rate_hz)).unwrap();
        println!("{:?}", stream.actual());
        assert_eq!(stream.actual().rate_hz, rate_hz);
        assert_eq!(stream.actual().path, PathState::SystemMixer);
        if compare(&mut stream, &positions, frames) {
            println!("{rate_hz} Hz: all of {frames} frames are identical");
            return;
        }
    }
    panic!("the computer is too slow for this test");
}

/// The result is false if JACK told a loss.
fn compare(stream: &mut InputStream, positions: &HashMap<[u32; 2], u64>, frames: u64) -> bool {
    let mut block = Block::default();
    let mut next = None;
    let mut compared = 0;
    let limit = Instant::now() + Duration::from_secs(20);
    while compared < frames {
        assert!(Instant::now() < limit, "only {compared} frames");
        match stream.read(&mut block, Duration::from_secs(5)) {
            Event::Samples => {}
            Event::Lost(loss) => {
                println!("{loss:?}");
                return false;
            }
            event => panic!("{event:?}"),
        }
        for words in block.words().as_chunks::<PLAYER_CHANNELS>().0 {
            // The first samples can be zero, before the ports are connected.
            let Some(expected) = next.or_else(|| positions.get(words).copied()) else {
                assert_eq!(*words, [0; 2]);
                continue;
            };
            assert_eq!(
                *words,
                [0, 1].map(|channel| known(expected, channel).to_bits())
            );
            next = Some(expected + 1);
            compared += 1;
        }
    }
    true
}

fn finds_a_different_source(system: &Jack, player: &Player, rate_hz: u32) {
    let mut stream = system
        .open_input(&request("system:capture_1", rate_hz))
        .unwrap();
    assert_eq!(stream.actual().path, PathState::Direct);
    let client = player.client.as_client();
    client
        .connect_ports_by_name("known:out_1", "overseer:in_1")
        .unwrap();
    read_until(&mut stream, Event::PathChanged(PathState::SystemMixer));
    client
        .disconnect_ports_by_name("known:out_1", "overseer:in_1")
        .unwrap();
    read_until(&mut stream, Event::PathChanged(PathState::Direct));
}

fn finds_a_loss(system: &Jack, player: &Player, rate_hz: u32) {
    let mut stream = system.open_input(&request("system", rate_hz)).unwrap();
    read_until(&mut stream, Event::Samples);
    player.slow.store(true, Ordering::Relaxed);
    find_unknown_loss(&mut stream);
}

/// A program can make JACK operate without the clock of the card, for example to
/// write a file quickly. JACK then disconnects the card.
fn finds_the_quick_mode(system: &Jack, rate_hz: u32) {
    let quick_mode = |text| Command::new("jack_freewheel").arg(text).status();
    let mut stream = system.open_input(&request("system", rate_hz)).unwrap();
    read_until(&mut stream, Event::Samples);
    if quick_mode("y").is_err() {
        println!("NOT TESTED: jack_freewheel is not on this computer");
        return;
    }
    read_until(&mut stream, Event::Ended(End::Removed));
    quick_mode("n").unwrap();
}

fn finds_a_disconnection(system: &Jack, player: &Player, rate_hz: u32) {
    let mut stream = system.open_input(&request("system", rate_hz)).unwrap();
    read_until(&mut stream, Event::Samples);
    let client = player.client.as_client();
    client
        .disconnect_ports_by_name("system:capture_2", "overseer:in_2")
        .unwrap();
    read_until(&mut stream, Event::Ended(End::Removed));
}

fn finds_the_end_of_the_program(system: &Jack, player: Player, rate_hz: u32) {
    let mut stream = system.open_input(&request(PLAYER, rate_hz)).unwrap();
    read_until(&mut stream, Event::Samples);
    drop(player);
    read_until(&mut stream, Event::Ended(End::Removed));
}

/// A JACK program with known samples.
struct Player {
    client: api::AsyncClient<(), Source>,
    /// The next block takes too much time.
    slow: Arc<AtomicBool>,
}

struct Source {
    ports: Vec<api::Port<api::AudioOut>>,
    frame: u64,
    slow: Arc<AtomicBool>,
}

impl Player {
    fn start(rate_hz: u32) -> Self {
        let limit = Instant::now() + Duration::from_secs(10);
        let client = loop {
            // The server needs some time to start.
            match api::Client::new(PLAYER, api::ClientOptions::NO_START_SERVER) {
                Ok((client, _)) => break client,
                Err(error) => assert!(Instant::now() < limit, "{error}"),
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(client.sample_rate(), rate_hz);
        let slow = Arc::new(AtomicBool::new(false));
        let ports = (1..=PLAYER_CHANNELS)
            .map(|number| client.register_port(&format!("out_{number}"), api::AudioOut::default()))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let source = Source {
            ports,
            frame: 0,
            slow: Arc::clone(&slow),
        };
        let client = client.activate_async((), source).unwrap();
        Self { client, slow }
    }
}

impl api::ProcessHandler for Source {
    fn process(&mut self, _: &api::Client, scope: &api::ProcessScope) -> api::Control {
        for (channel, port) in (0..).zip(&mut self.ports) {
            for (frame, place) in (self.frame..).zip(port.as_mut_slice(scope)) {
                *place = known(frame, channel);
            }
        }
        self.frame += u64::from(scope.n_frames());
        if self.slow.swap(false, Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
        }
        api::Control::Continue
    }
}

fn known(frame: u64, channel: u16) -> f32 {
    f32::from_bits(sample(Encoding::F32, frame, channel))
}

fn request(device: &str, rate_hz: u32) -> InputRequest {
    InputRequest {
        device: device.to_owned(),
        rate_hz,
        channels: 1,
        encoding: None,
    }
}

fn variable(name: &str) -> String {
    std::env::var(name).expect("use cargo xtask test-jack")
}

fn run(program: &str, args: &[&str]) {
    let status = Command::new(program).args(args).status().unwrap();
    assert!(status.success(), "{program} {args:?}: {status}");
}

fn stop_the_server() {
    run("kill", &[&variable("OVERSEER_TEST_SERVER")]);
}

fn force_rate(rate: &str) {
    run(
        "pw-metadata",
        &["-n", "settings", "0", "clock.force-rate", rate],
    );
}

/// Reads until this event. Before it, there can be samples and losses, because
/// the computer of the test can be too slow.
fn read_until(stream: &mut InputStream, expected: Event) {
    let mut block = Block::default();
    let limit = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limit {
        let event = stream.read(&mut block, Duration::from_millis(500));
        if event == expected {
            return;
        }
        let usual = matches!(event, Event::Samples | Event::Lost(_) | Event::Timeout);
        assert!(usual, "{event:?} before {expected:?}");
    }
    panic!("no {expected:?}");
}

fn find_unknown_loss(stream: &mut InputStream) {
    let mut block = Block::default();
    let limit = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limit {
        if let Event::Lost(loss) = stream.read(&mut block, Duration::from_secs(5)) {
            println!("{loss:?}");
            assert_eq!(loss.cause, LossCause::Device);
            assert_eq!(loss.frames, None);
            return;
        }
    }
    panic!("no loss");
}
