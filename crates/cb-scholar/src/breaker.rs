//! Per-source circuit breakers (DESIGN §4.10, §8.6).

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

use crate::SourceError;

/// The first cooldown after the breaker opens without a `Retry-After`.
pub(crate) const BASE_COOLDOWN: Duration = Duration::from_secs(30);
/// The longest cooldown (the doubling stops here).
pub(crate) const MAX_COOLDOWN: Duration = Duration::from_secs(30 * 60);
/// Consecutive failures that open the breaker.
pub(crate) const FAILURE_THRESHOLD: u32 = 3;
/// The longest `Retry-After` honoured. A larger (or hostile) value is capped, so deadline arithmetic on
/// `tokio::time::Instant` can never overflow (which would panic).
pub(crate) const MAX_RETRY_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// Opens on a single 429 (honoring `Retry-After`) or 3 consecutive failures; half-open after 30 s, the cooldown
/// doubling up to 30 min.
///
/// States: *closed* (requests flow; failures are counted), *open* until a deadline (requests are refused with
/// [`SourceError::CircuitOpen`]), and *half-open* once the deadline passes (requests flow again; the first success
/// closes the breaker and resets the cooldown to 30 s, the first failure re-opens it with the doubled cooldown). A
/// 429 opens it at once for its `Retry-After` (or the current cooldown when there is none, or when it is zero). The
/// cooldown doubles only when the breaker goes from closed or half-open to open. Answers of requests that were already
/// in flight when it opened never shorten or extend the open period and never double the cooldown: a late success
/// leaves it open (the 429's `Retry-After` stands), a late failure leaves the period as it is, and only a later 429
/// with a longer `Retry-After` lengthens it. Errors that mean the request was
/// never sent (`Offline`, `Disabled`, `Private`, `BudgetExhausted`, `CircuitOpen`) are not failures. All times are
/// `tokio::time::Instant`, so the breaker is deterministic under `tokio::time::pause`.
#[derive(Debug)]
pub struct Breaker {
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    failures: u32,
    open_until: Option<Instant>,
    next_cooldown: Duration,
    last_error: Option<String>,
    /// The source itself asked for the pause (a 429).
    asked: bool,
}

impl Breaker {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                failures: 0,
                open_until: None,
                next_cooldown: BASE_COOLDOWN,
                last_error: None,
                asked: false,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `Ok` when a request may be sent at `now` (closed or half-open), `Err(open_until)` while open.
    pub(crate) fn check(&self, now: Instant) -> Result<(), Instant> {
        match self.lock().open_until {
            Some(until) if now < until => Err(until),
            _ => Ok(()),
        }
    }

    /// Whether the breaker refuses requests at `now`.
    pub(crate) fn is_open(&self, now: Instant) -> bool {
        self.check(now).is_err()
    }

    /// A request answered at `now`: a closed or half-open breaker closes and the cooldown resets. While the breaker
    /// is open the request must have been sent before it opened (an open breaker sends nothing), so its late success
    /// changes nothing: the open period (a 429's `Retry-After`) stands.
    pub(crate) fn on_success(&self, now: Instant) {
        let mut s = self.lock();
        if s.open_until.is_some_and(|until| now < until) {
            return;
        }
        s.failures = 0;
        s.open_until = None;
        s.next_cooldown = BASE_COOLDOWN;
        s.last_error = None;
        s.asked = false;
    }

    /// Closes the breaker and forgets its failures, unless the source asked for the pause. For when no source at all
    /// answered: then the fault is most likely on this side, and the next attempt should not wait for it.
    pub(crate) fn forget_failures(&self) {
        let mut s = self.lock();
        if !s.asked {
            s.failures = 0;
            s.open_until = None;
            s.next_cooldown = BASE_COOLDOWN;
        }
    }

