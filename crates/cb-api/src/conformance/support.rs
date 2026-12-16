//! Runtime-neutral helpers for the conformance cases: a shared timer thread, timeouts, the shared event
//! subscription, unique tokens, and small wrappers around `CoreApi` calls that turn errors into case failures.

use std::cmp::{Ordering as CmpOrdering, Reverse};
use std::collections::BinaryHeap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use cb_types::{
    Capture, CoreEvent, DialogueId, EntryId, EntryOrigin, EntryQuery, EntrySummary, OpenedDoc,
    Page, Settings, SettingsEdit, SettingsOp, TurnStatus, UserQuestion,
};
use futures::channel::oneshot;
use futures::future::{Either, select};

use crate::{CoreApi, CoreError, Pending, StreamHandle};

/// How long one call may take before the case fails.
pub(super) const CALL_LIMIT: Duration = Duration::from_secs(15);
/// How long background work (enrichment, streaming) may take to reach the state a case waits for.
pub(super) const WORK_LIMIT: Duration = Duration::from_secs(20);
/// Upper bound for the body of a case that changes settings: with one call before it and the restore call after it
/// (`CALL_LIMIT` each) the case stays inside `CASE_LIMIT` (60 s), so its restore always runs.
pub(super) const BODY_LIMIT: Duration = Duration::from_secs(25);
/// Polling interval while waiting for background work.
const POLL: Duration = Duration::from_millis(25);

/// The settings the cases change (JSON pointers), put back by `restore_touched` if a case could not.
const TOUCHED: [&str; 4] = [
    "/ui/caret_blink",
    "/editor/measure_chars",
    "/ui/reduce_motion",
    "/network/offline",
];

/// One alarm of the shared timer.
struct Due {
    at: Instant,
    seq: u64,
    tx: oneshot::Sender<()>,
}

impl PartialEq for Due {
    fn eq(&self, other: &Self) -> bool {
        self.at == other.at && self.seq == other.seq
    }
}

impl Eq for Due {}

impl PartialOrd for Due {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}

impl Ord for Due {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        self.at.cmp(&other.at).then(self.seq.cmp(&other.seq))
    }
}

#[derive(Default)]
struct Alarms {
    heap: BinaryHeap<Reverse<Due>>,
    seq: u64,
}

/// One timer thread ("conformance-timer") shared by every `sleep` and `within` of the process, spawned on first use.
#[derive(Default)]
struct Timer {
    alarms: Mutex<Alarms>,
    wake: Condvar,
}

impl Timer {
    fn lock(&self) -> MutexGuard<'_, Alarms> {
        self.alarms.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A receiver that fires after `d`; `None` when `d` does not fit an `Instant`.
    fn add(&self, d: Duration) -> Option<oneshot::Receiver<()>> {
        let at = Instant::now().checked_add(d)?;
        let (tx, rx) = oneshot::channel();
        let mut alarms = self.lock();
        alarms.seq += 1;
        let seq = alarms.seq;
        alarms.heap.push(Reverse(Due { at, seq, tx }));
        drop(alarms);
        self.wake.notify_one();
        Some(rx)
    }

    /// Fires due alarms (outside the lock) and forgets the ones nobody waits for any more.
    fn run(&self) {
        loop {
            let fired: Vec<oneshot::Sender<()>> = {
                let mut alarms = self.lock();
                loop {
                    let now = Instant::now();
                    let mut fired = Vec::new();
                    while alarms.heap.peek().is_some_and(|Reverse(d)| d.at <= now) {
                        if let Some(Reverse(d)) = alarms.heap.pop() {
                            fired.push(d.tx);
                        }
                    }
                    if !fired.is_empty() {
                        break fired;
                    }
                    alarms.heap.retain(|Reverse(d)| !d.tx.is_canceled());
                    alarms = match alarms.heap.peek().map(|Reverse(d)| d.at) {
                        None => self
                            .wake
                            .wait(alarms)
                            .unwrap_or_else(PoisonError::into_inner),
                        Some(at) => {
                            self.wake
                                .wait_timeout(alarms, at.saturating_duration_since(now))
                                .unwrap_or_else(PoisonError::into_inner)
                                .0
                        }
                    };
                }
            };
            for tx in fired {
                let _ = tx.send(());
            }
        }
    }
}

/// The shared timer; `None` if its thread could not be spawned.
fn timer() -> Option<&'static Timer> {
    static TIMER: OnceLock<Option<Arc<Timer>>> = OnceLock::new();
    TIMER
        .get_or_init(|| {
            let timer = Arc::new(Timer::default());
            let worker = Arc::clone(&timer);
            std::thread::Builder::new()
                .name("conformance-timer".to_owned())
                .spawn(move || worker.run())
                .ok()
                .map(|_| timer)
        })
        .as_deref()
}

/// Fails the case with a formatted message unless the condition holds.
macro_rules! ensure {
    ($cond:expr, $($fmt:tt)+) => {
        if !$cond {
            return Err(format!($($fmt)+));
        }
    };
}
pub(super) use ensure;

