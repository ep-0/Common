//! `Pending<T>`: a one-shot result that completes on any executor.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures::channel::oneshot;
use futures::future::FusedFuture;

use crate::CoreError;

/// A one-shot result that completes on any executor (backed by `futures::channel::oneshot`).
///
/// Every request/response `CoreApi` method returns one. Core resolves it through the matching [`Resolver`]; if the
/// resolver is dropped without answering (core stopped, or a bug), the `Pending` resolves with
/// [`CoreError::core_stopped`] instead of hanging. Dropping a `Pending` discards the answer; the core side can see
/// that with [`Resolver::is_canceled`].
pub struct Pending<T> {
    rx: oneshot::Receiver<Result<T, CoreError>>,
}

/// The core side of a [`Pending`] (backed by `futures::channel::oneshot::Sender`).
pub struct Resolver<T> {
    tx: oneshot::Sender<Result<T, CoreError>>,
}

impl<T> Pending<T> {
    /// A connected pair: resolve the [`Resolver`] (from any thread) to complete the [`Pending`].
    #[must_use]
    pub fn channel() -> (Resolver<T>, Pending<T>) {
        let (tx, rx) = oneshot::channel();
        (Resolver { tx }, Pending { rx })
    }

    /// An already-completed `Pending` (validation failures, answers from memory, FakeCore).
    #[must_use]
    pub fn ready(r: Result<T, CoreError>) -> Self {
        let (resolver, pending) = Self::channel();
        resolver.resolve(r);
        pending
    }
}

impl<T> Resolver<T> {
    /// Completes the paired [`Pending`]. If the `Pending` was already dropped, the result is discarded: nobody is
    /// waiting for it any more.
    pub fn resolve(self, r: Result<T, CoreError>) {
        // Err only when the receiving Pending was dropped; there is no one left to tell.
        let _ = self.tx.send(r);
    }

    /// True once the paired [`Pending`] was dropped (the UI no longer wants the answer). Work may stop early.
    #[must_use]
    pub fn is_canceled(&self) -> bool {
        self.tx.is_canceled()
    }

    /// Completes once the paired [`Pending`] was dropped, for work that should end when nobody waits for it.
    pub async fn canceled(&mut self) {
        self.tx.cancellation().await;
    }
}

impl<T> Future for Pending<T> {
    type Output = Result<T, CoreError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match Pin::new(&mut self.rx).poll(cx) {
            Poll::Ready(Ok(r)) => Poll::Ready(r),
            // The Resolver was dropped without answering.
            Poll::Ready(Err(oneshot::Canceled)) => Poll::Ready(Err(CoreError::core_stopped())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<T> FusedFuture for Pending<T> {
    fn is_terminated(&self) -> bool {
        self.rx.is_terminated()
    }
}

impl<T> fmt::Debug for Pending<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").finish_non_exhaustive()
    }
}

impl<T> fmt::Debug for Resolver<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resolver")
            .field("canceled", &self.is_canceled())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use futures::executor::block_on;

    use super::*;

    #[test]
    fn ready_completes_immediately() {
        assert_eq!(block_on(Pending::ready(Ok(7))), Ok(7));
        let err = CoreError::new("Offline", "", false);
        assert_eq!(block_on(Pending::<u8>::ready(Err(err.clone()))), Err(err));
    }

    #[test]
    fn resolves_from_another_thread() {
        let (resolver, pending) = Pending::<String>::channel();
        let t = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            resolver.resolve(Ok("done".to_owned()));
        });
        assert_eq!(block_on(pending), Ok("done".to_owned()));
        t.join().expect("resolver thread");
    }

    #[test]
    fn dropped_resolver_means_core_stopped() {
        let (resolver, pending) = Pending::<u32>::channel();
        drop(resolver);
        assert_eq!(block_on(pending), Err(CoreError::core_stopped()));

        let (resolver, pending) = Pending::<u32>::channel();
        let t = thread::spawn(move || drop(resolver));
        assert_eq!(block_on(pending), Err(CoreError::core_stopped()));
        t.join().expect("dropping thread");
    }

    #[test]
    fn resolver_sees_a_dropped_pending() {
        let (resolver, pending) = Pending::<u32>::channel();
        assert!(!resolver.is_canceled());
        drop(pending);
        assert!(resolver.is_canceled());
        // Resolving after the Pending is gone is a no-op, not a panic.
        resolver.resolve(Ok(1));
    }

    #[test]
    fn fused_after_completion() {
        let mut pending = Pending::ready(Ok(1_u8));
        assert!(!pending.is_terminated());
        assert_eq!(block_on(&mut pending), Ok(1));
        assert!(pending.is_terminated());
    }

    #[test]
    fn pending_and_resolver_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Pending<Vec<String>>>();
        assert_send::<Resolver<Vec<String>>>();
    }
}
