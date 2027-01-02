// SPDX-License-Identifier: AGPL-3.0-only

//! Network connections.
//!
//! This crate contains the async code of the connections, and no other crate
//! sees it. [`Client`] makes one HTTP request at a time, and its functions wait
//! for the result. Use it in a thread that only reads data, and never in a
//! thread that measures.
//!
//! All data from a server is not trusted. Each step has a time limit, and the
//! headers have a size limit. [`clean_text`] prepares texts for the display.

mod address;
mod client;
mod connect;
mod error;
mod old_server;
mod stop;
mod text;

pub use address::{Address, AddressError};
pub use client::{Client, Response, Settings};
pub use connect::Times;
pub use error::{Error, Step};
pub use hyper::body::Bytes;
pub use stop::Stop;
pub use text::clean_text;