/// Completes after `d`, on any executor (the shared timer thread fires a oneshot). Without a timer (its thread could
/// not be spawned) the future completes at once; callers bound their loops by `Instant` deadlines, so nothing spins
/// forever.
pub(super) fn sleep(d: Duration) -> impl Future<Output = ()> + Send + 'static {
    let alarm = timer().and_then(|t| t.add(d));
    async move {
        if let Some(rx) = alarm {
            let _ = rx.await;
        }
    }
}

/// `fut`, or an error naming `what` if it takes longer than `limit`. Without a timer `fut` is awaited without a
/// limit (a false timeout would be worse than none).
pub(super) async fn within<T>(
    limit: Duration,
    what: &str,
    fut: impl Future<Output = T>,
) -> Result<T, String> {
    let Some(rx) = timer().and_then(|t| t.add(limit)) else {
        return Ok(fut.await);
    };
    let alarm = async move {
        if rx.await.is_err() {
            // The timer is gone: never time out.
            futures::future::pending::<()>().await;
        }
    };
    let fut = pin!(fut);
    let alarm = pin!(alarm);
    match select(fut, alarm).await {
        Either::Left((value, _)) => Ok(value),
        Either::Right(_) => Err(format!("{what}: no answer within {limit:?}")),
    }
}

/// Puts back the settings the cases change (`TOUCHED`) where they differ from `before`. Runs after every case, so a
/// case cancelled by its time limit before its own restore cannot leave, say, Offline mode on. Best effort: a core
/// that does not answer is left as it is.
pub(super) async fn restore_touched(cx: &Ctx, before: &Settings) {
    let Ok(Ok(now)) = within(CALL_LIMIT, "settings", cx.api.settings()).await else {
        return;
    };
    let (Ok(was), Ok(is)) = (serde_json::to_value(before), serde_json::to_value(&now)) else {
        return;
    };
    let mut edit: Option<SettingsEdit> = None;
    for pointer in TOUCHED {
        let Some(old) = was
            .pointer(pointer)
            .filter(|old| is.pointer(pointer) != Some(*old))
        else {
            continue;
        };
        edit = Some(match edit {
            None => SettingsEdit::set(pointer, old.clone()),
            Some(e) => e.then(SettingsOp::Set {
                pointer: pointer.to_owned(),
                value: old.clone(),
            }),
        });
    }
    if let Some(edit) = edit {
        let _ = within(CALL_LIMIT, "update_settings", cx.api.update_settings(edit)).await;
    }
}

/// Calls `update_settings` once per edit, each from its own plain thread, released together, so the edits really
/// race (a core that applies an edit on the caller's thread is exercised too). Returns the `Pending`s in order.
pub(super) async fn update_settings_from_threads(
    api: &Arc<dyn CoreApi>,
    edits: Vec<SettingsEdit>,
) -> Result<Vec<Pending<Arc<Settings>>>, String> {
    let mut gates = Vec::new();
    let mut answers = Vec::new();
    for edit in edits {
        let (go_tx, go_rx) = oneshot::channel::<()>();
        let (done_tx, done_rx) = oneshot::channel();
        let api = Arc::clone(api);
        std::thread::Builder::new()
            .name("conformance-edit".to_owned())
            .spawn(move || {
                // Released by the go signal (or by its sender being dropped).
                let _ = futures::executor::block_on(go_rx);
                let _ = done_tx.send(api.update_settings(edit));
            })
            .map_err(|e| format!("could not start an edit thread: {e}"))?;
        gates.push(go_tx);
        answers.push(done_rx);
    }
    for go in gates {
        let _ = go.send(());
    }
    let mut out = Vec::new();
    for rx in answers {
        let pending = within(CALL_LIMIT, "update_settings (edit thread)", rx)
            .await?
            .map_err(|_| "an edit thread ended without calling update_settings".to_owned())?;
        out.push(pending);
    }
    Ok(out)
}

/// Awaits a request; a `CoreError` or a timeout fails the case.
pub(super) async fn ok<T>(what: &str, p: Pending<T>) -> Result<T, String> {
    within(CALL_LIMIT, what, p)
        .await?
        .map_err(|e| format!("{what} failed: {e}"))
}

/// Awaits a request that must fail; returns the error.
pub(super) async fn fails<T>(what: &str, p: Pending<T>) -> Result<CoreError, String> {
    match within(CALL_LIMIT, what, p).await? {
        Ok(_) => Err(format!("{what} succeeded but should have failed")),
        Err(e) => Ok(e),
    }
}

/// Runs one case with a time limit, catching panics.
pub(super) async fn run_case(
    name: &str,
    limit: Duration,
    case: impl Future<Output = Result<(), String>>,
) -> Result<(), String> {
    match within(limit, name, crate::guard::guarded(case)).await? {
        Ok(result) => result,
        Err(panic) => Err(format!("panicked: {panic}")),
    }
}

