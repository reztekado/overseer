// SPDX-License-Identifier: AGPL-3.0-only

//! Tests of the driver and the adapter with a simulated dongle.

#![cfg(feature = "simulated")]

use rtlsdr_sys::simulated::{self, Simulation};
use rtlsdr_sys::{Device, Error, Stop, list};

const ONE: Simulation = Simulation {
    dongles: 1,
    open_result: 0,
    claim_result: 0,
    tuner_write_result: 0,
    unlocked_reads: 0,
    error_at: 0,
    short_at: 0,
    removed_at: 0,
    silent_after: 0,
};

#[test]
fn dongles_with_the_same_serial_number_have_different_connectors() {
    let _running = simulated::start(Simulation { dongles: 2, ..ONE });
    let dongles = list();
    assert_eq!(dongles.len(), 2);
    assert_eq!(dongles[1].index, 1);
    assert_eq!(dongles[0].serial, Ok("00000001".to_owned()));
    assert_eq!(dongles[0].serial, dongles[1].serial);
    let mut first = Device::open(0).unwrap();
    let second = Device::open(1).unwrap();
    assert_eq!(first.names(), ["RTLSDRBlog", "Blog V3", "00000001"]);
    assert_eq!(first.connector(), "3-1.1");
    assert_eq!(second.connector(), "3-1.2");
    assert_eq!(dongles[1].connector, "3-1.2");
    let gains = first.gains();
    assert_eq!((gains.len(), gains[0], gains[28]), (29, 0, 496));
}

#[test]
fn the_errors_have_a_clear_cause() {
    let open = |simulation| {
        let _running = simulated::start(simulation);
        Device::open(0).unwrap_err()
    };
    assert_eq!(open(Simulation { dongles: 0, ..ONE }), Error::NotFound);
    for (open_result, error) in [
        (-3, Error::NoAccess),
        (-4, Error::NotFound),
        (-12, Error::NoUsbDriver),
    ] {
        let simulation = Simulation { open_result, ..ONE };
        assert_eq!(open(simulation), error);
    }
    let claim_result = -6;
    assert_eq!(
        open(Simulation {
            claim_result,
            ..ONE
        }),
        Error::Busy
    );
}

#[test]
fn returns_the_real_frequency_of_each_fm_channel() {
    let _running = simulated::start(ONE);
    let mut device = Device::open(0).unwrap();
    let mut largest = 0.0_f64;
    // The FM band of Brazil, with an offset of 600 kHz.
    for channel in 0..160 {
        let centre = 76_100_000 + 200_000 * channel + 600_000;
        let settings = device.configure(centre, 2_400_000, 207).unwrap();
        assert_eq!((settings.sample_rate, settings.gain), (2.4e6, 207));
        let error = settings.centre_hz - f64::from(centre);
        // The steps of the tuner are the only possible cause of a difference.
        assert!(error.abs() < 20.0, "{centre} Hz: {error} Hz");
        largest = largest.max(error.abs());
    }
    // The tuner has steps, so a result without an error is not possible.
    assert!(largest > 5.0, "{largest} Hz");
}

#[test]
fn a_sample_rate_with_a_rounding_error_has_its_real_value() {
    let _running = simulated::start(ONE);
    let mut device = Device::open(0).unwrap();
    let settings = device.configure(100_000_000, 2_048_000, 0).unwrap();
    assert_eq!(settings.sample_rate, 2_048_000.0);
    let settings = device.configure(100_000_000, 1_999_999, 0).unwrap();
    // 28.8 MHz * 2^22 / 60 397 996 (a whole number that is a multiple of 4)
    let expected = 28.8e6 * 4_194_304.0 / 60_397_996.0;
    assert!((settings.sample_rate - expected).abs() < 0.5);
}

#[test]
fn a_problem_with_the_tuner_is_an_error() {
    for simulation in [
        Simulation {
            unlocked_reads: 1000,
            ..ONE
        },
        Simulation {
            tuner_write_result: -9,
            ..ONE
        },
    ] {
        let _running = simulated::start(simulation);
        let mut device = Device::open(0).unwrap();
        let result = device.configure(100_000_000, 2_400_000, 0);
        assert!(matches!(result, Err(Error::Other(_))), "{result:?}");
    }
}

#[test]
fn a_second_tuning_can_be_successful() {
    let _running = simulated::start(Simulation {
        unlocked_reads: 2,
        ..ONE
    });
    let mut device = Device::open(0).unwrap();
    let settings = device.configure(105_100_000, 2_400_000, 207).unwrap();
    assert!((settings.centre_hz - 105.1e6).abs() < 20.0);
    let log = device.log().join("\n");
    assert!(
        log.contains("the frequency, attempt 1: [R82XX] PLL not locked!"),
        "{log}"
    );
    assert!(log.contains("the frequency, attempt 2: good"), "{log}");
}

/// Receives until 10 blocks came, or until the end. Returns the bytes, the
/// largest number of errors, and the reason for the end.
fn receive(simulation: Simulation) -> (Vec<u8>, u32, Stop) {
    let _running = simulated::start(simulation);
    let mut device = Device::open(0).unwrap();
    device.configure(100_000_000, 2_400_000, 0).unwrap();
    let mut bytes = Vec::new();
    let mut errors = 0;
    let blocks = std::cell::Cell::new(0);
    let stop = device.receive(
        4,
        1024,
        |data, number| {
            bytes.extend_from_slice(data);
            errors = number;
            blocks.set(blocks.get() + 1);
        },
        || blocks.get() >= 10,
    );
    (bytes, errors, stop)
}

#[test]
fn gives_each_byte_in_the_correct_sequence() {
    let (bytes, errors, stop) = receive(ONE);
    assert_eq!((errors, stop), (0, Stop::Asked));
    assert!(bytes.len() >= 10 * 1024);
    assert!(bytes.iter().enumerate().all(|(n, &x)| x == n as u8));
}

#[test]
fn counts_the_errors_that_the_driver_ignores() {
    let (_, errors, stop) = receive(Simulation { short_at: 5, ..ONE });
    assert_eq!((errors, stop), (1, Stop::Asked));
    // On Windows, the driver stops after the first error of this type.
    let (_, errors, stop) = receive(Simulation { error_at: 5, ..ONE });
    if cfg!(windows) {
        assert_eq!(stop, Stop::Lost);
    } else {
        assert_eq!((errors, stop), (1, Stop::Asked));
    }
}

#[test]
fn a_removed_dongle_stops_the_reception() {
    let (bytes, _, stop) = receive(Simulation {
        removed_at: 5,
        ..ONE
    });
    assert_eq!((bytes.len(), stop), (4 * 1024, Stop::Lost));
}

#[test]
fn a_silent_dongle_does_not_prevent_the_stop() {
    let _running = simulated::start(Simulation {
        silent_after: 3,
        ..ONE
    });
    let mut device = Device::open(0).unwrap();
    device.configure(100_000_000, 2_400_000, 0).unwrap();
    let mut checks = 0;
    let stop = device.receive(
        4,
        512,
        |_, _| {},
        || {
            checks += 1;
            checks > 20
        },
    );
    assert_eq!(stop, Stop::Asked);
}
