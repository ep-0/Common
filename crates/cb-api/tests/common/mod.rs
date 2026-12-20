//! Helpers shared by the FakeCore integration tests (each test file uses a subset).
#![allow(dead_code)]

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cb_api::fake::{self, FakeScript};
use cb_api::{CoreApi, CoreError, Pending, StreamHandle};
use cb_types::{Capture, CoreEvent, EntryId, EntryOrigin, EntrySummary, HostState};

/// An empty script: no entries, no dialogues, no library nodes, no questions, no latency.
pub fn empty_script() -> FakeScript {
    FakeScript {
        entries: Vec::new(),
        dialogues: Vec::new(),
        tokens_per_s: 40.0,
        fail_rate: 0.0,
        host: HostState::External {
            version: "0.40.14".to_owned(),
        },
        latency: Duration::ZERO,
        library: Vec::new(),
        questions: Vec::new(),
        fail_captures: 0,
        on_battery: false,
        no_models: false,
    }
}

pub fn start_empty() -> Arc<dyn CoreApi> {
    fake::start(empty_script())
}

/// Awaits a `Pending` on the calling thread (no tokio).
pub fn wait<T>(p: Pending<T>) -> Result<T, CoreError> {
    futures::executor::block_on(p)
}

/// Awaits a `Pending` that must succeed.
pub fn get<T>(p: Pending<T>) -> T {
    match wait(p) {
        Ok(v) => v,
        Err(e) => panic!("request failed: {e}"),
    }
}

/// Awaits a `Pending` that must fail.
pub fn err<T>(p: Pending<T>) -> CoreError {
    match wait(p) {
        Ok(_) => panic!("request succeeded but should have failed"),
        Err(e) => e,
    }
}

pub fn capture_of(text: &str) -> Capture {
    Capture {
        id: EntryId::new(),
        text: text.to_owned(),
        origin: EntryOrigin::QuickCapture,
        kind_hint: None,
        author: None,
        work: None,
        locator: None,
        user_source: None,
        tags: Vec::new(),
        private: false,
        enrich: false,
        context: None,
    }
}

pub fn capture(api: &Arc<dyn CoreApi>, text: &str) -> EntrySummary {
    get(api.capture(capture_of(text)))
}

/// The first event (from now on) matching `pred`, waiting at most `limit`.
pub fn wait_for(
    events: &StreamHandle<CoreEvent>,
    limit: Duration,
    pred: impl Fn(&CoreEvent) -> bool,
) -> Option<CoreEvent> {
    let deadline = Instant::now() + limit;
    loop {
        while let Some(e) = events.try_next() {
            if pred(&e) {
                return Some(e);
            }
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Every event that arrives within `window`.
pub fn collect(events: &StreamHandle<CoreEvent>, window: Duration) -> Vec<CoreEvent> {
    let deadline = Instant::now() + window;
    let mut out = Vec::new();
    loop {
        while let Some(e) = events.try_next() {
            out.push(e);
        }
        if Instant::now() >= deadline {
            return out;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// Polls `check` until it returns `Some`, panicking after `limit`.
pub fn until<T>(what: &str, limit: Duration, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + limit;
    loop {
        if let Some(v) = check() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}
