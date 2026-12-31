// SPDX-License-Identifier: AGPL-3.0-only

//! A test with the real PipeWire service and a virtual device.
//!
//! Use `cargo xtask test-pipewire`, which starts a service only for the test.

#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use overseer_sound::pipewire::PipeWire;
use overseer_sound::simulated::sample;
use overseer_sound::{
    Block, Encoding, End, Error, Event, InputRequest, InputStream, OutputRequest, PathState,
    SoundOutput, SoundSystem,
};

const CHANNELS: u16 = 2;
const DEVICE: &str = "overseer-test";
const OTHER: &str = "overseer-other";

#[test]
#[ignore = "use cargo xtask test-pipewire"]
fn real_service_with_a_virtual_device() {
    let folder = std::env::var_os("OVERSEER_TEST_SERVICE")
        .map(PathBuf::from)
        .expect("use cargo xtask test-pipewire");
    add_device(DEVICE);
    add_device(OTHER);
    let system = PipeWire::new().unwrap();

    lists_the_device(&system);
    refuses_an_incorrect_request(&system);
    for rate_hz in [48_000, 192_000] {
        gives_identical_samples(&system, &folder, rate_hz);
    }
    finds_a_change_of_the_volume(&system);
    finds_a_change_of_the_rate(&system);
    plays_identical_samples(&system);
    finds_a_removal(&system);
}

