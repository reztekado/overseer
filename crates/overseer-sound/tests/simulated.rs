// SPDX-License-Identifier: AGPL-3.0-only

//! Tests of the common interface with the simulated device.

use std::time::Duration;

use overseer_sound::simulated::{Fault, Simulated, SimulatedDevice, sample};
use overseer_sound::{
    Block, Encoding, End, Error, Event, InputRequest, InputStream, Layout, Loss, LossCause,
    PathState, SoundSystem,
};

const WAIT: Duration = Duration::from_secs(30);

fn request(device: &str) -> InputRequest {
    InputRequest {
        device: device.to_owned(),
        rate_hz: 192_000,
        channels: 2,
        encoding: None,
    }
}

/// Reads until `frames` or the end. It makes sure that each sample is correct
/// and at the correct position, and it gives the gaps and the reason of the end.
fn check(stream: &mut InputStream, frames: u64) -> (u64, Vec<Loss>, Option<End>) {
    let mut block = Block::default();
    let mut position = 0;
    let mut losses = Vec::new();
    while position < frames {
        match stream.read(&mut block, WAIT) {
            Event::Samples => {
                assert_eq!(block.first_frame(), position);
                assert_eq!(block.encoding(), stream.actual().encoding);
                assert_eq!(block.channels(), stream.actual().channels);
                for frame in block.words().chunks_exact(usize::from(block.channels())) {
                    for (channel, word) in (0..).zip(frame) {
                        assert_eq!(*word, sample(block.encoding(), position, channel));
                    }
                    position += 1;
                }
            }
            Event::Lost(loss) => {
                assert_eq!(loss.first_frame, position);
                position += loss.frames.unwrap();
                losses.push(loss);
            }
            Event::Ended(end) => return (position, losses, Some(end)),
            Event::PathChanged(_) | Event::Timeout => panic!("not expected"),
        }
    }
    (position, losses, None)
}

#[test]
fn all_layouts_give_unchanged_samples() {
    for layout in [
        Layout::I16,
        Layout::I24,
        Layout::I24Low,
        Layout::I24High,
        Layout::I32,
        Layout::F32,
    ] {
        for channels in [1, 2, 6] {
            let mut device = SimulatedDevice::new("card");
            device.layouts = vec![layout];
            device.channels = channels;
            device.block_frames = 333;
            let system = Simulated::new(vec![device]);
            let mut stream = system
                .open_input(&InputRequest {
                    channels: 1,
                    ..request("card")
                })
                .unwrap();
            assert_eq!(stream.actual().encoding, layout.encoding());
            assert_eq!(stream.actual().path, PathState::Direct);
            let (_, losses, end) = check(&mut stream, 20_000);
            assert_eq!((losses, end), (vec![], None));
        }
    }
}

/// More samples than the memory of the queue, which has 2 seconds.
#[test]
fn a_long_stream_has_no_gap() {
    let system = Simulated::new(vec![SimulatedDevice::new("card")]);
    let mut stream = system.open_input(&request("card")).unwrap();
    let (_, losses, end) = check(&mut stream, 5 * 192_000);
    assert_eq!((losses, end), (vec![], None));
}

#[test]
fn selects_the_format() {
    let system = Simulated::new(vec![SimulatedDevice::new("card")]);
    let best = system.open_input(&request("card")).unwrap();
    assert_eq!(best.actual().encoding, Encoding::I24);
    let mut request = request("card");
    request.encoding = Some(Encoding::I16);
    let short = system.open_input(&request).unwrap();
    assert_eq!(short.actual().encoding, Encoding::I16);
    request.encoding = Some(Encoding::F32);
    assert_eq!(
        system.open_input(&request).unwrap_err(),
        Error::Encoding {
            requested: Encoding::F32,
            available: vec![Encoding::I16, Encoding::I24]
        }
    );
}

#[test]
fn reports_each_fault_at_the_correct_position() {
    for (fault, end) in [
        (Fault::Remove, End::Removed),
        (Fault::ChangeRate(48_000), End::RateChanged(48_000)),
        (Fault::Fail(-5), End::Failed(-5)),
    ] {
        let mut device = SimulatedDevice::new("card");
        device.faults = vec![(1000, Fault::Lose(77)), (5000, fault)];
        let system = Simulated::new(vec![device]);
        let mut stream = system.open_input(&request("card")).unwrap();
        let loss = Loss {
            first_frame: 1000,
            frames: Some(77),
            cause: LossCause::Device,
        };
        assert_eq!(check(&mut stream, 10_000), (5000, vec![loss], Some(end)));
    }
}

#[test]
fn a_device_comes_back_after_a_removal() {
    let mut device = SimulatedDevice::new("card");
    device.faults = vec![(100, Fault::Remove)];
    let system = Simulated::new(vec![device.clone()]);
    let mut stream = system.open_input(&request("card")).unwrap();
    assert_eq!(check(&mut stream, 200), (100, vec![], Some(End::Removed)));
    assert_eq!(system.devices().unwrap(), []);
    assert_eq!(
        system.open_input(&request("card")).unwrap_err(),
        Error::DeviceNotFound("card".to_owned())
    );

    // It is back, but with a different rate. overseer must refuse this.
    device.faults.clear();
    device.rates_hz = vec![48_000];
    system.connect(device.clone());
    assert_eq!(
        system.open_input(&request("card")).unwrap_err(),
        Error::Rate {
            requested: 192_000,
            available: vec![48_000]
        }
    );

    device.rates_hz = vec![192_000];
    system.connect(device);
    let mut stream = system.open_input(&request("card")).unwrap();
    assert_eq!(check(&mut stream, 1000).2, None);
}

#[test]
fn refuses_a_device_that_does_not_agree_with_the_request() {
    let mut second = SimulatedDevice::new("card");
    second.full_name = "card (second)".to_owned();
    let mut busy = SimulatedDevice::new("busy");
    busy.busy = true;
    let system = Simulated::new(vec![SimulatedDevice::new("card"), second, busy]);
    assert_eq!(
        system.open_input(&request("card")).unwrap_err(),
        Error::DeviceNotUnique {
            name: "card".to_owned(),
            full_names: vec!["card (simulated)".to_owned(), "card (second)".to_owned()]
        }
    );
    assert!(system.open_input(&request("card (second)")).is_ok());
    assert_eq!(
        system.open_input(&request("busy")).unwrap_err(),
        Error::DeviceBusy("busy".to_owned())
    );
    let mut many = request("card (second)");
    many.channels = 3;
    assert_eq!(
        system.open_input(&many).unwrap_err(),
        Error::Channels {
            requested: 3,
            available: 2
        }
    );
}
