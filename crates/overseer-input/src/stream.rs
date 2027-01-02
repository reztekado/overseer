// SPDX-License-Identifier: AGPL-3.0-only

//! Internet radio from Icecast, Shoutcast and similar servers, and with HLS.
//!
//! [`Reader`] has a thread of its own. It makes the connection, makes a new one
//! after a fault, and gives [`Event`]s: the audio data without the song titles,
//! the titles, and each fault. [`Decoder`] finds the format of the data and
//! gives the samples. An HLS station gives many short files, and each
//! [`Segment`] shows the start of one. [`Delivery`] shows if the server is fast enough.
//!
//! Two rules keep the measurements accurate:
//!
//! - **No hidden loss.** Each interruption is an event, and the first samples
//!   after it have an [`Interruption`]. Do not measure these samples.
//! - **The data decides.** The format comes from the data, and not from the type
//!   that the server declares.

mod container;
mod decoder;
mod delivery;
mod flac;
mod format;
mod frames;
mod hls;
mod id3;
mod mp4;
mod ogg;
mod opus;
mod playlist;
mod reader;
mod segments;
mod titles;
mod ts;

pub use crate::mp3::Interruption;
pub use decoder::{Audio, Decoder, NotDecoded, Output, Position};
pub use delivery::Delivery;
pub use format::Format;
pub use reader::{Connection, Event, Fault, Item, Reader, Settings, Station, Wait, variants};
pub use segments::{Playlists, Problem, Segment, Variant};
pub use titles::Title;
