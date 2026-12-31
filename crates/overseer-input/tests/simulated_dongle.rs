// SPDX-License-Identifier: AGPL-3.0-only

//! The RTL-SDR receiver with a simulated dongle: driver, adapter, thread and
//! queue.

#![cfg(feature = "simulated")]

use std::time::Duration;

use overseer_input::receiver::{
    BlockReader, End, Error, Finish, Gap, Receiver, RtlSdrReceiver, Samples, Wanted, queue,
};
use rtlsdr_sys::simulated::{self, Simulation};

const WANTED: Wanted = Wanted {
    centre_hz: 105.1e6,
    sample_rate: 2.4e6,
    gain_db: 20.0,
};
const SIZE: usize = RtlSdrReceiver::BLOCK_BYTES;
/// The blocks that the receiver discards after the start.
const WARM_UP: u32 = 19;

fn simulation() -> Simulation {
    Simulation {
        dongles: 1,
        ..Simulation::default()
    }
}

/// Reads until the end. Returns the gap before each block, and the end.
/// Each block must contain the counter of the simulated dongle.
fn read_all(reader: &BlockReader) -> (Vec<Gap>, Finish) {
    let mut gaps = Vec::new();
    loop {
        match reader.next(Duration::from_secs(10)) {
            Ok(block) => {
                let block = block.expect("the dongle gives blocks");
                let Samples::U8(bytes) = block.samples() else {
                    panic!("the dongle has 8 bits");
                };
                assert_eq!(bytes.len(), SIZE);
                assert!(bytes.windows(2).all(|x| x[1] == x[0].wrapping_add(1)));
                gaps.push(block.gap_before);
            }
            Err(end) => return (gaps, end),
        }
    }
}

#[test]
fn describes_the_dongle_and_returns_the_real_settings() {
    let _running = simulated::start(simulation());
    let dongles = RtlSdrReceiver::list();
    assert_eq!(dongles.len(), 1);
    let mut receiver = RtlSdrReceiver::open(&dongles[0].connector).unwrap();
    let description = receiver.describe();
    assert_eq!(description.name, "RTLSDRBlog Blog V3");
    assert_eq!(description.crystal_tolerance_ppm, 3.0);
    assert_eq!(description.gains_db.len(), 29);
    let (writer, _reader) = queue(1, SIZE, 0);
    assert_eq!(receiver.start(writer), Err(Error::NotConfigured));
    let settings = receiver.configure(&WANTED).unwrap();
    assert_eq!(settings.gain_db, Some(19.7));
    assert_eq!(settings.sample_rate, 2.4e6);
    assert!((settings.centre_hz - WANTED.centre_hz).abs() < 20.0);
    let too_low = Wanted {
        centre_hz: 1e6,
        ..WANTED
    };
    assert!(matches!(
        receiver.configure(&too_low),
        Err(Error::NotPossible(_))
    ));
}

#[test]
fn a_dongle_without_a_usb_driver_gives_a_clear_message() {
    let _running = simulated::start(Simulation {
        open_result: -12,
        ..simulation()
    });
    let Err(Error::System(text)) = &RtlSdrReceiver::list()[0].serial else {
        panic!("the dongle must have an error");
    };
    assert_eq!(
        text,
        "the USB driver for the RTL-SDR dongle is not installed"
    );
}

#[test]
fn a_loss_and_the_removal_are_visible() {
    let _running = simulated::start(Simulation {
        short_at: WARM_UP + 3,
        removed_at: WARM_UP + 6,
        ..simulation()
    });
    let connector = &RtlSdrReceiver::list()[0].connector;
    let mut receiver = RtlSdrReceiver::open(connector).unwrap();
    receiver.configure(&WANTED).unwrap();
    let (writer, reader) = queue(20, SIZE, 0);
    receiver.start(writer).unwrap();
    let (gaps, end) = read_all(&reader);
    // Block 3 is not complete, so the receiver discards it.
    assert_eq!(gaps, [Gap::None, Gap::None, Gap::Unknown, Gap::None]);
    assert_eq!(end.reason, End::Removed);
    receiver.stop();
    assert!(receiver.configure(&WANTED).is_err());
}

#[test]
fn starts_again_after_a_stop() {
    let _running = simulated::start(simulation());
    let connector = &RtlSdrReceiver::list()[0].connector;
    let mut receiver = RtlSdrReceiver::open(connector).unwrap();
    receiver.configure(&WANTED).unwrap();
    for _ in 0..2 {
        let (writer, reader) = queue(2, SIZE, 0);
        receiver.start(writer).unwrap();
        assert_eq!(receiver.configure(&WANTED), Err(Error::Running));
        assert!(reader.next(Duration::from_secs(10)).unwrap().is_some());
        receiver.stop();
        let (_, end) = read_all(&reader);
        assert_eq!(end.reason, End::Stopped);
    }
}
