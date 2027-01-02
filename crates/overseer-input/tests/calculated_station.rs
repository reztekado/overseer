// SPDX-License-Identifier: AGPL-3.0-only

//! The full path of a calculated station: receiver, queue, and the correction
//! of the crystal error.

use std::f64::consts::TAU;
use std::time::Duration;

use overseer_input::receiver::{
    CrystalError, End, Gap, Receiver, RecordedReceiver, Samples, Settings, Wanted, queue,
};
use overseer_sim::radio::{Radio, Station};

#[test]
fn finds_the_real_carrier_of_a_receiver_with_a_crystal_error() {
    const CARRIER: f64 = 104.5e6;
    let crystal = CrystalError {
        ppm: -2.66,
        uncertainty_ppm: 0.26,
    };
    let radio = Radio {
        centre_hz: 105.1e6,
        sample_rate: 2.4e6,
        crystal_ppm: crystal.ppm,
        noise_steps: 0.5,
        dc_steps: [0.1, -0.1],
        stations: vec![Station {
            carrier_hz: CARRIER,
            level_db: -3.0,
            tones: vec![],
            rds: vec![],
            echoes: vec![],
        }],
        seed: 7,
    };
    let reported = Settings {
        centre_hz: radio.centre_hz,
        sample_rate: radio.sample_rate,
        gain_db: Some(20.7),
    };
    let mut receiver = RecordedReceiver::new("calculated".to_owned(), reported, 3.0, move || {
        Ok(radio.samples(480_000))
    });
    let wanted = Wanted {
        centre_hz: 105.1e6,
        sample_rate: 2.4e6,
        gain_db: 20.7,
    };
    let settings = receiver.configure(&wanted).unwrap();
    let (writer, reader) = queue(4, 131_072, 1);
    receiver.start(writer).unwrap();

    // The mean phase step between two samples gives the frequency.
    let (mut re, mut im, mut samples) = (0.0, 0.0, 0);
    let mut last: Option<[f64; 2]> = None;
    let end = loop {
        let block = match reader.next(Duration::from_secs(10)) {
            Ok(block) => block.expect("the receiver gives blocks"),
            Err(end) => break end,
        };
        assert_eq!((block.first_sample, block.gap_before), (samples, Gap::None));
        samples += block.samples().len() as u64;
        let Samples::U8(bytes) = block.samples() else {
            panic!("this receiver has 8 bits");
        };
        for pair in bytes.as_chunks::<2>().0 {
            let now = [f64::from(pair[0]) - 127.5, f64::from(pair[1]) - 127.5];
            if let Some(before) = last {
                re += now[0] * before[0] + now[1] * before[1];
                im += now[1] * before[0] - now[0] * before[1];
            }
            last = Some(now);
        }
    };
    assert_eq!((samples, end.reason), (480_000, End::Complete));

    let turns = im.atan2(re) / TAU;
    let without = settings.centre_hz + turns * settings.sample_rate;
    assert!((without - CARRIER - 278.0).abs() < 5.0, "{without}");
    // kalibrate-rtl calculates its result in this way, so its sign is ours.
    let kalibrate = -(without - CARRIER) / CARRIER * 1e6;
    assert!((kalibrate - crystal.ppm).abs() < 0.05, "{kalibrate}");
    let real = settings.corrected(crystal);
    let with = real.centre_hz + turns * real.sample_rate;
    assert!((with - CARRIER).abs() < 5.0, "{with}");
}
