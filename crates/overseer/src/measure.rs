// SPDX-License-Identifier: AGPL-3.0-only

//! The measurement of one source for a fixed time.
//!
//! One thread reads the source, and a different thread measures. Between the two
//! is a queue with a fixed size. A test signal is not live, so its thread waits
//! if the queue is full, and no data is lost.

use std::fmt::Write;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

use overseer_audio::{Channel, Meter, Summary};
use overseer_cpu::Instructions;
use overseer_report::{Audio, FORMAT, Program, Report, Time, finite};

use crate::console;
use crate::language::Language;
use crate::log::Log;
use crate::stop::Stop;

const SAMPLE_RATE: u32 = 48_000;
/// The samples of one block in each channel: 100 ms.
const BLOCK: usize = 4_800;
/// The blocks that can wait between the two threads.
const QUEUE: usize = 20;
/// The time between two changes of the progress line.
const PROGRESS: Duration = Duration::from_secs(1);

/// A calculated signal with known values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// A sine of 1 kHz in the two channels, with a peak of -23 dBFS. Its
    /// loudness is -23 LUFS, as in case 1 of EBU Tech 3341.
    Tone,
    /// White noise with a peak of 0.1, different in the two channels.
    Noise,
    Silence,
}

/// The left and the right channel.
type Block = [Vec<f64>; 2];

impl Signal {
    /// Finds the signal from a source such as `sim:tone`.
    pub fn from_source(source: &str) -> Option<Self> {
        match source {
            "sim:tone" => Some(Self::Tone),
            "sim:noise" => Some(Self::Noise),
            "sim:silence" => Some(Self::Silence),
            _ => None,
        }
    }

    /// The block with this number. The same number always gives the same block.
    fn block(self, number: u64) -> Block {
        match self {
            Self::Tone => {
                // 100 ms contain 100 full waves, so each block continues the
                // one before it.
                let seconds = BLOCK as f64 / f64::from(SAMPLE_RATE);
                let samples = overseer_sim::audio::tones(SAMPLE_RATE, 1000.0, &[(-23.0, seconds)]);
                [samples.clone(), samples]
            }
            Self::Noise => {
                [0, 1].map(|channel| overseer_sim::audio::noise(0.1, BLOCK, number * 2 + channel))
            }
            Self::Silence => [vec![0.0; BLOCK], vec![0.0; BLOCK]],
        }
    }
}

/// Measures the signal until the time ends or the user stops.
pub fn measure(
    signal: Signal,
    source: &str,
    time: Duration,
    language: Language,
    stop: &Stop,
    log: &Log,
) -> Result<Report, String> {
    let start = crate::time::now();
    let blocks = time.as_secs() * u64::from(SAMPLE_RATE) / BLOCK as u64;
    let mut meter = Meter::new(SAMPLE_RATE, &[Channel::Front, Channel::Front])
        .map_err(|error| error.to_string())?;

    let (sender, receiver) = sync_channel(QUEUE);
    std::thread::scope(|scope| {
        let input = std::thread::Builder::new()
            .name("input".into())
            .spawn_scoped(scope, move || read(signal, blocks, stop, &sender))
            .map_err(|error| error.to_string())?;
        process(&mut meter, receiver, time, language, log);
        input
            .join()
            .map_err(|_| "the input thread stopped".to_owned())
    })?;

    let summary = meter.summary();
    let measured = summary.samples as f64 / f64::from(SAMPLE_RATE);
    Ok(Report {
        format: FORMAT,
        program: program(),
        source: source.to_owned(),
        time: Time {
            start,
            end: crate::time::now(),
            requested_s: time.as_secs_f64(),
            measured_s: measured,
            stopped_by_user: measured < time.as_secs_f64(),
        },
        debug_mode: log.debug_mode(),
        audio: audio(&summary),
    })
}

/// The input thread. It only gets data, and never measures.
fn read(signal: Signal, blocks: u64, stop: &Stop, sender: &SyncSender<Block>) {
    for number in 0..blocks {
        if stop.requested() || sender.send(signal.block(number)).is_err() {
            return;
        }
    }
}

fn process(
    meter: &mut Meter,
    receiver: Receiver<Block>,
    time: Duration,
    language: Language,
    log: &Log,
) {
    let mut last = Instant::now();
    let mut samples = 0_u64;
    let mut samples_before = 0_u64;
    let mut short_term = None;
    for [left, right] in receiver {
        meter.process(&[&left, &right], |step| short_term = step.short_term);
        samples += left.len() as u64;
        let elapsed = last.elapsed();
        if elapsed >= PROGRESS {
            last = Instant::now();
            let seconds = samples / u64::from(SAMPLE_RATE);
            console::status(&progress(seconds, time.as_secs(), short_term, language));
            let audio = (samples - samples_before) as f64 / f64::from(SAMPLE_RATE);
            samples_before = samples;
            log.performance(|| {
                let speed = audio / elapsed.as_secs_f64();
                let time = crate::time::now();
                serde_json::json!({
                    "time": time,
                    "measured_s": seconds,
                    "speed": (speed * 100.0).round() / 100.0,
                    "memory_kb": memory_kb(),
                })
                .to_string()
            });
        }
    }
}

