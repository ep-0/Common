//! A line for work on the essays' files: one thing at a time, in the order it was asked for.
//!
//! Requests run on several threads, so a save asked for first could otherwise write its older text last, and an essay
//! opened again right after it was closed could be read before its last words were in the file.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use tokio::sync::{Mutex, OwnedMutexGuard};

#[derive(Default)]
pub(crate) struct Line(Arc<Mutex<()>>);

/// A place in the line. Whoever is next waits until this is dropped.
pub(crate) enum Turn {
    Waiting(Pin<Box<dyn Future<Output = OwnedMutexGuard<()>> + Send>>),
    Here(#[allow(dead_code, reason = "held until the work is done")] OwnedMutexGuard<()>),
}

impl Line {
    /// Takes the next place. Called where the request is made, not where it runs.
    pub(crate) fn join(&self) -> Turn {
        let mut waiting = Box::pin(Arc::clone(&self.0).lock_owned());
        // The lock serves whoever asked first, and asking is the first poll.
        match waiting.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(here) => Turn::Here(here),
            Poll::Pending => Turn::Waiting(waiting),
        }
    }
}

impl Turn {
    /// Waits for everything asked for before.
    pub(crate) async fn come(&mut self) {
        if let Turn::Waiting(waiting) = self {
            let here = waiting.await;
            *self = Turn::Here(here);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_done_in_the_order_it_was_asked_for() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(3).build().expect("a runtime");
        let (line, done) = (Line::default(), Arc::new(std::sync::Mutex::new(Vec::new())));
        let mut turns: Vec<_> = (0..4).map(|n| (n, line.join())).collect();
        // One gives up its place.
        drop(turns.remove(2));
        // The one asked for last starts first.
        turns.reverse();
        let work: Vec<_> = turns
            .into_iter()
            .map(|(n, mut turn)| {
                let done = Arc::clone(&done);
                rt.spawn(async move {
                    turn.come().await;
                    tokio::task::yield_now().await;
                    done.lock().expect("kept").push(n);
                })
            })
            .collect();
        for w in work {
            rt.block_on(w).expect("done");
        }
        assert_eq!(*done.lock().expect("kept"), [0, 1, 3]);
    }
}
