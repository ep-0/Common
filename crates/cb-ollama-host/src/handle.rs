//! [`HostHandle`]: the supervisor's public face.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cb_types::{HostState, ShutdownReport, UserNotice};
use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::supervisor::{self, ChildCheck, Supervisor};
use crate::{HostConfig, HostDeps, KillSwitch, ServerChild};

/// How often `graceful_shutdown` looks for the child's confirmed exit.
const SHUTDOWN_POLL: Duration = Duration::from_millis(20);
/// Notices kept for a receiver that has not read them yet (the oldest are dropped beyond this).
const NOTICE_CAPACITY: usize = 16;

/// The OwnedChild lives in `inner.child: std::sync::Mutex<Option<OwnedChild>>`, never on the supervisor task's stack,
/// so a panic in the supervisor cannot drop it (`KillOnDropChild::drop` would kill the server, against B2). The
/// supervisor loop runs inside a panic guard and is restarted from the current state after a panic (Notice; at most 3
/// restarts per 10 minutes, then Unreachable with the child left running; the KillSwitch still kills it at quit).
/// Lock poisoning is ignored (`PoisonError::into_inner`): the `Option<OwnedChild>` is valid in every state.
///
/// The slot holds the [`ServerChild`] the [`crate::Spawner`] returned (an [`crate::OwnedChild`] in production).
#[derive(Clone)]
pub struct HostHandle {
    inner: Arc<HostInner>,
}

/// Shared state of one host supervisor.
pub(crate) struct HostInner {
    state: watch::Sender<HostState>,
    /// Bumped on every new server (spawn, respawn, takeover, an external server reappearing).
    instance: AtomicU64,
    /// Models loaded by our requests on the current instance.
    ours: Mutex<HashSet<String>>,
    /// The child slot (see [`HostHandle`]).
    pub(crate) child: Mutex<Option<Box<dyn ServerChild>>>,
    pub(crate) shutting_down: AtomicBool,
    pub(crate) kill: KillSwitch,
    /// `retry_now` requests; each is acknowledged once the supervisor has taken it.
    retry: mpsc::UnboundedSender<oneshot::Sender<()>>,
    /// Wakes the supervisor out of a wait (shutdown).
    pub(crate) wake: Notify,
    /// False once the supervisor task has ended (Stopping done, or given up after repeated panics).
    pub(crate) supervisor_alive: AtomicBool,
    /// User-facing notices besides the state (see [`HostHandle::notices`]).
    notices: broadcast::Sender<UserNotice>,
    /// Subscribed at start, so the first `notices()` caller also gets what was raised before it asked.
    first_notices: Mutex<Option<broadcast::Receiver<UserNotice>>>,
}

impl HostInner {
    /// Publishes `next` unless shutdown has begun (then `Stopping` stays). The check runs under the watch's own write
    /// lock, so a state computed before `begin_shutdown` can never overwrite `Stopping`.
    pub(crate) fn publish(&self, next: HostState) {
        let shutting_down = &self.shutting_down;
        let mut published = None;
        self.state.send_if_modified(|current| {
            let next = if shutting_down.load(Ordering::SeqCst) {
                HostState::Stopping
            } else {
                next
            };
            if *current == next {
                false
            } else {
                *current = next.clone();
                published = Some(next);
                true
            }
        });
        if let Some(state) = published {
            tracing::info!(?state, "Ollama host state");
        }
    }

    pub(crate) fn state(&self) -> HostState {
        self.state.borrow().clone()
    }

    /// Raises a notice (never blocks; with no receiver left it is only logged).
    pub(crate) fn notify(&self, notice: UserNotice) {
        tracing::info!(level = ?notice.level, title = %notice.title, body = %notice.body, "Ollama host notice");
        let _ = self.notices.send(notice);
    }

    pub(crate) fn instance(&self) -> u64 {
        self.instance.load(Ordering::SeqCst)
    }

