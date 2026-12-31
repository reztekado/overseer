// SPDX-License-Identifier: AGPL-3.0-only

//! The ASIO connection with a simulated driver that gives known samples.

#![cfg(windows)]

use std::time::Duration;

use overseer_asio_sys::Format;
use overseer_asio_sys::simulated::{Event as Trick, Settings, Simulation};
use overseer_sound::asio::Asio;
use overseer_sound::{
    Block, Encoding, End, Error, Event, InputRequest, InputStream, Loss, LossCause, PathState,
    SoundSystem,
};

const INPUTS: u64 = 3;
/// The driver changes its behaviour at this position.
const TRICK_FRAME: u64 = 20 * 480;
const TIMEOUT: Duration = Duration::from_secs(5);

fn request() -> InputRequest {
    InputRequest {
        device: Simulation::NAME.to_owned(),
        rate_hz: 192_000,
        channels: 1,
        encoding: None,
    }
}

/// The same function is in `simulated.cpp`.
fn expected(format: Format, position: u64, channel: u64) -> u32 {
    let value = ((position * INPUTS + channel + 1) as u32)
        .wrapping_mul(2_654_435_769)
        .cast_signed();
    match format {
        Format::Int16 => (value >> 16).cast_unsigned(),
        Format::Int24 | Format::Int24In32 => (value >> 8).cast_unsigned(),
        Format::Int32 => value.cast_unsigned(),
        Format::Float32 => ((value >> 8) as f32 / 8_388_608.0).to_bits(),
    }
}

/// Makes sure that each sample is correct. `first` is the position in the driver.
fn compare(block: &Block, format: Format, first: u64) {
    for (frame, words) in (first..).zip(block.words().chunks(INPUTS as usize)) {
        for (channel, word) in (0..).zip(words) {
            assert_eq!(*word, expected(format, frame, channel), "frame {frame}");
        }
    }
}

/// Reads blocks until the stream has this position, or until another event.
fn read_until(stream: &mut InputStream, position: u64, mut use_block: impl FnMut(&Block)) -> Event {
    let mut block = Block::default();
    loop {
        match stream.read(&mut block, TIMEOUT) {
            Event::Samples => use_block(&block),
            event => return event,
        }
        if block.first_frame() + block.frames() as u64 >= position {
            return Event::Samples;
        }
    }
}

fn lost(frames: Option<u64>) -> Event {
    Event::Lost(Loss {
        first_frame: TRICK_FRAME,
        frames,
        cause: LossCause::Device,
    })
}

/// All the tests are in one function, because a program can use only one driver.
#[test]
fn asio_with_a_simulated_driver() {
    let without_simulation = Asio.devices().unwrap();
    println!("Drivers of this computer: {without_simulation:#?}");

    let simulation = Simulation::start();
    let settings = Settings::default();
    lists_the_driver(&simulation);
    refuses_wrong_settings(&simulation);
    for format in [
        Format::Int16,
        Format::Int24,
        Format::Int32,
        Format::Float32,
        Format::Int24In32,
    ] {
        for old_function in [false, true] {
            simulation.set(Settings {
                format,
                old_function,
                ..settings
            });
            all_samples_are_identical(format);
        }
    }
    let with = |event| Settings { event, ..settings };

    // The number of lost frames is known only if the position jumps.
    simulation.set(with(Trick::Jump));
    let position = finds_a_loss(lost(Some(100)));
    assert_eq!(position, TRICK_FRAME + 100);
    simulation.set(with(Trick::Overload));
    finds_a_loss(lost(None));
    for old_function in [false, true] {
        simulation.set(Settings {
            has_position: false,
            old_function,
            ..with(Trick::Overload)
        });
        finds_a_loss(lost(None));
    }

    simulation.set(with(Trick::Reset));
    opens_again_after_a_reset();
    simulation.set(with(Trick::Removal));
    ends(End::Removed);
    simulation.set(with(Trick::Rate));
    ends(End::RateChanged(44_100));
    assert_eq!(simulation.open_drivers(), 0);
}

