//! `StreamHandle<T>`: a cancellable stream that completes on any executor.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A cancellable stream (backed by `async_channel`). Dropping the handle cancels the producer.
///
/// The producer keeps the `async_channel::Sender` and ends the stream by dropping it. Cancelling (explicitly with
/// [`StreamHandle::cancel`] or by dropping the handle) runs the producer's cancel closure exactly once and closes the
/// channel, so the producer's next `send` fails even if it ignores the closure.
pub struct StreamHandle<T> {
    rx: async_channel::Receiver<T>,
    cancel: Arc<dyn Fn() + Send + Sync>,
    cancelled: AtomicBool,
}

impl<T> StreamHandle<T> {
    /// Wraps a receiver and the producer's cancel closure.
    ///
    /// The closure runs at most once, possibly on the UI thread (from `Drop`) and possibly after the producer already
    /// finished, so it must be cheap, non-blocking and harmless when late (typically `CancellationToken::cancel`).
    #[must_use]
    pub fn new(rx: async_channel::Receiver<T>, cancel: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            rx,
            cancel,
            cancelled: AtomicBool::new(false),
        }
    }

    /// The next item, or `None` once the producer finished (dropped its sender) or the stream was cancelled and every
    /// item already buffered was received.
    pub async fn next(&self) -> Option<T> {
        self.rx.recv().await.ok()
    }

    /// The next item if one is buffered right now, without waiting (`None` when empty or finished). The UI event pump
    /// uses it to coalesce a burst after an awaited [`StreamHandle::next`].
    pub fn try_next(&self) -> Option<T> {
        self.rx.try_recv().ok()
    }

    /// Cancels the producer: runs its cancel closure (once, however often this is called) and closes the channel.
    /// Items already buffered can still be received; then [`StreamHandle::next`] returns `None`.
    pub fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::AcqRel) {
            self.rx.close();
            (self.cancel)();
        }
    }
}

impl<T> Drop for StreamHandle<T> {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl<T> fmt::Debug for StreamHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamHandle")
            .field("buffered", &self.rx.len())
            .field("cancelled", &self.cancelled.load(Ordering::Acquire))
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::thread;

    use futures::executor::block_on;

    use super::*;

    fn counting_cancel() -> (Arc<AtomicUsize>, Arc<dyn Fn() + Send + Sync>) {
        let count = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&count);
        (
            count,
            Arc::new(move || {
                c.fetch_add(1, Ordering::SeqCst);
            }),
        )
    }

    #[test]
    fn yields_items_in_order_then_none() {
        let (tx, rx) = async_channel::unbounded();
        let (count, cancel) = counting_cancel();
        let handle = StreamHandle::new(rx, cancel);
        let producer = thread::spawn(move || {
            for i in 0..5 {
                tx.send_blocking(i).expect("send");
            }
        });
        let mut got = Vec::new();
        while let Some(i) = block_on(handle.next()) {
            got.push(i);
        }
        producer.join().expect("producer");
        assert_eq!(got, vec![0, 1, 2, 3, 4]);
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "finishing normally does not cancel"
        );
        drop(handle);
        assert_eq!(count.load(Ordering::SeqCst), 1, "drop cancels");
    }

    #[test]
    fn cancel_runs_once_and_closes_the_channel() {
        let (tx, rx) = async_channel::unbounded::<u32>();
        let (count, cancel) = counting_cancel();
        let handle = StreamHandle::new(rx, cancel);
        tx.send_blocking(1).expect("send before cancel");
        handle.cancel();
        handle.cancel();
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(
            tx.send_blocking(2).is_err(),
            "producer sees the closed channel"
        );
        // Buffered items survive the cancel; then the stream ends.
        assert_eq!(block_on(handle.next()), Some(1));
        assert_eq!(block_on(handle.next()), None);
        drop(handle);
        assert_eq!(
            count.load(Ordering::SeqCst),
            1,
            "drop after cancel does not cancel again"
        );
    }

    #[test]
    fn drop_cancels_the_producer() {
        let (tx, rx) = async_channel::bounded::<u32>(1);
        let (count, cancel) = counting_cancel();
        drop(StreamHandle::new(rx, cancel));
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(tx.send_blocking(1).is_err());
    }

    #[test]
    fn try_next_does_not_wait() {
        let (tx, rx) = async_channel::unbounded();
        let (_count, cancel) = counting_cancel();
        let handle = StreamHandle::new(rx, cancel);
        assert_eq!(handle.try_next(), None);
        tx.send_blocking("a").expect("send");
        tx.send_blocking("b").expect("send");
        assert_eq!(handle.try_next(), Some("a"));
        assert_eq!(handle.try_next(), Some("b"));
        assert_eq!(handle.try_next(), None);
    }

    #[test]
    fn handle_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<StreamHandle<Vec<String>>>();
    }
}
