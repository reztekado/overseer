// SPDX-License-Identifier: AGPL-3.0-only

//! Old Shoutcast servers.
//!
//! They start their answer with `ICY 200 OK` in place of `HTTP/1.0 200 OK`. The
//! remaining answer is usual HTTP, so a change of these first bytes is
//! sufficient.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const OLD: &[u8] = b"ICY ";
const NEW: &[u8] = b"HTTP/1.0 ";

/// A connection that changes the first bytes from an old server.
pub(crate) struct OldServer<T> {
    connection: T,
    /// The first bytes, until it is known if the server is old.
    first: Vec<u8>,
    /// The bytes that the reader gets before the others, from `position`.
    ready: Vec<u8>,
    position: usize,
    decided: bool,
}

impl<T> OldServer<T> {
    pub(crate) fn new(connection: T) -> Self {
        Self {
            connection,
            first: Vec::new(),
            ready: Vec::new(),
            position: 0,
            decided: false,
        }
    }

    /// Examines the first bytes.
    fn decide(&mut self, end: bool) {
        if self.first.len() < OLD.len() && OLD.starts_with(&self.first) && !end {
            return;
        }
        self.decided = true;
        match self.first.strip_prefix(OLD) {
            Some(rest) => self.ready = [NEW, rest].concat(),
            None => self.ready = std::mem::take(&mut self.first),
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for OldServer<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        while !this.decided {
            let mut bytes = [0; 4];
            let mut first = ReadBuf::new(&mut bytes[..OLD.len() - this.first.len()]);
            match Pin::new(&mut this.connection).poll_read(context, &mut first) {
                Poll::Ready(Ok(())) => {
                    this.first.extend_from_slice(first.filled());
                    let end = first.filled().is_empty();
                    this.decide(end);
                }
                other => return other,
            }
        }
        let ready = &this.ready[this.position..];
        if ready.is_empty() {
            return Pin::new(&mut this.connection).poll_read(context, buffer);
        }
        let count = ready.len().min(buffer.remaining());
        buffer.put_slice(&ready[..count]);
        this.position += count;
        Poll::Ready(Ok(()))
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for OldServer<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.connection).poll_write(context, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.connection).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.connection).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::OldServer;

    /// The bytes that the reader gets, if the server sends these parts.
    fn read(parts: &'static [&'static [u8]]) -> Vec<u8> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (mut server, client) = tokio::io::duplex(1);
            tokio::spawn(async move {
                for part in parts {
                    server.write_all(part).await.unwrap();
                }
            });
            let mut result = Vec::new();
            OldServer::new(client)
                .read_to_end(&mut result)
                .await
                .unwrap();
            result
        })
    }

    #[test]
    fn changes_only_an_old_answer() {
        assert_eq!(read(&[b"IC", b"Y 200 OK\r\n"]), b"HTTP/1.0 200 OK\r\n");
        assert_eq!(
            read(&[b"HTTP/1.1 200 OK\r\nICY "]),
            b"HTTP/1.1 200 OK\r\nICY "
        );
        assert_eq!(read(&[b"IC"]), b"IC");
        assert_eq!(read(&[]), b"");
    }
}
