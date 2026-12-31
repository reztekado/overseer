// SPDX-License-Identifier: AGPL-3.0-only

//! The functions of Windows that need no sound card. The computers of GitHub
//! have none, so a person must do the test with a real card.

#![cfg(windows)]

use overseer_sound::wasapi::{Mode, Wasapi};
use overseer_sound::{Error, InputRequest, OutputRequest, SoundOutput, SoundSystem};

#[test]
fn asks_windows_for_the_devices() {
    for mode in [Mode::Exclusive, Mode::Shared] {
        let system = Wasapi::new(mode);
        let devices = system.devices();
        println!("{mode:?}: {devices:#?}");
        let request = InputRequest {
            device: "not there".to_owned(),
            rate_hz: 48_000,
            channels: 1,
            encoding: None,
        };
        let error = system.open_input(&request).unwrap_err();
        println!("{error}");
        // Without the audio service, Windows cannot make a list.
        let expected = match devices {
            Ok(_) => error == Error::DeviceNotFound(request.device),
            Err(_) => matches!(error, Error::SystemNotAvailable { .. }),
        };
        assert!(expected, "{error}");
    }
}

#[test]
fn asks_windows_for_the_outputs() {
    let system = Wasapi::new(Mode::Shared);
    let outputs = system.outputs();
    println!("{outputs:#?}");
    let request = OutputRequest {
        device: Some("not there".to_owned()),
        rate_hz: 48_000,
        channels: 2,
    };
    let error = system.open_output(&request).unwrap_err();
    let expected = match outputs {
        Ok(_) => error == Error::DeviceNotFound("not there".to_owned()),
        Err(_) => matches!(error, Error::SystemNotAvailable { .. }),
    };
    assert!(expected, "{error}");
}