fn lists_the_device(system: &PipeWire) {
    let limit = Instant::now() + Duration::from_secs(10);
    let device = loop {
        let devices = system.devices().unwrap();
        // The session manager needs some time for a new device.
        match devices.into_iter().find(|device| device.name == DEVICE) {
            Some(device) if device.channels > 0 => break device,
            device => assert!(Instant::now() < limit, "{device:?}"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    println!("{device:?}");
    assert_eq!(device.channels, CHANNELS);
    assert_eq!(device.address().to_string(), "audio:pipewire:overseer-test");
}

fn refuses_an_incorrect_request(system: &PipeWire) {
    let mut unknown = request(48_000);
    unknown.device = "not there".to_owned();
    assert_eq!(
        system.open_input(&unknown).unwrap_err(),
        Error::DeviceNotFound("not there".to_owned())
    );
    let mut many = request(48_000);
    many.channels = 3;
    assert_eq!(
        system.open_input(&many).unwrap_err(),
        Error::Channels {
            requested: 3,
            available: 2
        }
    );
}

fn gives_identical_samples(system: &PipeWire, folder: &Path, rate_hz: u32) {
    let file = folder.join("samples.wav");
    write_wave(&file, rate_hz, 6 * rate_hz);
    let mut stream = system.open_input(&request(rate_hz)).unwrap();
    println!("{:?}", stream.actual());
    assert_eq!(stream.actual().rate_hz, rate_hz);
    assert_eq!(stream.actual().path, PathState::Checked);
    let player = Command::new("pw-cat")
        // The player must not select an output of its own.
        .args(["--playback", "--target", "0"])
        .arg(&file)
        .spawn()
        .unwrap();
    let _player = Player(player);
    for channel in ["FL", "FR"] {
        connect(
            &format!("pw-cat:output_{channel}"),
            &format!("{DEVICE}:input_{channel}"),
        );
    }
    let frames = u64::from(4 * rate_hz);
    let identical = count_identical(&mut stream, frames);
    println!("{rate_hz} Hz: {identical} of {frames} frames are identical");
    assert_eq!(identical, frames);
    assert_eq!(stream.actual().path, PathState::Checked);
}

fn finds_a_change_of_the_volume(system: &PipeWire) {
    let id = device_id(DEVICE);
    let mut stream = system.open_input(&request(48_000)).unwrap();
    read_until(&mut stream, Event::Samples);
    run("wpctl", &["set-volume", &id, "0.5"]);
    read_until(&mut stream, Event::PathChanged(PathState::SystemMixer));
    // A new stream must also see it.
    let second = system.open_input(&request(48_000)).unwrap();
    assert_eq!(second.actual().path, PathState::SystemMixer);
    run("wpctl", &["set-volume", &id, "1.0"]);
    read_until(&mut stream, Event::PathChanged(PathState::Checked));
}

fn finds_a_change_of_the_rate(system: &PipeWire) {
    let mut stream = system.open_input(&request(48_000)).unwrap();
    read_until(&mut stream, Event::Samples);
    // This is what a different program does when it needs an exact rate.
    run(
        "pw-metadata",
        &["-n", "settings", "0", "clock.force-rate", "96000"],
    );
    read_until(&mut stream, Event::Ended(End::RateChanged(96_000)));
    drop(stream);
    run(
        "pw-metadata",
        &["-n", "settings", "0", "clock.force-rate", "0"],
    );
}

/// The sound goes to a virtual output, and from there to the virtual input.
fn plays_identical_samples(system: &PipeWire) {
    const SPEAKERS: &str = "overseer-speakers";
    const RATE_HZ: u32 = 48_000;
    const FRAMES: u64 = 2 * RATE_HZ as u64;
    add_node(SPEAKERS, "Audio/Sink");
    let limit = Instant::now() + Duration::from_secs(10);
    while !system
        .outputs()
        .unwrap()
        .iter()
        .any(|output| output.name == SPEAKERS && output.channels == CHANNELS)
    {
        assert!(Instant::now() < limit, "{:?}", system.outputs());
        std::thread::sleep(Duration::from_millis(50));
    }
    run("wpctl", &["set-volume", &device_id(SPEAKERS), "1.0"]);
    let mut request = OutputRequest {
        device: Some("not there".to_owned()),
        rate_hz: RATE_HZ,
        channels: CHANNELS,
    };
    let error = Error::DeviceNotFound("not there".to_owned());
    assert_eq!(system.open_output(&request).unwrap_err(), error);

    request.device = Some(SPEAKERS.to_owned());
    let mut input = system.open_input(&self::request(RATE_HZ)).unwrap();
    let mut output = system.open_output(&request).unwrap();
    // The source continues until the comparison is complete.
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let source = std::thread::spawn(move || {
        let start = Instant::now();
        let mut discarded = 0;
        for block in 0_u32.. {
            let first = u64::from(block * RATE_HZ / 100);
            let samples: Vec<f32> = (first..first + u64::from(RATE_HZ / 100))
                .flat_map(known_frame)
                .map(f32::from_le_bytes)
                .collect();
            discarded += output.write(&samples);
            assert!(!output.is_ended());
            let next = Duration::from_millis(10) * (block + 1);
            let wait = next.saturating_sub(start.elapsed());
            if stopped.recv_timeout(wait) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                break;
            }
        }
        discarded
    });
    for channel in ["FL", "FR"] {
        connect(
            &format!("{SPEAKERS}:monitor_{channel}"),
            &format!("{DEVICE}:input_{channel}"),
        );
    }
    let identical = count_identical(&mut input, FRAMES);
    println!("Output: {identical} of {FRAMES} frames are identical");
    assert_eq!(identical, FRAMES);
    drop(stop);
    assert_eq!(source.join().unwrap(), 0);
}

fn finds_a_removal(system: &PipeWire) {
    let mut stream = system.open_input(&request(48_000)).unwrap();
    read_until(&mut stream, Event::Samples);
    run("pw-cli", &["destroy", &device_id(DEVICE)]);
    // It must not continue with the other device.
    read_until(&mut stream, Event::Ended(End::Removed));
    assert_eq!(
        system.open_input(&request(48_000)).unwrap_err(),
        Error::DeviceNotFound(DEVICE.to_owned())
    );
}

struct Player(Child);

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn request(rate_hz: u32) -> InputRequest {
    InputRequest {
        device: DEVICE.to_owned(),
        rate_hz,
        channels: CHANNELS,
        encoding: None,
    }
}

fn run(program: &str, args: &[&str]) -> String {
    let output = Command::new(program).args(args).output().unwrap();
    assert!(output.status.success(), "{program} {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn add_device(name: &str) {
    add_node(name, "Audio/Source/Virtual");
}

fn add_node(name: &str, class: &str) {
    let settings = format!(
        "{{ factory.name=support.null-audio-sink node.name={name} media.class={class} \
         object.linger=true audio.position=[FL FR] monitor.passthrough=true }}"
    );
    run("pw-cli", &["create-node", "adapter", &settings]);
}

/// Connects two ports. The first port needs some time until it is there.
fn connect(output: &str, input: &str) {
    let limit = Instant::now() + Duration::from_secs(5);
    loop {
        let result = Command::new("pw-link").args([output, input]).output();
        let result = result.unwrap();
        if result.status.success() {
            return;
        }
        assert!(Instant::now() < limit, "{output} {input}: {result:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The number of the device for wpctl and pw-cli.
fn device_id(name: &str) -> String {
    let list = run("pw-cli", &["ls", "Node"]);
    let mut id = "";
    for line in list.lines() {
        if let Some(rest) = line.trim().strip_prefix("id ") {
            id = rest.split(',').next().unwrap();
        }
        if line.contains(&format!("node.name = \"{name}\"")) {
            return id.to_owned();
        }
    }
    panic!("{name} is not in {list}");
}

/// A WAV file with known 24-bit values in 32-bit floating point.
fn write_wave(file: &Path, rate_hz: u32, frames: u32) {
    let frame_bytes = 4 * u32::from(CHANNELS);
    let size = frames * frame_bytes;
    let mut bytes = Vec::new();
    bytes.extend(b"RIFF");
    bytes.extend((36 + size).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(3_u16.to_le_bytes()); // floating point
    bytes.extend(CHANNELS.to_le_bytes());
    bytes.extend(rate_hz.to_le_bytes());
    bytes.extend((rate_hz * frame_bytes).to_le_bytes());
    bytes.extend((4 * CHANNELS).to_le_bytes());
    bytes.extend(32_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    for frame in 0..u64::from(frames) {
        bytes.extend(known_frame(frame).as_flattened());
    }
    std::fs::write(file, bytes).unwrap();
}

fn known_frame(frame: u64) -> [[u8; 4]; CHANNELS as usize] {
    [0, 1].map(|channel| sample(Encoding::F32, frame, channel).to_le_bytes())
}

/// Looks for one of the known frames, because the first ones come before the
/// ports are connected. Then it compares `frames` frames with the next known
/// ones, and gives the number of the identical ones.
fn count_identical(stream: &mut InputStream, frames: u64) -> u64 {
    let positions: HashMap<_, _> = (0..frames).map(|n| (known_frame(n), n)).collect();
    let mut block = Block::default();
    let mut start = None;
    let mut compared = 0;
    let mut identical = 0;
    let limit = Instant::now() + Duration::from_secs(20);
    while compared < frames {
        assert!(Instant::now() < limit, "only {compared} frames");
        let event = stream.read(&mut block, Duration::from_secs(5));
        assert_eq!(event, Event::Samples);
        for words in block.words().as_chunks::<{ CHANNELS as usize }>().0 {
            let frame = words.map(u32::to_le_bytes);
            // A frame has 48 random bits, so it is not equal by chance.
            start = start.or_else(|| positions.get(&frame).copied());
            if let Some(start) = start
                && compared < frames
            {
                identical += u64::from(frame == known_frame(start + compared));
                compared += 1;
            }
        }
    }
    identical
}

/// Reads until this event. All events before it must be samples.
fn read_until(stream: &mut InputStream, expected: Event) {
    let mut block = Block::default();
    let limit = Instant::now() + Duration::from_secs(10);
    while Instant::now() < limit {
        let event = stream.read(&mut block, Duration::from_secs(5));
        if event == expected {
            return;
        }
        assert_eq!(event, Event::Samples, "before {expected:?}");
    }
    panic!("no {expected:?}");
}