    /// A request failed at `now`; returns the deadline when this failure opened the breaker.
    pub(crate) fn on_failure(&self, err: &SourceError, now: Instant) -> Option<Instant> {
        let counts = matches!(
            err,
            SourceError::Http(_)
                | SourceError::RateLimited { .. }
                | SourceError::Timeout
                | SourceError::Parse(_)
        );
        if !counts {
            return None;
        }
        let mut s = self.lock();
        s.last_error = Some(err.to_string());
        if s.open_until.is_none_or(|until| now >= until) {
            s.asked = false;
        }
        s.asked |= matches!(err, SourceError::RateLimited { .. });
        let half_open = s.open_until.is_some_and(|until| now >= until);
        let already_open = s.open_until.is_some_and(|until| now < until);
        s.failures = s.failures.saturating_add(1);
        // `Retry-After: 0` (or a date in the past) counts as no `Retry-After`: the breaker still opens.
        let retry_after = match err {
            SourceError::RateLimited {
                retry_after: Some(d),
            } if !d.is_zero() => Some((*d).min(MAX_RETRY_AFTER)),
            _ => None,
        };
        let open_for = if retry_after.is_some() {
            retry_after
        } else if already_open {
            // A request sent before the breaker opened failed late: the open period stands.
            None
        } else if matches!(err, SourceError::RateLimited { .. })
            || half_open
            || s.failures >= FAILURE_THRESHOLD
        {
            Some(s.next_cooldown)
        } else {
            None
        }?;
        let until = now + open_for;
        // Never shorten an open period (a late failure of a request sent before the breaker opened).
        let until = s.open_until.map_or(until, |old| old.max(until));
        s.open_until = Some(until);
        s.failures = 0;
        // Only an opening doubles the cooldown; concurrent failures while open do not.
        if !already_open {
            s.next_cooldown = (s.next_cooldown * 2).min(MAX_COOLDOWN);
        }
        tracing::warn!(error = %err, open_for = ?until.saturating_duration_since(now), "scholarly source paused");
        Some(until)
    }

