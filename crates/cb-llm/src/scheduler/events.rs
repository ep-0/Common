//! The job event channel (DESIGN §6.3): bounded 64 and coalesced. The lane task never waits on the consumer: when
//! the channel is full, deltas concatenate in a backlog (so the HTTP reader is never stalled), and whatever is left
//! when the job ends is delivered by a detached task that stops as soon as the consumer goes away.

use std::collections::VecDeque;

use async_channel::{Sender, TrySendError};

use crate::job::GenEvent;

/// Capacity of every job's event channel.
pub(crate) const EVENT_CAPACITY: usize = 64;

pub(crate) struct EventTx {
    tx: Sender<GenEvent>,
    backlog: VecDeque<GenEvent>,
}

impl EventTx {
    pub(crate) fn new(tx: Sender<GenEvent>) -> Self {
        Self {
            tx,
            backlog: VecDeque::new(),
        }
    }

    /// Queues `ev`; never waits.
    pub(crate) fn push(&mut self, ev: GenEvent) {
        if self.tx.is_closed() {
            self.backlog.clear();
            return;
        }
        if !self.backlog.is_empty() {
            match (self.backlog.back_mut(), ev) {
                (Some(GenEvent::Content(acc)), GenEvent::Content(d)) => acc.push_str(&d),
                (Some(GenEvent::Thinking(acc)), GenEvent::Thinking(d)) => acc.push_str(&d),
                (_, ev) => self.backlog.push_back(ev),
            }
        } else {
            self.backlog.push_back(ev);
        }
        self.flush();
    }

    fn flush(&mut self) {
        while let Some(ev) = self.backlog.pop_front() {
            match self.tx.try_send(ev) {
                Ok(()) => {}
                Err(TrySendError::Full(ev)) => {
                    self.backlog.push_front(ev);
                    break;
                }
                Err(TrySendError::Closed(_)) => {
                    self.backlog.clear();
                    break;
                }
            }
        }
    }

    /// The job is over: delivers what is left without blocking the caller, then closes the channel.
    pub(crate) fn close(mut self, rt: &tokio::runtime::Handle) {
        self.flush();
        if self.backlog.is_empty() || self.tx.is_closed() {
            return;
        }
        let Self { tx, backlog } = self;
        rt.spawn(async move {
            for ev in backlog {
                if tx.send(ev).await.is_err() {
                    break;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deltas_coalesce_while_the_consumer_is_behind_and_the_rest_arrives_after_close() {
        let (tx, rx) = async_channel::bounded(2);
        let mut ev = EventTx::new(tx);
        ev.push(GenEvent::Content("a".into()));
        ev.push(GenEvent::Content("b".into()));
        // Full now: these concatenate.
        ev.push(GenEvent::Content("c".into()));
        ev.push(GenEvent::Content("d".into()));
        ev.push(GenEvent::Thinking("t".into()));
        ev.close(&tokio::runtime::Handle::current());
        let mut got = Vec::new();
        while let Ok(e) = rx.recv().await {
            got.push(e);
        }
        assert_eq!(
            got,
            vec![
                GenEvent::Content("a".into()),
                GenEvent::Content("b".into()),
                GenEvent::Content("cd".into()),
                GenEvent::Thinking("t".into()),
            ]
        );
    }

    #[tokio::test]
    async fn a_gone_consumer_drops_everything() {
        let (tx, rx) = async_channel::bounded(1);
        drop(rx);
        let mut ev = EventTx::new(tx);
        ev.push(GenEvent::Content("a".into()));
        assert!(ev.backlog.is_empty());
        ev.close(&tokio::runtime::Handle::current());
    }
}