    /// A new server instance: bumps the counter and empties "ours" under the same lock, so a `note_loaded_by_us`
    /// for the old instance can never land in the new set.
    pub(crate) fn new_instance(&self) -> u64 {
        let mut ours = self.ours();
        ours.clear();
        self.instance.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst) || self.kill.is_fired()
    }

    pub(crate) fn begin_shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.state.send_if_modified(|current| {
            if *current == HostState::Stopping {
                false
            } else {
                *current = HostState::Stopping;
                true
            }
        });
        self.wake.notify_one();
    }

    pub(crate) fn lock_child(&self) -> MutexGuard<'_, Option<Box<dyn ServerChild>>> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ours(&self) -> MutexGuard<'_, HashSet<String>> {
        self.ours.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl HostHandle {
    /// Starts the supervisor on `rt` and returns at once (never blocks); the first state is `Probing`.
    pub fn start(
        cfg: HostConfig,
        deps: HostDeps,
        kill: KillSwitch,
        rt: &tokio::runtime::Handle,
    ) -> HostHandle {
        let (retry_tx, retry_rx) = mpsc::unbounded_channel();
        let (notices, first_notices) = broadcast::channel(NOTICE_CAPACITY);
        let inner = Arc::new(HostInner {
            state: watch::Sender::new(HostState::Probing),
            instance: AtomicU64::new(0),
            ours: Mutex::new(HashSet::new()),
            child: Mutex::new(None),
            shutting_down: AtomicBool::new(false),
            kill,
            retry: retry_tx,
            wake: Notify::new(),
            supervisor_alive: AtomicBool::new(true),
            notices,
            first_notices: Mutex::new(Some(first_notices)),
        });
        let supervisor = Supervisor::new(inner.clone(), cfg, deps, retry_rx);
        rt.spawn(supervisor::run_guarded(supervisor));
        HostHandle { inner }
    }

    pub fn state(&self) -> HostState {
        self.inner.state()
    }

    pub fn watch(&self) -> tokio::sync::watch::Receiver<HostState> {
        self.inner.state.subscribe()
    }

    /// Additive (not in §4.6; recorded as a contract-change request): the notices the host raises besides its state,
    /// for cb-core to forward as `CoreEvent::Notice`:
    /// - Info "Ollama runs on a private port": "Port 11434 is used by another program; Common Book runs its own Ollama
    ///   on <port>" (§7.1 port check; once per session);
    /// - Info "Your models may be in the Ollama app" with §7.1 step 2's guidance text and `NoticeAction::StartOllama`
    ///   ("Check again"): our server lists none of the configured models, no custom folder of the tray was found
    ///   (`ModelsDirHint::Default`) and the tray is installed but not running;
    /// - Info "Common Book recovered from an internal error": the supervisor was restarted after a panic (§4.6).
    ///
    /// The first call returns a receiver that also holds the notices raised since [`HostHandle::start`] (at most 16;
    /// a slow receiver loses the oldest, `RecvError::Lagged`); later calls see only newer ones.
    pub fn notices(&self) -> broadcast::Receiver<UserNotice> {
        let first = self
            .inner
            .first_notices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        first.unwrap_or_else(|| self.inner.notices.subscribe())
    }

    /// Server instance id; bumps on every new server (spawn, respawn, takeover, an external server reappearing).
    /// 0 until the first server answers.
    pub fn instance(&self) -> u64 {
        self.inner.instance()
    }

    /// "Ours" tracking (§6.2): a model joins when a request we sent loaded it on the current instance (decided by
    /// `cb_llm::gate`), and leaves when `/api/ps` stops listing it (it expired or someone unloaded it). The whole set is
    /// cleared when `instance()` changes, so after a reapServers takeover nothing on the tray's server counts as ours.
    /// Ignored when `instance` is stale.
    pub fn note_loaded_by_us(&self, model: &str, instance: u64) {
        let mut ours = self.inner.ours();
        if self.inner.instance() == instance {
            ours.insert(model.to_owned());
        } else {
            tracing::debug!(
                model,
                instance,
                "ignored a load noted for a previous server instance"
            );
        }
    }

    pub fn note_unloaded(&self, model: &str) {
        self.inner.ours().remove(model);
    }

    pub fn is_ours(&self, model: &str) -> bool {
        self.inner.ours().contains(model)
    }

    pub fn ours(&self) -> Vec<String> {
        let mut models: Vec<String> = self.inner.ours().iter().cloned().collect();
        models.sort();
        models
    }

    /// `NoticeAction::StartOllama` / `CoreApi::retry_ollama`: re-probe now; if nothing answers and `allow_spawn`, spawn
    /// our own serve (the normal state machine, respawn limits included). Never launches the tray app. No-op while
    /// Stopping.
    ///
    /// Resolves once the supervisor has taken the request: at once when it is already busy (probing, starting a
    /// server, or connected), or when its re-probe begins if it was waiting (Unreachable, NotInstalled, a backoff).
    /// The outcome arrives through [`HostHandle::watch`].
    pub async fn retry_now(&self) {
        if self.inner.stop_requested() {
            return;
        }
        let (ack, taken) = oneshot::channel();
        if self.inner.retry.send(ack).is_err() {
            tracing::warn!("the Ollama host supervisor is not running; retry ignored");
            return;
        }
        // An error means the supervisor dropped the request (shutdown, or it stopped); nothing else to do.
        let _ = taken.await;
    }

    /// Synchronous, lock-free, idempotent: sets `shutting_down` and publishes `HostState::Stopping`. Called by
    /// `graceful_shutdown` and by `CoreApi::emergency_stop` BEFORE `KillSwitch::fire()`, so a deliberate kill is never
    /// handled like reapServers or a crash (no re-probe, no takeover, no respawn). The supervisor also checks
    /// `KillSwitch::is_fired()` before classifying any child exit, so the panic hook's `fire()` (which cannot reach the
    /// HostHandle) is treated the same way.
    ///
    /// It takes none of this crate's locks (not the child slot) and never awaits. Publishing takes the state channel's
    /// internal write lock for a compare and a clone; that lock is otherwise held only by readers of the state, for
    /// as long as they keep a `watch::Ref` or run a `wait_for` predicate. So the wait is bounded by the longest of
    /// those: receivers must not keep a `borrow()` across other work or run slow `wait_for` predicates
    /// ([`HostHandle::state`] clones at once).
    pub fn begin_shutdown(&self) {
        self.inner.begin_shutdown();
    }

    /// `begin_shutdown()`; OWNED: `KillSwitch::fire()` and wait (within `budget`) for the child to leave the Job.
    /// EXTERNAL: nothing; unloading our models is cb-llm's job (`Scheduler::release_models`, through the gate), which
    /// cb-core runs before this. The host never sends model requests itself.
    ///
    /// `mode` is `owned` when a server of ours existed, else `external` when one was connected, else `none`;
    /// `killed` says whether our server's job was terminated; `unloaded` is always empty. The switch is fired in every
    /// mode (it is armed only in OWNED mode), so a spawn racing with the quit is terminated as soon as it is armed.
    pub async fn graceful_shutdown(&self, budget: Duration) -> ShutdownReport {
        let started = Instant::now();
        let before = self.inner.state();
        let had_child = self.inner.lock_child().is_some();
        let was_armed = self.inner.kill.is_armed();
        self.inner.begin_shutdown();
        let terminated = self.inner.kill.fire();
        self.inner.wake.notify_one();

        let owned = had_child || was_armed || terminated;
        if owned {
            let deadline = started + budget;
            while !self.child_gone() {
                if Instant::now() >= deadline {
                    tracing::warn!(
                        ?budget,
                        "our Ollama server had not left its Job by the shutdown budget"
                    );
                    break;
                }
                tokio::time::sleep(SHUTDOWN_POLL).await;
            }
        }

        let mode = if owned {
            "owned"
        } else if matches!(before, HostState::External { .. }) {
            "external"
        } else {
            "none"
        };
        ShutdownReport {
            mode: mode.to_owned(),
            unloaded: Vec::new(),
            killed: owned && (terminated || (had_child && self.inner.kill.is_fired())),
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    /// Whether the child slot is empty. While the supervisor runs, it confirms the exit and reaps the child; once it
    /// has stopped (after repeated panics) the shutdown confirms the exit here instead.
    fn child_gone(&self) -> bool {
        if self.inner.supervisor_alive.load(Ordering::SeqCst) {
            return self.inner.lock_child().is_none();
        }
        match supervisor::check_child(&self.inner) {
            ChildCheck::None => true,
            ChildCheck::Running => false,
            ChildCheck::Exited(code, child) => {
                drop(child);
                self.inner.kill.disarm();
                tracing::info!(code, "our Ollama server has exited");
                true
            }
        }
    }

    /// Test access to the child slot.
    #[cfg(test)]
    pub(crate) fn has_child(&self) -> bool {
        self.inner.lock_child().is_some()
    }
}
