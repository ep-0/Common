//! Host-group rate gates (DESIGN §4.10, §8.6): Wikipedia, Wikiquote and Wikidata share one gate.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::{HostGroup, Pacer, PacerPermit};

/// Requests in flight at once for the Wikimedia gate.
pub(crate) const WIKIMEDIA_CONCURRENCY: u32 = 3;
/// Request starts per sliding minute for the Wikimedia gate (the policy-compliant-UA tier).
pub(crate) const WIKIMEDIA_PER_MINUTE: usize = 200;

/// Per [`HostGroup`]: a [`Pacer`] plus a sliding-window counter. The Wikimedia gate allows at most 3 requests in
/// flight and 200 request starts per minute.
#[derive(Debug)]
pub struct RateGate {
    pacer: Pacer,
    per_window: usize,
    window: Duration,
    /// Start times within the current window, oldest first.
    starts: Mutex<VecDeque<Instant>>,
}

impl RateGate {
    /// A gate with `concurrency` slots and at most `per_window` starts in any `window`.
    pub(crate) fn new(concurrency: u32, per_window: usize, window: Duration) -> Self {
        Self {
            pacer: Pacer::new(Duration::ZERO, concurrency),
            per_window: per_window.max(1),
            window,
            starts: Mutex::new(VecDeque::new()),
        }
    }

    /// The gate of a host group.
    pub(crate) fn for_group(group: HostGroup) -> Self {
        match group {
            HostGroup::Wikimedia => Self::new(
                WIKIMEDIA_CONCURRENCY,
                WIKIMEDIA_PER_MINUTE,
                Duration::from_secs(60),
            ),
        }
    }

    /// Waits for a concurrency slot and for room in the sliding window, then records the start.
    pub(crate) async fn acquire(&self) -> PacerPermit {
        let permit = self.pacer.acquire().await;
        loop {
            let wait_until = {
                let mut starts = self.starts.lock().unwrap_or_else(PoisonError::into_inner);
                let now = Instant::now();
                while starts
                    .front()
                    .is_some_and(|&t| now.saturating_duration_since(t) >= self.window)
                {
                    starts.pop_front();
                }
                if starts.len() < self.per_window {
                    starts.push_back(now);
                    None
                } else {
                    starts.front().map(|&t| t + self.window)
                }
            };
            match wait_until {
                Some(t) => tokio::time::sleep_until(t).await,
                None => return permit,
            }
        }
    }

    /// Pushes the gate's next start to at least `t` (a `Retry-After` from any source in the group).
    pub(crate) fn defer_until(&self, t: Instant) {
        self.pacer.defer_until(t);
    }

    /// The end of the group's latest `Retry-After` deferral, if it is still ahead of `now`.
    pub(crate) fn deferred_until(&self, now: Instant) -> Option<Instant> {
        self.pacer.deferred_until(now)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn at_most_three_in_flight() {
        let gate = Arc::new(RateGate::for_group(HostGroup::Wikimedia));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let release = Arc::new(tokio::sync::Notify::new());
        for i in 0..5 {
            let gate = Arc::clone(&gate);
            let tx = tx.clone();
            let release = Arc::clone(&release);
            tokio::spawn(async move {
                let permit = gate.acquire().await;
                let _ = tx.send(i);
                release.notified().await;
                drop(permit);
            });
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        let mut got = Vec::new();
        while let Ok(i) = rx.try_recv() {
            got.push(i);
        }
        assert_eq!(got.len(), 3, "{got:?}");
        release.notify_one();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(
            rx.try_recv().is_ok(),
            "a freed slot lets the fourth request in"
        );
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn at_most_200_starts_per_minute() {
        let gate = RateGate::for_group(HostGroup::Wikimedia);
        let t0 = Instant::now();
        let mut starts = Vec::new();
        for _ in 0..450 {
            let p = gate.acquire().await;
            starts.push(Instant::now());
            drop(p);
        }
        // The first 200 start at once, the next 200 a minute later, the rest two minutes later.
        assert_eq!(starts[199], t0);
        assert_eq!(starts[200], t0 + Duration::from_secs(60));
        assert_eq!(starts[399], t0 + Duration::from_secs(60));
        assert_eq!(starts[400], t0 + Duration::from_secs(120));
        for (i, &s) in starts.iter().enumerate() {
            let in_window = starts[..=i]
                .iter()
                .filter(|&&t| s.saturating_duration_since(t) < Duration::from_secs(60))
                .count();
            assert!(
                in_window <= 200,
                "start {i}: {in_window} starts in one minute"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn retry_after_defers_the_whole_group() {
        let gate = RateGate::for_group(HostGroup::Wikimedia);
        let t0 = Instant::now();
        assert_eq!(gate.deferred_until(t0), None);
        gate.defer_until(t0 + Duration::from_secs(7));
        assert_eq!(gate.deferred_until(t0), Some(t0 + Duration::from_secs(7)));
        drop(gate.acquire().await);
        assert_eq!(Instant::now(), t0 + Duration::from_secs(7));
        assert_eq!(gate.deferred_until(Instant::now()), None);
    }
}
