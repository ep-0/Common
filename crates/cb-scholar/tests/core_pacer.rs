//! The public pacer API under paused time (§12): starts spaced by `min_interval`, `defer_until` honoured (an
//! HTTP-date `Retry-After` is converted once, into a `tokio::time::Instant`), and dropping a `PacerPermit` frees its
//! slot.

use std::sync::Arc;
use std::time::Duration;

use cb_scholar::Pacer;
use tokio::time::Instant;

#[tokio::test(start_paused = true)]
async fn starts_are_spaced_by_the_minimum_interval() {
    let pacer = Pacer::new(Duration::from_millis(100), 4);
    let t0 = Instant::now();
    let mut starts = Vec::new();
    for _ in 0..5 {
        let permit = pacer.acquire().await;
        starts.push(Instant::now() - t0);
        drop(permit);
    }
    let ms: Vec<u128> = starts.iter().map(Duration::as_millis).collect();
    assert_eq!(ms, [0, 100, 200, 300, 400]);
}

#[tokio::test(start_paused = true)]
async fn concurrent_callers_are_spaced_too() {
    let pacer = Arc::new(Pacer::new(Duration::from_secs(1), 8));
    let t0 = Instant::now();
    let mut tasks = Vec::new();
    for _ in 0..4 {
        let pacer = Arc::clone(&pacer);
        tasks.push(tokio::spawn(async move {
            let _permit = pacer.acquire().await;
            Instant::now() - t0
        }));
    }
    let mut starts = Vec::new();
    for t in tasks {
        starts.push(t.await.unwrap().as_secs());
    }
    starts.sort_unstable();
    assert_eq!(starts, [0, 1, 2, 3]);
}

#[tokio::test(start_paused = true)]
async fn an_idle_pacer_does_not_make_up_for_lost_time() {
    let pacer = Pacer::new(Duration::from_secs(1), 1);
    drop(pacer.acquire().await);
    tokio::time::sleep(Duration::from_secs(10)).await;
    let t = Instant::now();
    drop(pacer.acquire().await);
    assert_eq!(Instant::now(), t, "the interval has long passed");
    drop(pacer.acquire().await);
    assert_eq!(Instant::now(), t + Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn defer_until_pushes_the_next_start_and_never_pulls_it_back() {
    let pacer = Pacer::new(Duration::from_millis(100), 2);
    let t0 = Instant::now();
    pacer.defer_until(t0 + Duration::from_secs(5));
    pacer.defer_until(t0 + Duration::from_secs(2)); // earlier: ignored
    drop(pacer.acquire().await);
    assert_eq!(Instant::now(), t0 + Duration::from_secs(5));
    drop(pacer.acquire().await);
    assert_eq!(
        Instant::now(),
        t0 + Duration::from_secs(5) + Duration::from_millis(100)
    );
    // Sub-millisecond deadlines are rounded up, never down.
    let t1 = Instant::now();
    pacer.defer_until(t1 + Duration::from_micros(1_500));
    drop(pacer.acquire().await);
    assert_eq!(Instant::now(), t1 + Duration::from_millis(100));
    let t2 = Instant::now();
    pacer.defer_until(t2 + Duration::from_micros(100_500));
    drop(pacer.acquire().await);
    assert_eq!(Instant::now(), t2 + Duration::from_millis(101));
}

/// An HTTP-date `Retry-After` is turned into a delay once, when the response arrives
/// (`date - SystemTime::now()`); the pacer then works on `tokio::time::Instant` only, so the deferral is exact under
/// paused time and unaffected by wall-clock changes.
#[tokio::test(start_paused = true)]
async fn a_retry_after_date_defers_by_its_delay() {
    let pacer = Pacer::new(Duration::ZERO, 1);
    let delay = Duration::from_secs(30); // e.g. "Sun, 06 Nov 1994 08:50:07 GMT" received at 08:49:37
    let t0 = Instant::now();
    pacer.defer_until(t0 + delay);
    tokio::time::sleep(Duration::from_secs(10)).await;
    drop(pacer.acquire().await);
    assert_eq!(Instant::now(), t0 + delay);
}

#[tokio::test(start_paused = true)]
async fn dropping_a_permit_frees_its_slot() {
    let pacer = Arc::new(Pacer::new(Duration::ZERO, 2));
    let a = pacer.acquire().await;
    let b = pacer.acquire().await;
    let waiter = {
        let pacer = Arc::clone(&pacer);
        tokio::spawn(async move {
            let _c = pacer.acquire().await;
            Instant::now()
        })
    };
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!waiter.is_finished(), "both slots are taken");
    let t = Instant::now();
    drop(a);
    assert_eq!(waiter.await.unwrap(), t);
    drop(b);
}

#[tokio::test(start_paused = true)]
async fn zero_concurrency_still_allows_one_request() {
    let pacer = Pacer::new(Duration::ZERO, 0);
    let t = Instant::now();
    drop(pacer.acquire().await);
    drop(pacer.acquire().await);
    assert_eq!(Instant::now(), t);
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_acquire_releases_its_slot() {
    let pacer = Arc::new(Pacer::new(Duration::from_secs(10), 1));
    drop(pacer.acquire().await); // the next start is at +10 s
    let p = Arc::clone(&pacer);
    let waiting = tokio::spawn(async move { drop(p.acquire().await) });
    tokio::time::sleep(Duration::from_secs(1)).await;
    waiting.abort();
    let _ = waiting.await;
    // The aborted caller had reserved the +10 s start; the next one starts an interval later.
    let t0 = Instant::now();
    let _permit = tokio::time::timeout(Duration::from_secs(60), pacer.acquire())
        .await
        .expect("the slot of the aborted caller was released");
    assert_eq!(Instant::now() - t0, Duration::from_secs(19));
}