    /// The message of the last failure since the last success.
    pub(crate) fn last_error(&self) -> Option<String> {
        self.lock().last_error.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn failures_are_forgotten_but_not_a_429() {
        let t0 = Instant::now();
        let b = Breaker::new();
        for _ in 0..3 {
            b.on_failure(&SourceError::Timeout, t0);
        }
        assert!(b.is_open(t0));
        b.forget_failures();
        assert!(!b.is_open(t0));
        assert_eq!(b.on_failure(&SourceError::Timeout, t0), None, "counted from the start again");

        let b = Breaker::new();
        b.on_failure(&SourceError::RateLimited { retry_after: None }, t0);
        b.on_failure(&SourceError::Timeout, t0);
        b.forget_failures();
        assert!(b.is_open(t0));
    }

    #[tokio::test(start_paused = true)]
    async fn a_single_429_opens_for_retry_after() {
        let b = Breaker::new();
        let t0 = Instant::now();
        assert!(b.check(t0).is_ok());
        let until = b.on_failure(
            &SourceError::RateLimited {
                retry_after: Some(Duration::from_secs(120)),
            },
            t0,
        );
        assert_eq!(until, Some(t0 + Duration::from_secs(120)));
        assert_eq!(
            b.check(t0 + Duration::from_secs(119)),
            Err(t0 + Duration::from_secs(120))
        );
        assert!(b.is_open(t0 + Duration::from_secs(60)));
        assert!(
            b.check(t0 + Duration::from_secs(120)).is_ok(),
            "half-open after Retry-After"
        );
        assert_eq!(
            b.last_error().as_deref(),
            Some("the source asked us to slow down")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_429_without_retry_after_uses_the_cooldown() {
        let b = Breaker::new();
        let t0 = Instant::now();
        let until = b.on_failure(&SourceError::RateLimited { retry_after: None }, t0);
        assert_eq!(until, Some(t0 + BASE_COOLDOWN));
    }

    #[tokio::test(start_paused = true)]
    async fn three_consecutive_failures_open_and_success_resets() {
        let b = Breaker::new();
        let t0 = Instant::now();
        assert_eq!(b.on_failure(&SourceError::Http(503), t0), None);
        assert_eq!(b.on_failure(&SourceError::Timeout, t0), None);
        b.on_success(t0);
        assert_eq!(b.last_error(), None);
        assert_eq!(b.on_failure(&SourceError::Http(500), t0), None);
        assert_eq!(b.on_failure(&SourceError::Parse("x".into()), t0), None);
        assert!(b.check(t0).is_ok());
        assert_eq!(
            b.on_failure(&SourceError::Timeout, t0),
            Some(t0 + BASE_COOLDOWN)
        );
        assert!(b.is_open(t0));
    }

    #[tokio::test(start_paused = true)]
    async fn half_open_failures_double_the_cooldown_up_to_30_minutes() {
        let b = Breaker::new();
        let mut now = Instant::now();
        for _ in 0..3 {
            let _ = b.on_failure(&SourceError::Timeout, now);
        }
        let mut expected = BASE_COOLDOWN;
        let mut seen = Vec::new();
        for _ in 0..8 {
            let until = b.check(now).unwrap_err();
            assert_eq!(until - now, expected);
            seen.push(expected.as_secs());
            now = until; // half-open: one probe fails
            assert!(b.check(now).is_ok());
            let reopened = b.on_failure(&SourceError::Http(502), now).unwrap();
            expected = (expected * 2).min(MAX_COOLDOWN);
            assert_eq!(reopened - now, expected);
        }
        assert_eq!(seen, [30, 60, 120, 240, 480, 960, 1800, 1800]);
        // A successful probe closes it and the next trip starts at 30 s again.
        now += MAX_COOLDOWN;
        b.on_success(now);
        for _ in 0..3 {
            let _ = b.on_failure(&SourceError::Timeout, now);
        }
        assert_eq!(b.check(now).unwrap_err() - now, BASE_COOLDOWN);
    }

    #[tokio::test(start_paused = true)]
    async fn unsent_requests_are_not_failures() {
        let b = Breaker::new();
        let t0 = Instant::now();
        for e in [
            SourceError::Offline,
            SourceError::Disabled,
            SourceError::Private,
            SourceError::CircuitOpen {
                until: jiff::Timestamp::UNIX_EPOCH,
            },
        ] {
            for _ in 0..5 {
                assert_eq!(b.on_failure(&e, t0), None);
            }
        }
        assert!(b.check(t0).is_ok());
        assert_eq!(b.last_error(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_late_failure_never_shortens_an_open_period() {
        let b = Breaker::new();
        let t0 = Instant::now();
        let long = b
            .on_failure(
                &SourceError::RateLimited {
                    retry_after: Some(Duration::from_secs(600)),
                },
                t0,
            )
            .unwrap();
        let short = b
            .on_failure(
                &SourceError::RateLimited {
                    retry_after: Some(Duration::from_secs(1)),
                },
                t0,
            )
            .unwrap();
        assert_eq!(short, long);
    }

    #[tokio::test(start_paused = true)]
    async fn a_late_success_does_not_close_an_open_breaker() {
        let b = Breaker::new();
        let t0 = Instant::now();
        let until = b
            .on_failure(
                &SourceError::RateLimited {
                    retry_after: Some(Duration::from_secs(600)),
                },
                t0,
            )
            .unwrap();
        // A request sent before the 429 answers successfully a second later.
        b.on_success(t0 + Duration::from_secs(1));
        assert_eq!(b.check(t0 + Duration::from_secs(1)), Err(until));
        assert_eq!(
            b.last_error().as_deref(),
            Some("the source asked us to slow down")
        );
        // Once half-open, a success closes it.
        b.on_success(until);
        assert!(b.check(until).is_ok());
        assert_eq!(b.last_error(), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_429_with_a_zero_retry_after_still_opens() {
        let b = Breaker::new();
        let t0 = Instant::now();
        let until = b.on_failure(
            &SourceError::RateLimited {
                retry_after: Some(Duration::ZERO),
            },
            t0,
        );
        assert_eq!(until, Some(t0 + BASE_COOLDOWN));
        assert!(b.is_open(t0));
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_failures_while_open_double_the_cooldown_once() {
        let b = Breaker::new();
        let t0 = Instant::now();
        // Three 429s without Retry-After arrive at once: one opening, one doubling.
        for _ in 0..3 {
            let _ = b.on_failure(&SourceError::RateLimited { retry_after: None }, t0);
        }
        let until = b.check(t0).unwrap_err();
        assert_eq!(until, t0 + BASE_COOLDOWN);
        // The half-open probe fails: the next period is 60 s, not 240 s.
        let reopened = b.on_failure(&SourceError::Http(503), until).unwrap();
        assert_eq!(reopened - until, BASE_COOLDOWN * 2);
    }
}
