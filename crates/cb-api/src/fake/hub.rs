//! The event hub: every `subscribe()` gets its own unbounded channel; `emit` clones the event into each live one.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use cb_types::CoreEvent;

use crate::StreamHandle;

#[derive(Default)]
pub(super) struct Hub {
    subscribers: Mutex<Vec<async_channel::Sender<CoreEvent>>>,
}

impl Hub {
    fn lock(&self) -> MutexGuard<'_, Vec<async_channel::Sender<CoreEvent>>> {
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// A new event stream. Cancelling or dropping it closes its channel; the next `emit` forgets it.
    pub(super) fn subscribe(&self) -> StreamHandle<CoreEvent> {
        let (tx, rx) = async_channel::unbounded();
        self.lock().push(tx);
        StreamHandle::new(rx, Arc::new(|| {}))
    }

    /// Delivers `event` to every live subscriber, dropping closed ones.
    pub(super) fn emit(&self, event: &CoreEvent) {
        self.lock().retain(|tx| tx.try_send(event.clone()).is_ok());
    }

    /// Ends every stream (after the items already buffered), as a stopped core does.
    pub(super) fn close_all(&self) {
        for tx in self.lock().drain(..) {
            tx.close();
        }
    }

    /// `close_all` without waiting (emergency stop): skipped when another thread holds the list right now, in which
    /// case `shutdown` or dropping the core ends the streams.
    pub(super) fn try_close_all(&self) {
        let mut subscribers = match self.subscribers.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        for tx in subscribers.drain(..) {
            tx.close();
        }
    }
}
