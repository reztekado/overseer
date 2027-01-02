// SPDX-License-Identifier: AGPL-3.0-only

//! The end of an operation that waits.

use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

use tokio::sync::watch;

use crate::Error;

/// Stops a [`Client`](crate::Client) from a different thread. All the copies
/// are the same stop.
#[derive(Clone, Debug)]
pub struct Stop(Arc<watch::Sender<bool>>);

impl Default for Stop {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(false)))
    }
}

impl Stop {
    /// Stops the operations now, and all the later ones.
    pub fn stop(&self) {
        self.0.send_replace(true);
    }

    /// True after [`Stop::stop`].
    pub fn is_stopped(&self) -> bool {
        *self.0.borrow()
    }

    /// Waits for the result, but not longer than the limit.
    pub(crate) async fn limit<T>(
        &self,
        limit: Duration,
        late: Error,
        operation: impl Future<Output = Result<T, Error>>,
    ) -> Result<T, Error> {
        let mut receiver = self.0.subscribe();
        let mut stopped = pin!(receiver.wait_for(|stopped| *stopped));
        let mut operation = pin!(tokio::time::timeout(limit, operation));
        std::future::poll_fn(|context| {
            if stopped.as_mut().poll(context).is_ready() {
                return Poll::Ready(Err(Error::Stopped));
            }
            operation
                .as_mut()
                .poll(context)
                .map(|result| result.unwrap_or(Err(late.clone())))
        })
        .await
    }
}