/// Shared state of one `run_all`: the API, its event stream, and the run's unique marker.
pub(super) struct Ctx {
    pub(super) api: Arc<dyn CoreApi>,
    events: StreamHandle<CoreEvent>,
    questions: Mutex<Vec<UserQuestion>>,
    mark: String,
    next: AtomicU32,
}

impl Ctx {
    pub(super) fn new(api: Arc<dyn CoreApi>) -> Self {
        let events = api.subscribe();
        let id = EntryId::new().as_uuid().simple().to_string();
        let tail: String = id.chars().rev().take(10).collect();
        Self {
            api,
            events,
            questions: Mutex::new(Vec::new()),
            mark: format!("cbconf{tail}"),
            next: AtomicU32::new(1),
        }
    }

    /// A word unique to this run and call (letters and digits only; never a prefix of another token).
    pub(super) fn token(&self) -> String {
        let n = self.next.fetch_add(1, Ordering::Relaxed);
        format!("{}x{n}z", self.mark)
    }

    fn stash(&self, e: &CoreEvent) {
        if let CoreEvent::Question(q) = e {
            self.questions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(q.clone());
        }
    }

    /// The next event matching `pred` (earlier events are skipped; questions are kept for `question`).
    pub(super) async fn wait_event(
        &self,
        what: &str,
        limit: Duration,
        pred: impl Fn(&CoreEvent) -> bool,
    ) -> Result<CoreEvent, String> {
        let deadline = Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("no {what} event within {limit:?}"));
            }
            match within(left, what, self.events.next()).await {
                Ok(Some(e)) => {
                    self.stash(&e);
                    if pred(&e) {
                        return Ok(e);
                    }
                }
                Ok(None) => return Err(format!("the event stream ended while waiting for {what}")),
                Err(_) => return Err(format!("no {what} event within {limit:?}")),
            }
        }
    }

    /// A question raised by the core (one seen earlier counts).
    pub(super) async fn question(&self, limit: Duration) -> Result<UserQuestion, String> {
        let seen = self
            .questions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        if let Some(q) = seen {
            return Ok(q);
        }
        match self
            .wait_event("Question", limit, |e| matches!(e, CoreEvent::Question(_)))
            .await?
        {
            CoreEvent::Question(q) => {
                self.questions
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .retain(|x| x.id != q.id);
                Ok(q)
            }
            _ => Err("expected a Question event".to_owned()),
        }
    }

    /// Polls `check` until it returns `Some`, or fails after `limit`.
    pub(super) async fn poll<T, F, Fut>(
        &self,
        what: &str,
        limit: Duration,
        mut check: F,
    ) -> Result<T, String>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<Option<T>, String>>,
    {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(v) = check().await? {
                return Ok(v);
            }
            if Instant::now() >= deadline {
                return Err(format!("{what}: still not the case after {limit:?}"));
            }
            sleep(POLL).await;
        }
    }

    /// A plain capture of `text` (not enriched).
    pub(super) fn new_capture(text: impl Into<String>) -> Capture {
        Capture {
            id: EntryId::new(),
            text: text.into(),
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

    /// `capture`, retried while it fails with a retryable error (as the CaptureBar does).
    pub(super) async fn capture(&self, c: &Capture) -> Result<EntrySummary, String> {
        let mut last = String::new();
        for _ in 0..8 {
            match within(CALL_LIMIT, "capture", self.api.capture(c.clone())).await? {
                Ok(s) => return Ok(s),
                Err(e) if e.retryable => last = e.to_string(),
                Err(e) => return Err(format!("capture failed: {e}")),
            }
        }
        Err(format!("capture kept failing: {last}"))
    }

    /// Entries whose text matches `text`, with `edit` applied to the query (everything up to 1000 results).
    pub(super) async fn find(
        &self,
        text: &str,
        edit: impl FnOnce(&mut EntryQuery),
    ) -> Result<Page<EntrySummary>, String> {
        let mut q = EntryQuery {
            text: Some(text.to_owned()),
            limit: 1000,
            ..EntryQuery::default()
        };
        edit(&mut q);
        ok("query_entries", self.api.query_entries(q)).await
    }

    pub(super) async fn library_dir(&self) -> Result<PathBuf, String> {
        Ok(ok("settings", self.api.settings()).await?.library_dir)
    }

    /// A new document in `dir` (the library root when `None`), opened.
    pub(super) async fn new_doc(
        &self,
        dir: Option<PathBuf>,
        title: &str,
    ) -> Result<OpenedDoc, String> {
        ok("new_doc", self.api.new_doc(dir, title.to_owned())).await
    }

    /// Waits until no turn of the dialogue is streaming.
    pub(super) async fn wait_idle(&self, id: DialogueId) -> Result<(), String> {
        self.poll("dialogue to stop streaming", WORK_LIMIT, || async move {
            let v = ok("dialogue", self.api.dialogue(id)).await?;
            Ok(v.turns
                .iter()
                .all(|t| t.status != TurnStatus::Streaming)
                .then_some(()))
        })
        .await
    }
}