fn progress(seconds: u64, total: u64, short_term: Option<f64>, language: Language) -> String {
    let clock = |s: u64| format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60);
    let loudness = short_term.map_or_else(|| "--".into(), |value| format!("{value:.1}"));
    let text = language.pick("Short-term loudness", "Loudness de curto prazo");
    format!(
        "{} / {}  {text}: {loudness} LUFS",
        clock(seconds),
        clock(total)
    )
}

/// The memory that the process uses. Only on Linux.
fn memory_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?;
    line.split_whitespace().next()?.parse().ok()
}

fn program() -> Program {
    Program {
        name: "overseer".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        instructions: Instructions::best().name().into(),
    }
}

fn audio(summary: &Summary) -> Audio {
    Audio {
        sample_rate_hz: SAMPLE_RATE,
        integrated_loudness_lufs: summary.integrated,
        loudness_range_lu: summary.loudness_range,
        largest_momentary_loudness_lufs: summary.largest_momentary,
        largest_short_term_loudness_lufs: summary.largest_short_term,
        channels: summary
            .channels
            .iter()
            .map(|channel| overseer_report::Channel {
                sample_peak_dbfs: finite(channel.sample_peak_db),
                true_peak_dbtp: finite(channel.true_peak_db),
                clips: channel.clips,
            })
            .collect(),
    }
}

/// The results for the console.
pub fn describe(report: &Report, language: Language) -> String {
    let number = |value: Option<f64>, unit: &str| match value {
        // Silence has no loudness, and its level is not a number.
        None => "--".to_owned(),
        Some(value) => format!("{value:.1} {unit}"),
    };
    let audio = &report.audio;
    let mut rows = vec![
        (
            language.pick("Source", "Fonte").to_owned(),
            report.source.clone(),
        ),
        (
            language.pick("Measured time", "Tempo medido").to_owned(),
            format!("{:.1} s", report.time.measured_s),
        ),
        (
            language
                .pick("Integrated loudness", "Loudness integrado")
                .to_owned(),
            number(audio.integrated_loudness_lufs, "LUFS"),
        ),
        (
            language
                .pick("Loudness range", "Faixa de loudness")
                .to_owned(),
            number(audio.loudness_range_lu, "LU"),
        ),
    ];
    let names = language.pick(["left", "right"], ["esquerdo", "direito"]);
    for (channel, name) in audio.channels.iter().zip(names) {
        let peak = language.pick("True peak", "Pico real");
        rows.push((
            format!("{peak}, {name}"),
            number(channel.true_peak_dbtp, "dBTP"),
        ));
    }
    let width = rows.iter().map(|(name, _)| name.chars().count()).max();
    let width = width.unwrap_or(0) + 2;
    let mut text = String::new();
    for (name, value) in rows {
        let _ = writeln!(text, "{name:<width$}{value}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    fn report(signal: Signal, seconds: u64) -> Report {
        let folder = TestFolder::new(&format!("measure-{signal:?}-{seconds}"));
        let log = Log::start(folder.path()).unwrap();
        let time = Duration::from_secs(seconds);
        let report = measure(
            signal,
            "sim:test",
            time,
            Language::English,
            &Stop::default(),
            &log,
        );
        log.end();
        report.unwrap()
    }

    #[test]
    fn the_tone_has_its_known_values() {
        let report = report(Signal::Tone, 20);
        assert_eq!(report.time.measured_s, 20.0);
        assert!(!report.time.stopped_by_user);
        let loudness = report.audio.integrated_loudness_lufs.unwrap();
        // EBU Tech 3341, case 1: -23.0 LUFS with a tolerance of 0.1.
        assert!((loudness + 23.0).abs() < 0.1, "{loudness}");
        for channel in &report.audio.channels {
            let peak = channel.true_peak_dbtp.unwrap();
            assert!((peak + 23.0).abs() < 0.1, "{peak}");
        }
    }

    #[test]
    fn silence_has_no_loudness() {
        let report = report(Signal::Silence, 2);
        assert_eq!(report.audio.integrated_loudness_lufs, None);
        assert_eq!(report.audio.channels[0].sample_peak_dbfs, None);
        assert!(describe(&report, Language::English).contains("Integrated loudness  --"));
    }

    #[test]
    fn the_same_signal_gives_the_same_result() {
        assert_eq!(
            report(Signal::Noise, 5).audio,
            report(Signal::Noise, 5).audio
        );
    }

    #[test]
    fn the_user_can_stop() {
        let folder = TestFolder::new("measure-stop");
        let log = Log::start(folder.path()).unwrap();
        let stop = Stop::default();
        stop.request();
        let report = measure(
            Signal::Tone,
            "sim:tone",
            Duration::from_secs(86_400),
            Language::English,
            &stop,
            &log,
        )
        .unwrap();
        log.end();
        assert!(report.time.stopped_by_user);
        assert_eq!(report.time.measured_s, 0.0);
    }
}