fn lists_the_driver(simulation: &Simulation) {
    simulation.set(Settings::default());
    let devices = Asio.devices().unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, Simulation::NAME);
    assert_eq!(devices[0].channels, 3);
    assert_eq!(devices[0].rates_hz, [48_000, 192_000]);
    assert_eq!(devices[0].encodings, [Encoding::I32]);

    simulation.set(Settings {
        refuse: true,
        ..Settings::default()
    });
    let devices = Asio.devices().unwrap();
    assert_eq!(devices[0].channels, 0);
    let text = "The simulated card is not there";
    assert!(devices[0].description.contains(text), "{devices:?}");
    let error = Asio.open_input(&request()).unwrap_err();
    assert!(error.to_string().contains(text), "{error}");
}

fn refuses_wrong_settings(simulation: &Simulation) {
    simulation.set(Settings::default());
    let error = |change: fn(&mut InputRequest)| {
        let mut request = request();
        change(&mut request);
        Asio.open_input(&request).unwrap_err()
    };
    assert_eq!(
        error(|request| request.device = "not there".to_owned()),
        Error::DeviceNotFound("not there".to_owned())
    );
    assert_eq!(
        error(|request| request.rate_hz = 44_100),
        Error::Rate {
            requested: 44_100,
            available: vec![48_000, 192_000]
        }
    );
    assert_eq!(
        error(|request| request.channels = 4),
        Error::Channels {
            requested: 4,
            available: 3
        }
    );
    assert_eq!(
        error(|request| request.encoding = Some(Encoding::I24)),
        Error::Encoding {
            requested: Encoding::I24,
            available: vec![Encoding::I32]
        }
    );

    let first = Asio.open_input(&request()).unwrap();
    let second = Asio.open_input(&request()).unwrap_err();
    assert!(second.to_string().contains("already uses"), "{second}");
    drop(first);
}

fn all_samples_are_identical(format: Format) {
    let mut stream = Asio.open_input(&request()).unwrap();
    let actual = stream.actual();
    assert_eq!(actual.path, PathState::Direct);
    assert_eq!((actual.rate_hz, actual.channels), (192_000, 3));
    let mut frames = 0;
    let event = read_until(&mut stream, 50_000, |block| {
        let first = block.first_frame();
        compare(block, format, first);
        assert_eq!(block.time_ns(), Some(first * 1_000_000_000 / 192_000));
        frames += block.frames() as u64;
    });
    assert_eq!(event, Event::Samples);
    assert!(frames >= 50_000);
    println!("{format:?}: {frames} frames are identical");
}

/// Gives the position of the first block after the loss.
fn finds_a_loss(expected: Event) -> u64 {
    let mut stream = Asio.open_input(&request()).unwrap();
    let event = read_until(&mut stream, u64::MAX, |block| {
        compare(block, Format::Int32, block.first_frame());
    });
    assert_eq!(event, expected);
    let mut block = Block::default();
    assert_eq!(stream.read(&mut block, TIMEOUT), Event::Samples);
    compare(&block, Format::Int32, block.first_frame());
    block.first_frame()
}

fn opens_again_after_a_reset() {
    let mut stream = Asio.open_input(&request()).unwrap();
    let mut last = 0;
    let event = read_until(&mut stream, u64::MAX, |block| {
        last = block.first_frame() + block.frames() as u64;
    });
    let Event::Lost(loss) = event else {
        panic!("{event:?}");
    };
    assert_eq!((loss.first_frame, loss.frames), (last, None));
    // The driver starts again at its position 0.
    let event = read_until(&mut stream, last + 10_000, |block| {
        compare(block, Format::Int32, block.first_frame() - last);
    });
    assert_eq!(event, Event::Samples);
}

fn ends(end: End) {
    let mut stream = Asio.open_input(&request()).unwrap();
    let mut event = read_until(&mut stream, u64::MAX, |_| ());
    if end == End::Removed {
        assert!(matches!(event, Event::Lost(_)), "{event:?}");
        event = read_until(&mut stream, u64::MAX, |_| ());
    }
    assert_eq!(event, Event::Ended(end));
}
