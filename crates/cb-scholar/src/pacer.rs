//! The in-house pacer (replaces governor): a minimum interval between request starts plus a semaphore for concurrency
//! (DESIGN §4.10, §8.6, §12).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

/// A minimum interval between request starts plus a `Semaphore` for concurrency.
///
/// `Retry-After` pushes the next permitted start forward. All times are `tokio::time::Instant`, stored as milliseconds
/// since a `base: tokio::time::Instant` captured in [`Pacer::new`], so the pacer is deterministic under
/// `tokio::time::pause` (wall-clock time is never read). An HTTP-date `Retry-After` is converted once:
/// `Instant::now() + (date - SystemTime::now())` (the sources do that when they build
/// [`SourceError::RateLimited`](crate::SourceError::RateLimited)).
///
/// Starts are reserved first come, first served: the semaphore is fair, and each `acquire` claims the next free start
/// slot atomically before it sleeps, so concurrent callers are spaced by `min_interval` too. A caller dropped while
/// it sleeps still consumes its slot (the pacer errs on the slow side).
#[derive(Debug)]
pub struct Pacer {
    min_interval: Duration,
    sem: Arc<Semaphore>,
    base: Instant,
    /// Milliseconds since `base` of the next permitted start.
    next_start_ms: AtomicU64,
    /// Milliseconds since `base` of the end of the latest `Retry-After` deferral (0: none yet).
    deferred_ms: AtomicU64,
}

impl Pacer {
    /// A pacer allowing one start per `min_interval` and at most `concurrency` permits at once (at least one).
    #[must_use]
    pub fn new(min_interval: Duration, concurrency: u32) -> Self {
        let permits = usize::try_from(concurrency.max(1))
            .unwrap_or(1)
            .min(Semaphore::MAX_PERMITS);
        Self {
            min_interval,
            sem: Arc::new(Semaphore::new(permits)),
            base: Instant::now(),
            next_start_ms: AtomicU64::new(0),
            deferred_ms: AtomicU64::new(0),
        }
    }

    /// Waits for a concurrency slot and the next permitted start, then consumes the interval.
    pub async fn acquire(&self) -> PacerPermit {
        // The semaphore is never closed, so this cannot fail; if it ever did, the request proceeds unthrottled
        // rather than panicking.
        let permit = match Arc::clone(&self.sem).acquire_owned().await {
            Ok(p) => Some(p),
            Err(_) => {
                tracing::error!("pacer semaphore closed; continuing without a concurrency slot");
                None
            }
        };
        let start = self.reserve_start();
        let at = self.instant_at(start);
        if at > Instant::now() {
            tokio::time::sleep_until(at).await;
        }
        PacerPermit { _permit: permit }
    }

    /// Pushes the next permitted start to at least `t` (`Retry-After`); never pulls it earlier.
    pub fn defer_until(&self, t: Instant) {
        let ms = ceil_millis(t.saturating_duration_since(self.base));
        self.next_start_ms.fetch_max(ms, Ordering::AcqRel);
        self.deferred_ms.fetch_max(ms, Ordering::AcqRel);
    }

    /// The end of the latest [`defer_until`](Self::defer_until) (a `Retry-After`), if one is still ahead of `now`.
    /// Ordinary pacing (`min_interval`, queued callers) does not count: the hub uses this to refuse at once a request
    /// that would otherwise wait out a long `Retry-After`.
    pub(crate) fn deferred_until(&self, now: Instant) -> Option<Instant> {
        let at = self.instant_at(self.deferred_ms.load(Ordering::Acquire));
        (at > now).then_some(at)
    }

    /// `base` plus `ms` milliseconds (a far-future instant instead of an overflow).
    fn instant_at(&self, ms: u64) -> Instant {
        self.base
            .checked_add(Duration::from_millis(ms))
            .unwrap_or_else(|| Instant::now() + FAR_FUTURE)
    }

    /// Claims the next start slot (ms since `base`) and moves the next permitted start one interval past it.
    fn reserve_start(&self) -> u64 {
        let interval = ceil_millis(self.min_interval);
        let now = floor_millis(Instant::now().saturating_duration_since(self.base));
        let mut current = self.next_start_ms.load(Ordering::Acquire);
        loop {
            let start = current.max(now);
            let next = start.saturating_add(interval);
            match self.next_start_ms.compare_exchange_weak(
                current,
                next,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return start,
                Err(actual) => current = actual,
            }
        }
    }
}

/// Stands in for an instant too far ahead to represent (it cannot happen with `Retry-After` capped at a day).
const FAR_FUTURE: Duration = Duration::from_secs(365 * 86_400);

fn floor_millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn ceil_millis(d: Duration) -> u64 {
    let ms = floor_millis(d);
    if d.subsec_nanos().is_multiple_of(1_000_000) {
        ms
    } else {
        ms.saturating_add(1)
    }
}

/// Holds one concurrency slot (a tokio `OwnedSemaphorePermit`); dropping it frees the slot. The interval is consumed
/// at acquire.
#[derive(Debug)]
pub struct PacerPermit {
    _permit: Option<OwnedSemaphorePermit>,
}
