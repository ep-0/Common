//! The host state machine of §7.1 (private; owned by the `ollama-host` unit).
//!
//! Probing -> External / tray wait / installer backoff / Unreachable / locate exe (NotInstalled) / port check
//! (private-port fallback for a `HostSource::Default` host) / spawn -> Starting -> Owned, with the takeover, respawn
//! (3 per 10 minutes), early-exit, empty-`/api/tags` and Stopping rules. It runs on the runtime handed to
//! `HostHandle::start`, catches its own panics and restarts from the current state (at most 3 restarts per 10
//! minutes), and keeps the `OwnedChild` in `HostHandle`'s child slot, never on its own stack.
//!
//! The machine is a loop over [`Phase`]: each step does one bounded piece of work (one probe, one tick of a wait) and
//! returns the next phase, which is committed only after the step returns, so a restart after a panic resumes the
//! step that panicked. All waiting uses `tokio::time`; every call into [`ProcessScan`] or [`crate::Spawner`] (sync,
//! possibly slow: process lists, registry, CreateProcess) runs on the blocking pool.
//!
//! Choices the design leaves open:
//! - While Unreachable or NotInstalled the supervisor keeps re-probing in the background (2 s doubling to 30 s), so a
//!   server the user starts is found without a click; only `retry_now` may lead to a spawn from there.
//! - An External server is health-probed every 5 s. A probe that is refused (nothing listens) or answered by something
//!   that is not Ollama means the server went away: if an Ollama answers again on the confirming probe 250 ms later,
//!   it is a new server (new instance, "ours" cleared) even with the same version. A probe that only timed out means a
//!   busy server and changes nothing. A changed version is a new server too. Two failed probes in a row: it is gone.
//! - A lost External server is re-probed after 2, 4, 8, 16 and 30 s (Probing, about a minute) before the normal path
//!   (tray wait, installer, spawn) runs, so a user restarting their own `ollama serve` gets the port back instead of
//!   finding ours on it; `retry_now` ends the wait at once.
//! - The private-port fallback lasts only while a server of ours lives there: every probe made without a live server
//!   of ours goes to the configured host (the shared client moves back first), and the port check runs again before
//!   every spawn. The respawn limit is checked before the client moves, so a refused respawn changes nothing.
//! - When our child does not answer within the readiness timeout it is terminated (it is ours) before Unreachable. A
//!   terminated child that has not left its Job yet stays in the slot (and armed in the KillSwitch) until it does, and
//!   whatever answers meanwhile is someone else's server, never ours.
//! - The TrayCustom models respawn is deliberate and not counted against the respawn limit; `retry_now` starts a fresh
//!   attempt whose first spawn is not counted either, but every automatic respawn after it is (same 10-minute window).
//! - `ollama.exe` is located before the port check (§7.1 draws them the other way round), so a machine without Ollama
//!   shows NotInstalled and never moves the shared client to a private port.
//! - A taken port right after a probe that timed out (rather than being refused) is re-probed up to twice before the
//!   holder counts as another program: an Ollama still discovering GPUs blocks requests for up to 15 s, longer than
//!   one 10 s probe, and must not get a second server of ours beside it.
//! - An early exit whose log tail names a bind failure goes through the same port check as a first spawn: a port that
//!   is free again gets the respawn on the same port; a bind refused with WSAEACCES (a port range Windows reserves) is
//!   reported as reserved rather than as used by another program.
//! - The models-folder hint is read lazily, by the post-spawn `/api/tags` check (§12: "TrayCustom causes exactly one
//!   respawn with OLLAMA_MODELS"); from then on every spawn of this session carries `OLLAMA_MODELS`. The guidance of
//!   §7.1 step 2 is raised (a notice, `HostHandle::notices`) when the hint is inconclusive (`Default`: no custom
//!   folder of the tray was found) and the tray is installed but not running.
//! - Every spawn sets `OLLAMA_NOPRUNE=1`: our server may share its models folder with another Ollama (the
//!   private-port fallback runs beside one), and a startup prune could delete blobs of a pull that server has in
//!   progress (§0 principle 6).
//! - `HostConfig`'s timings are clamped when the supervisor is built (poll interval 10 ms to 60 s, probe timeout
//!   100 ms to 10 min, readiness timeout and tray wait at most 1 h), so no value can overflow the clock arithmetic.

use std::any::Any;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cb_ollama::{ModelInfo, OllamaError};
use cb_types::{HostState, NoticeAction, NoticeLevel, UserNotice};
use futures::FutureExt;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

use crate::handle::HostInner;
use crate::resolve::{authority, bind_port};
use crate::{
    HostConfig, HostDeps, HostError, HostSource, KillTarget, ModelsDirHint, ProcessScan,
    ServerChild, retarget,
};

/// Automatic respawns allowed per [`RESPAWN_WINDOW`].
const RESPAWN_LIMIT: usize = 3;
const RESPAWN_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Supervisor restarts after a panic allowed per [`PANIC_WINDOW`].
const PANIC_RESTART_LIMIT: usize = 3;
const PANIC_WINDOW: Duration = Duration::from_secs(10 * 60);
/// Re-probe backoff (installer running, External lost, background re-probes while parked).
const BACKOFF_START: Duration = Duration::from_secs(2);
const BACKOFF_MAX: Duration = Duration::from_secs(30);
/// How often a connected External server is probed.
const EXTERNAL_HEALTH_INTERVAL: Duration = Duration::from_secs(5);
/// Extra time a probe future gets beyond its own timeout before it is abandoned.
const PROBE_GRACE: Duration = Duration::from_secs(2);
/// Re-probes allowed when the port is taken but the last probe timed out (a server still discovering GPUs) before the
/// holder is treated as another program.
const SLOW_SERVER_RECHECKS: u32 = 2;
/// How long a deliberate kill of our own server may take to empty its Job.
const KILL_WAIT: Duration = Duration::from_secs(10);
/// Child polling while a kill drains.
const DRAIN_POLL: Duration = Duration::from_millis(20);
/// How much of `ollama-serve.log` is read for messages and the port check.
const LOG_TAIL_BYTES: u64 = 4096;
const LOG_TAIL_LINES: usize = 12;
/// Bounds of `HostConfig`'s timings (see the module docs).
const POLL_MIN: Duration = Duration::from_millis(10);
const POLL_MAX: Duration = Duration::from_secs(60);
const PROBE_TIMEOUT_MIN: Duration = Duration::from_millis(100);
const PROBE_TIMEOUT_MAX: Duration = Duration::from_secs(10 * 60);
const WAIT_MAX: Duration = Duration::from_secs(60 * 60);

pub(crate) const MSG_STARTING: &str = "Starting Ollama";
pub(crate) const MSG_TRAY: &str = "Waiting for the Ollama app to start its server";
pub(crate) const MSG_UPDATING: &str = "Ollama is updating";
pub(crate) const MSG_STILL_STOPPING: &str = "The previous Ollama server is still stopping";
pub(crate) const MSG_GAVE_UP: &str = concat!(
    cb_types::app_name!(),
    " stopped watching Ollama after repeated internal errors; restart the app"
);
/// §7.1 step 2, word for word ("Check again" is `NoticeAction::StartOllama`).
pub(crate) const MSG_TRAY_GUIDANCE: &str = "If your models were downloaded with the Ollama app, start it yourself, then choose Check again.";
pub(crate) const TITLE_TRAY_GUIDANCE: &str = "Your models may be in the Ollama app";
pub(crate) const TITLE_PRIVATE_PORT: &str = "Ollama runs on a private port";
pub(crate) const TITLE_RESTARTED: &str =
    concat!(cb_types::app_name!(), " recovered from an internal error");

/// Where the state machine is. Cloned before each step; committed after it.
#[derive(Debug, Clone)]
enum Phase {
    /// Probe the host, after `delay` (skipped by `retry_now`). `respawn`: reached because a server of ours died, so a
    /// spawn from here counts against the respawn limit.
    Probe { delay: Duration, respawn: bool },
    /// The tray app runs: wait until `until` for its own server.
    TrayWait { until: Instant, respawn: bool },
    /// OllamaSetup.exe runs: re-probe with backoff.
    Installer { backoff: Duration, respawn: bool },
    /// Nothing answers: spawnability, port check, locate, spawn.
    Spawn { respawn: bool },
    /// Our child was spawned; waiting for `/api/version` until `until`.
    Starting { until: Instant, pid: u32 },
    /// Our child answers. `tags_checked`: the post-spawn `/api/tags` check has run.
    Owned {
        version: String,
        pid: u32,
        tags_checked: bool,
    },
    /// Someone else's server answers.
    External { version: String },
    /// The External server stopped answering: re-probe after `backoff` (doubling to 30 s), then the normal path.
    Reprobe { backoff: Duration },
    /// Unreachable or NotInstalled is published: wait for `retry_now`, re-probing in the background. `after_drain`:
    /// parked only because a terminated child of ours had not left its Job; once it has, carry on with a spawn
    /// (`Some(respawn)`).
    Parked {
        backoff: Duration,
        after_drain: Option<bool>,
    },
    /// Terminal.
    Stopping,
}

/// What a wait ended with.
enum Wake {
    Elapsed,
    Retry,
    Stop,
}

/// What one `GET /api/version` got.
enum ProbeOutcome {
    Answer(String),
    /// Connection refused (or reset): nothing listens there.
    Refused,
    /// No answer in time (a busy server, or one still discovering GPUs).
    TimedOut,
    /// Something answered, but not as Ollama does.
    Other,
}

impl ProbeOutcome {
    fn into_answer(self) -> Option<String> {
        match self {
            ProbeOutcome::Answer(version) => Some(version),
            _ => None,
        }
    }

    /// The server that was there is gone: refused, or something that is not Ollama answers. A timeout is not.
    fn went_away(&self) -> bool {
        matches!(self, ProbeOutcome::Refused | ProbeOutcome::Other)
    }
}

/// The child slot, looked at once.
pub(crate) enum ChildCheck {
    /// The slot is empty.
    None,
    /// The child (or a runner in its Job) is still there.
    Running,
    /// The Job is empty: the exit code and the child, already taken out of the slot (drop it outside any lock).
    Exited(i32, Box<dyn ServerChild>),
}

/// One non-blocking look at the child slot; an exited child is taken out of it.
pub(crate) fn check_child(inner: &HostInner) -> ChildCheck {
    let mut slot = inner.lock_child();
    let Some(child) = slot.as_mut() else {
        return ChildCheck::None;
    };
    match child.try_wait() {
        Ok(Some(code)) => match slot.take() {
            Some(child) => ChildCheck::Exited(code, child),
            None => ChildCheck::None,
        },
        Ok(None) => ChildCheck::Running,
        Err(err) => {
            tracing::warn!(%err, "cannot query our Ollama server's state");
            ChildCheck::Running
        }
    }
}

pub(crate) struct Supervisor {
    shared: Arc<HostInner>,
    cfg: HostConfig,
    deps: HostDeps,
    retry: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    phase: Phase,
    /// Where the prober (the shared client) points: the configured host, or the private port while our server
    /// lives there.
    base_url: String,
    /// Where our current (or next) spawn binds (`None`: probe-only host).
    bind: Option<String>,
    /// Times of the automatic respawns in the current window.
    respawns: VecDeque<Instant>,
    /// `OLLAMA_MODELS` for our spawns, once the tray's custom folder is known.
    models_dir: Option<String>,
    /// The empty-`/api/tags` respawn happens at most once per session.
    models_respawn_used: bool,
    /// Our current child's kill target (a clone is armed in the KillSwitch), for deliberate kills.
    target: Option<KillTarget>,
    /// The child in the slot was deliberately terminated and is draining: it is no longer a server of ours, and
    /// nothing that answers is taken for it.
    terminated: bool,
    /// The environment our current child was spawned with.
    spawn_env: Vec<(String, String)>,
    /// Consecutive probes that timed out (rather than being refused or answered).
    probe_timeouts: u32,
    /// Re-probes spent on a taken port whose holder may be a slow server; reset by any probe that does not time out.
    slow_rechecks: u32,
    /// The last early exit's log says Windows refused the bind (WSAEACCES: an excluded port range).
    port_forbidden: bool,
    /// The private-port notice is raised once per session.
    private_port_noticed: bool,
}

impl Supervisor {
    pub(crate) fn new(
        shared: Arc<HostInner>,
        cfg: HostConfig,
        deps: HostDeps,
        retry: mpsc::UnboundedReceiver<oneshot::Sender<()>>,
    ) -> Self {
        let cfg = clamp_timings(cfg);
        Self {
            shared,
            base_url: cfg.host.base_url.clone(),
            bind: cfg.host.bind.clone(),
            cfg,
            deps,
            retry,
            phase: Phase::Probe {
                delay: Duration::ZERO,
                respawn: false,
            },
            respawns: VecDeque::new(),
            models_dir: None,
            models_respawn_used: false,
            target: None,
            terminated: false,
            spawn_env: Vec::new(),
            probe_timeouts: 0,
            slow_rechecks: 0,
            port_forbidden: false,
            private_port_noticed: false,
        }
    }

    async fn run(&mut self) {
        loop {
            if self.shared.stop_requested() {
                self.phase = Phase::Stopping;
            }
            if matches!(self.phase, Phase::Stopping) {
                self.stop().await;
                return;
            }
            let phase = self.phase.clone();
            let next = self.step(phase).await;
            self.phase = next;
        }
    }

    async fn step(&mut self, phase: Phase) -> Phase {
        match phase {
            Phase::Probe { delay, respawn } => self.probe_step(delay, respawn).await,
            Phase::TrayWait { until, respawn } => self.tray_wait_step(until, respawn).await,
            Phase::Installer { backoff, respawn } => self.installer_step(backoff, respawn).await,
            Phase::Spawn { respawn } => self.spawn_step(respawn).await,
            Phase::Starting { until, pid } => self.starting_step(until, pid).await,
            Phase::Owned {
                version,
                pid,
                tags_checked,
            } => self.owned_step(version, pid, tags_checked).await,
            Phase::External { version } => self.external_step(version).await,
            Phase::Reprobe { backoff } => self.reprobe_step(backoff).await,
            Phase::Parked {
                backoff,
                after_drain,
            } => self.parked_step(backoff, after_drain).await,
            Phase::Stopping => Phase::Stopping,
        }
    }

    // ---- steps

    async fn probe_step(&mut self, delay: Duration, respawn: bool) -> Phase {
        self.shared.publish(HostState::Probing);
        if !delay.is_zero() && matches!(self.wait(delay).await, Wake::Stop) {
            return Phase::Stopping;
        }
        if let Some(version) = self.probe().await {
            return self.external(version);
        }
        self.no_answer(respawn).await
    }

    /// Nothing answered: the tray check, then the installer check, then the spawn path.
    async fn no_answer(&mut self, respawn: bool) -> Phase {
        if self.scan(|s| s.tray_running()).await {
            tracing::info!("the Ollama app is running; waiting for its own server");
            return Phase::TrayWait {
                until: deadline_after(self.cfg.tray_wait),
                respawn,
            };
        }
        self.after_tray(respawn).await
    }

    async fn after_tray(&mut self, respawn: bool) -> Phase {
        if self.scan(|s| s.installer_running()).await {
            tracing::info!("the Ollama installer is running; waiting for it to finish");
            self.shared.publish(starting(MSG_UPDATING));
            return Phase::Installer {
                backoff: BACKOFF_START,
                respawn,
            };
        }
        Phase::Spawn { respawn }
    }

    async fn tray_wait_step(&mut self, until: Instant, respawn: bool) -> Phase {
        self.shared.publish(starting(MSG_TRAY));
        if matches!(self.wait(self.cfg.poll_interval).await, Wake::Stop) {
            return Phase::Stopping;
        }
        if let Some(version) = self.probe().await {
            return self.external(version);
        }
        if Instant::now() >= until {
            tracing::info!(wait = ?self.cfg.tray_wait, "the Ollama app's server did not answer");
            return self.after_tray(respawn).await;
        }
        Phase::TrayWait { until, respawn }
    }

    async fn installer_step(&mut self, backoff: Duration, respawn: bool) -> Phase {
        self.shared.publish(starting(MSG_UPDATING));
        if matches!(self.wait(backoff).await, Wake::Stop) {
            return Phase::Stopping;
        }
        if let Some(version) = self.probe().await {
            return self.external(version);
        }
        if self.scan(|s| s.installer_running()).await {
            return Phase::Installer {
                backoff: next_backoff(backoff),
                respawn,
            };
        }
        Phase::Probe {
            delay: Duration::ZERO,
            respawn,
        }
    }

    async fn spawn_step(&mut self, respawn: bool) -> Phase {
        let Some(bind) = self.cfg.host.bind.clone().filter(|_| self.cfg.allow_spawn) else {
            tracing::info!(url = %self.cfg.host.base_url, allow_spawn = self.cfg.allow_spawn, "nothing answers; not spawning");
            return self.park(HostState::Unreachable {
                error: format!(
                    "Ollama at {} is not answering",
                    authority(&self.cfg.host.base_url)
                ),
            });
        };
        match check_child(&self.shared) {
            // Never start a second server beside one of ours that is still leaving its Job.
            ChildCheck::Running if self.terminated => return self.park_draining(respawn),
            // A live server of ours is already in the slot (a restart after a panic in the middle of this step): wait
            // for it as if it had just been spawned.
            ChildCheck::Running => {
                let pid = self.shared.lock_child().as_ref().map_or(0, |c| c.pid());
                return Phase::Starting {
                    until: deadline_after(self.cfg.readiness_timeout),
                    pid,
                };
            }
            ChildCheck::Exited(_, child) => {
                drop(child);
                self.forget_child();
            }
            ChildCheck::None => {}
        }
        // From here on no server of ours exists: the port check starts from the configured host again.
        self.use_configured_host();
        // Located before the port check, so a machine without Ollama never moves the shared client to a private port.
        let exe_override = self.cfg.exe_override.clone();
        let Some(exe) = self
            .scan(move |s| s.locate_exe(exe_override.as_deref()))
            .await
        else {
            tracing::info!("ollama.exe was not found");
            return self.park(HostState::NotInstalled);
        };
        let held = !self.port_free(&bind).await;
        if held && let Some(phase) = self.recheck_slow_server(respawn) {
            return phase;
        }
        let fallback = if held {
            match self.private_port(&bind).await {
                Ok(fallback) => Some(fallback),
                Err(phase) => return phase,
            }
        } else {
            self.port_forbidden = false;
            None
        };
        if respawn && !self.count_respawn() {
            let tail = self.log_tail().await;
            tracing::error!(
                limit = RESPAWN_LIMIT,
                "our Ollama server keeps stopping; giving up until Retry"
            );
            return self.park(HostState::Unreachable {
                error: with_tail(
                    &format!("Ollama stopped unexpectedly {RESPAWN_LIMIT} times in 10 minutes."),
                    &tail,
                ),
            });
        }
        if self.shared.stop_requested() {
            return Phase::Stopping;
        }
        let bind = match fallback {
            Some((port, reason)) => match self.move_client(port, &reason) {
                Ok(bind) => bind,
                Err(phase) => return phase,
            },
            None => bind,
        };

        let env = self.spawn_env_for(&bind);
        self.shared.publish(starting(MSG_STARTING));
        let spawner = Arc::clone(&self.deps.spawner);
        let log = self.cfg.serve_log.clone();
        let spawn_env = env.clone();
        let spawned = blocking(move || spawner.spawn(&exe, &spawn_env, &log)).await;
        match spawned {
            Ok((child, target)) => {
                let pid = child.pid();
                let previous = self.shared.lock_child().replace(child);
                drop(previous);
                self.shared.kill.arm(target.clone());
                self.target = Some(target);
                self.terminated = false;
                self.spawn_env = env;
                tracing::info!(pid, %bind, respawn, "spawned our own Ollama server");
                Phase::Starting {
                    until: deadline_after(self.cfg.readiness_timeout),
                    pid,
                }
            }
            Err(err) => {
                // The shared client goes back to the configured host at the next probe (nothing of ours runs here).
                tracing::error!(%err, "could not start Ollama");
                let error = match err.get_ref().and_then(|e| e.downcast_ref::<HostError>()) {
                    Some(host_err) => capitalize(&host_err.to_string()),
                    None => format!("Could not start Ollama: {err}"),
                };
                self.park(HostState::Unreachable { error })
            }
        }
    }

    async fn starting_step(&mut self, until: Instant, pid: u32) -> Phase {
        self.shared.publish(starting(MSG_STARTING));
        match check_child(&self.shared) {
            ChildCheck::Running => {}
            ChildCheck::Exited(code, child) => {
                drop(child);
                self.forget_child();
                return self.early_exit(code).await;
            }
            ChildCheck::None => {
                self.forget_child();
                return self.early_exit(-1).await;
            }
        }
        if let Some(version) = self.probe().await {
            return self.owned(version, pid);
        }
        if Instant::now() >= until {
            let tail = self.log_tail().await;
            tracing::error!(timeout = ?self.cfg.readiness_timeout, "our Ollama server did not answer in time");
            if !self.kill_ours().await {
                tracing::warn!("our unresponsive Ollama server has not left its Job yet");
            }
            return self.park(HostState::Unreachable {
                error: with_tail(
                    &format!(
                        "Ollama did not start within {} s.",
                        self.cfg.readiness_timeout.as_secs()
                    ),
                    &tail,
                ),
            });
        }
        match self.wait(self.cfg.poll_interval).await {
            Wake::Stop => Phase::Stopping,
            Wake::Elapsed | Wake::Retry => Phase::Starting { until, pid },
        }
    }

    /// Our child exited before it answered: something else on the configured host (the tray won the race) ->
    /// External; otherwise respawn at once (counted), through the port check (a bind failure in the log with a probe
    /// that timed out is re-probed first: the holder may be a slow Ollama).
    async fn early_exit(&mut self, code: i32) -> Phase {
        if self.shared.stop_requested() {
            return Phase::Stopping;
        }
        tracing::warn!(code, "our Ollama server exited while starting");
        if let Some(version) = self.probe().await {
            tracing::info!("another Ollama server answers on our port");
            return self.external(version);
        }
        let tail = self.log_tail().await;
        self.port_forbidden = mentions_port_forbidden(&tail);
        if mentions_port_in_use(&tail)
            && let Some(phase) = self.recheck_slow_server(true)
        {
            return phase;
        }
        Phase::Spawn { respawn: true }
    }

    async fn owned_step(&mut self, version: String, pid: u32, tags_checked: bool) -> Phase {
        if !tags_checked {
            if let Some(phase) = self.check_models().await {
                return phase;
            }
            return Phase::Owned {
                version,
                pid,
                tags_checked: true,
            };
        }
        match check_child(&self.shared) {
            ChildCheck::Running => {}
            ChildCheck::Exited(code, child) => {
                drop(child);
                self.forget_child();
                return self.unexpected_exit(code);
            }
            ChildCheck::None => {
                self.forget_child();
                return self.unexpected_exit(-1);
            }
        }
        match self.wait(self.cfg.poll_interval).await {
            Wake::Stop => Phase::Stopping,
            Wake::Elapsed | Wake::Retry => Phase::Owned {
                version,
                pid,
                tags_checked: true,
            },
        }
    }

    /// Our running server exited and we did not ask for it: re-probe the configured host (a takeover if something
    /// answers there), else respawn.
    fn unexpected_exit(&mut self, code: i32) -> Phase {
        if self.shared.stop_requested() {
            return Phase::Stopping;
        }
        tracing::warn!(
            code,
            "our Ollama server exited unexpectedly (a crash, or the Ollama app's reapServers)"
        );
        Phase::Probe {
            delay: Duration::ZERO,
            respawn: true,
        }
    }

    async fn external_step(&mut self, version: String) -> Phase {
        self.reap_draining();
        if matches!(self.wait(EXTERNAL_HEALTH_INTERVAL).await, Wake::Stop) {
            return Phase::Stopping;
        }
        let mut outcome = self.probe_outcome().await;
        let mut went_away = outcome.went_away();
        if !matches!(outcome, ProbeOutcome::Answer(_)) {
            if matches!(self.wait(self.cfg.poll_interval).await, Wake::Stop) {
                return Phase::Stopping;
            }
            outcome = self.probe_outcome().await;
            went_away |= outcome.went_away();
        }
        match outcome {
            ProbeOutcome::Answer(current) if current == version && !went_away => {
                Phase::External { version }
            }
            ProbeOutcome::Answer(current) => {
                if current == version {
                    tracing::info!(%version, "the Ollama server stopped answering and a new one answers");
                } else {
                    tracing::info!(old = %version, new = %current, "the Ollama server restarted with another version");
                }
                self.external(current)
            }
            _ => {
                tracing::warn!(url = %self.base_url, "the Ollama server stopped answering");
                self.shared.publish(HostState::Probing);
                Phase::Reprobe {
                    backoff: BACKOFF_START,
                }
            }
        }
    }

    /// The External server is gone: re-probe with backoff; after the 30 s step, the normal path (tray, installer,
    /// spawn).
    async fn reprobe_step(&mut self, backoff: Duration) -> Phase {
        self.shared.publish(HostState::Probing);
        self.reap_draining();
        match self.wait(backoff).await {
            Wake::Stop => return Phase::Stopping,
            Wake::Retry => {
                tracing::info!("retrying Ollama");
                return Phase::Probe {
                    delay: Duration::ZERO,
                    respawn: false,
                };
            }
            Wake::Elapsed => {}
        }
        if let Some(version) = self.probe().await {
            return self.external(version);
        }
        if backoff >= BACKOFF_MAX {
            tracing::info!("the Ollama server did not come back");
            return self.no_answer(false).await;
        }
        Phase::Reprobe {
            backoff: next_backoff(backoff),
        }
    }

    async fn parked_step(&mut self, backoff: Duration, after_drain: Option<bool>) -> Phase {
        let wake = self.wait(backoff).await;
        let drained = self.reap_draining();
        match wake {
            Wake::Stop => Phase::Stopping,
            Wake::Retry => {
                tracing::info!("retrying Ollama");
                Phase::Probe {
                    delay: Duration::ZERO,
                    respawn: false,
                }
            }
            Wake::Elapsed => {
                if drained && let Some(respawn) = after_drain {
                    tracing::info!("our previous Ollama server has stopped; carrying on");
                    return Phase::Probe {
                        delay: Duration::ZERO,
                        respawn,
                    };
                }
                match self.probe().await {
                    Some(version) => self.external(version),
                    None => Phase::Parked {
                        backoff: next_backoff(backoff),
                        after_drain,
                    },
                }
            }
        }
    }

    /// Terminal: answer pending retries, then wait for our child (if any) to leave its Job and reap it. Killing it is
    /// the KillSwitch's job (fired by `graceful_shutdown`, `emergency_stop` or the panic hook), never the supervisor's.
    async fn stop(&mut self) {
        self.shared.shutting_down.store(true, Ordering::SeqCst);
        self.shared.publish(HostState::Stopping);
        self.retry.close();
        while let Ok(ack) = self.retry.try_recv() {
            let _ = ack.send(());
        }
        loop {
            match check_child(&self.shared) {
                ChildCheck::None => break,
                ChildCheck::Exited(code, child) => {
                    drop(child);
                    self.forget_child();
                    tracing::info!(code, "our Ollama server has stopped");
                    break;
                }
                ChildCheck::Running => {
                    let pause = if self.shared.kill.is_fired() {
                        DRAIN_POLL
                    } else {
                        self.cfg.poll_interval
                    };
                    tokio::select! {
                        () = self.shared.wake.notified() => {}
                        () = tokio::time::sleep(pause) => {}
                    }
                }
            }
        }
    }

    // ---- transitions

    fn owned(&mut self, version: String, pid: u32) -> Phase {
        let instance = self.shared.new_instance();
        tracing::info!(%version, pid, instance, url = %self.base_url, "our Ollama server is ready");
        self.shared.publish(HostState::Owned {
            version: version.clone(),
            pid,
        });
        Phase::Owned {
            version,
            pid,
            tags_checked: false,
        }
    }

    fn external(&mut self, version: String) -> Phase {
        match check_child(&self.shared) {
            // A live server of ours answered (the probe went to its address): it is ours.
            ChildCheck::Running if !self.terminated => {
                let pid = self.shared.lock_child().as_ref().map_or(0, |c| c.pid());
                return self.owned(version, pid);
            }
            // Ours was terminated and is still draining: whatever answers is someone else's server. The child stays
            // in the slot (and armed) until it has left its Job.
            ChildCheck::Running => {
                tracing::info!(
                    "another Ollama server answers while our terminated one is still stopping"
                );
            }
            ChildCheck::Exited(_, child) => {
                drop(child);
                self.forget_child();
            }
            ChildCheck::None => {}
        }
        let instance = self.shared.new_instance();
        tracing::info!(%version, instance, url = %self.base_url, "using the Ollama server that is already running");
        self.shared.publish(HostState::External {
            version: version.clone(),
        });
        Phase::External { version }
    }

    fn park(&mut self, state: HostState) -> Phase {
        self.shared.publish(state);
        Phase::Parked {
            backoff: BACKOFF_START,
            after_drain: None,
        }
    }

    /// A terminated child of ours has not left its Job yet: Unreachable until it has, then carry on (`respawn`).
    fn park_draining(&mut self, respawn: bool) -> Phase {
        tracing::warn!(
            "our previous Ollama server is still stopping; not starting another beside it"
        );
        self.shared.publish(HostState::Unreachable {
            error: MSG_STILL_STOPPING.to_owned(),
        });
        Phase::Parked {
            backoff: BACKOFF_START,
            after_drain: Some(respawn),
        }
    }

    /// The configured bind is held by something that is not an Ollama answering us. A Default host may move to a
    /// private loopback port: `Ok((port, reason))`, nothing changed yet (see [`Supervisor::move_client`]). A host the
    /// user chose stays put and is Unreachable.
    async fn private_port(&mut self, bind: &str) -> Result<(u16, String), Phase> {
        let port = bind_port(bind).map_or_else(|| bind.to_owned(), |p| p.to_string());
        let (reason, error) = if std::mem::take(&mut self.port_forbidden) {
            let reason = format!("Port {port} is reserved by Windows");
            let error = format!("{reason}; choose another port");
            (reason, error)
        } else {
            let reason = format!("Port {port} is used by another program");
            (reason.clone(), reason)
        };
        if self.cfg.host.source != HostSource::Default {
            tracing::warn!(%bind, "{error}");
            return Err(self.park(HostState::Unreachable { error }));
        }
        let Some(free) = self.scan(|s| s.free_loopback_port()).await else {
            tracing::warn!(%bind, "{reason}, and no free local port was found");
            return Err(self.park(HostState::Unreachable { error }));
        };
        Ok((free, reason))
    }

    /// Moves the shared client (every clone) to the private `port` our next server binds; the Info notice of §7.1 is
    /// raised once per session.
    fn move_client(&mut self, port: u16, reason: &str) -> Result<String, Phase> {
        let new_bind = format!("127.0.0.1:{port}");
        let new_url = format!("http://{new_bind}");
        if !retarget::set_base_url(&self.deps.prober, &new_url) {
            tracing::error!(
                "cannot move the Ollama client to a private port (its prober is not HostDeps::real's)"
            );
            return Err(self.park(HostState::Unreachable {
                error: reason.to_owned(),
            }));
        }
        let body = format!(
            "{reason}; {} runs its own Ollama on {port}",
            cb_types::APP_NAME
        );
        tracing::info!("{body}");
        if !std::mem::replace(&mut self.private_port_noticed, true) {
            self.shared
                .notify(UserNotice::new(NoticeLevel::Info, TITLE_PRIVATE_PORT, body));
        }
        self.bind = Some(new_bind.clone());
        self.base_url = new_url;
        Ok(new_bind)
    }

    /// Back to the configured host (bind and shared client), if the private-port fallback had moved them.
    fn use_configured_host(&mut self) {
        self.bind.clone_from(&self.cfg.host.bind);
        if self.base_url == self.cfg.host.base_url {
            return;
        }
        if retarget::set_base_url(&self.deps.prober, &self.cfg.host.base_url) {
            tracing::info!(url = %self.cfg.host.base_url, "the Ollama client is back on the configured host");
        }
        self.base_url.clone_from(&self.cfg.host.base_url);
    }

    /// The port is taken, but the last probe timed out instead of being refused: the holder may be an Ollama that is
    /// still discovering GPUs (which blocks requests for 4.5 to 15 s, longer than one probe waits). Probe again, at
    /// most [`SLOW_SERVER_RECHECKS`] times in a row, before treating the holder as another program (which would start
    /// a second server beside it, on a private port).
    fn recheck_slow_server(&mut self, respawn: bool) -> Option<Phase> {
        if self.probe_timeouts == 0 || self.slow_rechecks >= SLOW_SERVER_RECHECKS {
            return None;
        }
        self.slow_rechecks += 1;
        tracing::info!(
            recheck = self.slow_rechecks,
            "the port is taken and the probe timed out; the server there may still be starting, probing again"
        );
        Some(Phase::Probe {
            delay: Duration::ZERO,
            respawn,
        })
    }

    /// Records an automatic respawn; false when the limit for the window is reached.
    fn count_respawn(&mut self) -> bool {
        let now = Instant::now();
        while self
            .respawns
            .front()
            .is_some_and(|t| now.duration_since(*t) >= RESPAWN_WINDOW)
        {
            self.respawns.pop_front();
        }
        if self.respawns.len() >= RESPAWN_LIMIT {
            return false;
        }
        self.respawns.push_back(now);
        true
    }

    /// The fixed spawn environment, the models folder once known, then `extra_env` (which may not override them).
    fn spawn_env_for(&self, bind: &str) -> Vec<(String, String)> {
        let mut env: Vec<(String, String)> = [
            ("OLLAMA_HOST", bind),
            ("OLLAMA_NO_CLOUD", "1"),
            ("OLLAMA_NUM_PARALLEL", "1"),
            ("OLLAMA_MAX_LOADED_MODELS", "3"),
            ("OLLAMA_NOPRUNE", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        if let Some(dir) = &self.models_dir {
            env.push(("OLLAMA_MODELS".to_owned(), dir.clone()));
        }
        for (key, value) in &self.cfg.extra_env {
            if env.iter().any(|(fixed, _)| fixed.eq_ignore_ascii_case(key)) {
                tracing::warn!(%key, "ignored an extra spawn variable that the app sets itself");
                continue;
            }
            env.push((key.clone(), value.clone()));
        }
        env
    }

    /// The post-spawn `/api/tags` check (§7.1 "Empty /api/tags"), once per spawn. `Some(phase)` to leave Owned.
    async fn check_models(&mut self) -> Option<Phase> {
        let tags = match tokio::time::timeout(
            self.cfg.probe_timeout.saturating_add(PROBE_GRACE),
            self.deps.prober.tags(),
        )
        .await
        {
            Ok(Ok(tags)) => tags,
            Ok(Err(err)) => {
                tracing::warn!(%err, "cannot list our Ollama server's models");
                return None;
            }
            Err(_) => {
                tracing::warn!("listing our Ollama server's models timed out");
                return None;
            }
        };
        if models_present(&tags, &self.cfg.expected_models) {
            return None;
        }
        tracing::info!(
            listed = tags.len(),
            "our Ollama server lists none of the configured models"
        );
        let hint = self.scan(|s| s.models_dir_hint()).await;
        if let ModelsDirHint::TrayCustom(dir) = &hint {
            let dir = dir.to_string_lossy().into_owned();
            let already = self
                .spawn_env
                .iter()
                .any(|(k, v)| k == "OLLAMA_MODELS" && *v == dir);
            if !already && !self.models_respawn_used {
                self.models_respawn_used = true;
                tracing::info!(%dir, "the Ollama app keeps its models in a custom folder; restarting our server with it");
                self.models_dir = Some(dir);
                if self.kill_ours().await {
                    return Some(Phase::Spawn { respawn: false });
                }
                tracing::warn!(
                    "our Ollama server did not stop in time; it restarts with the models folder once it has"
                );
                return Some(self.park_draining(false));
            }
        }
        // Step 2: the tray's folder could not be found (inconclusive), so the user's models may be where only the
        // tray's own server sees them. Guidance in words only; the tray is never launched.
        if matches!(hint, ModelsDirHint::Default { .. })
            && self.scan(|s| s.tray_installed() && !s.tray_running()).await
        {
            tracing::info!("{MSG_TRAY_GUIDANCE}");
            self.shared.notify(
                UserNotice::new(NoticeLevel::Info, TITLE_TRAY_GUIDANCE, MSG_TRAY_GUIDANCE)
                    .with_action(NoticeAction::StartOllama),
            );
        }
        None
    }

    /// Terminates our current child's Job (deliberately: not through the one-shot KillSwitch) and waits for the exit.
    /// True once the slot is empty; false while the terminated child is still draining (it stays in the slot, marked
    /// terminated, and is reaped later).
    async fn kill_ours(&mut self) -> bool {
        if let Some(target) = &self.target
            && let Err(err) = target.terminate()
        {
            tracing::warn!(%err, "cannot terminate our Ollama server's Job");
        }
        self.terminated = true;
        let deadline = deadline_after(KILL_WAIT);
        loop {
            match check_child(&self.shared) {
                ChildCheck::None => {
                    self.forget_child();
                    return true;
                }
                ChildCheck::Exited(_, child) => {
                    drop(child);
                    self.forget_child();
                    return true;
                }
                ChildCheck::Running if Instant::now() >= deadline => return false,
                ChildCheck::Running => tokio::time::sleep(DRAIN_POLL).await,
            }
        }
    }

    /// Reaps a terminated child of ours once it has left its Job. True if the slot is (now) free of it.
    fn reap_draining(&mut self) -> bool {
        if !self.terminated {
            return false;
        }
        match check_child(&self.shared) {
            ChildCheck::Running => false,
            ChildCheck::Exited(code, child) => {
                drop(child);
                self.forget_child();
                tracing::info!(code, "our stopped Ollama server has left its Job");
                true
            }
            ChildCheck::None => {
                self.forget_child();
                true
            }
        }
    }

    /// Our child is gone (confirmed exit or takeover): drop the KillSwitch's handle clone and ours.
    fn forget_child(&mut self) {
        self.shared.kill.disarm();
        self.target = None;
        self.terminated = false;
    }

    // ---- I/O helpers

    /// `GET /api/version` through the prober; `None` = no Ollama answer (refused, timed out, not Ollama).
    async fn probe(&mut self) -> Option<String> {
        self.probe_outcome().await.into_answer()
    }

    /// One probe. Without a live server of ours, it always goes to the configured host (the private port only ever
    /// serves our own server).
    async fn probe_outcome(&mut self) -> ProbeOutcome {
        if !self.has_live_child() {
            self.use_configured_host();
        }
        let probe = self.deps.prober.version(self.cfg.probe_timeout);
        let limit = self.cfg.probe_timeout.saturating_add(PROBE_GRACE);
        let outcome = match tokio::time::timeout(limit, probe).await {
            Ok(Ok(version)) => ProbeOutcome::Answer(version),
            Ok(Err(err)) => {
                tracing::debug!(%err, url = %self.base_url, "no Ollama answer");
                match err {
                    OllamaError::Timeout => ProbeOutcome::TimedOut,
                    OllamaError::Connect(_) => ProbeOutcome::Refused,
                    _ => ProbeOutcome::Other,
                }
            }
            Err(_) => {
                tracing::debug!(url = %self.base_url, "the probe outlived its timeout");
                ProbeOutcome::TimedOut
            }
        };
        if matches!(outcome, ProbeOutcome::TimedOut) {
            self.probe_timeouts = self.probe_timeouts.saturating_add(1);
        } else {
            self.probe_timeouts = 0;
            self.slow_rechecks = 0;
        }
        outcome
    }

    /// A server of ours that was not terminated is in the slot (whether or not it has exited since the last look).
    fn has_live_child(&self) -> bool {
        !self.terminated && self.shared.lock_child().is_some()
    }

    /// Runs a [`ProcessScan`] call on the blocking pool.
    async fn scan<T, F>(&self, f: F) -> T
    where
        F: FnOnce(&dyn ProcessScan) -> T + Send + 'static,
        T: Send + 'static,
    {
        let scan = Arc::clone(&self.deps.scan);
        blocking(move || f(scan.as_ref())).await
    }

    async fn port_free(&self, bind: &str) -> bool {
        let bind = bind.to_owned();
        self.scan(move |s| s.port_free(&bind)).await
    }

    async fn log_tail(&self) -> String {
        let path = self.cfg.serve_log.clone();
        blocking(move || read_tail(&path)).await
    }

    /// Waits up to `duration`; a `retry_now` request is acknowledged and ends the wait, and so does shutdown.
    async fn wait(&mut self, duration: Duration) -> Wake {
        if self.shared.stop_requested() {
            return Wake::Stop;
        }
        let shared = Arc::clone(&self.shared);
        tokio::select! {
            biased;
            () = shared.wake.notified() => {
                if shared.stop_requested() { Wake::Stop } else { Wake::Elapsed }
            }
            request = self.retry.recv() => match request {
                Some(ack) => {
                    let _ = ack.send(());
                    Wake::Retry
                }
                // Unreachable while `shared` holds the sender; never spin if it happens.
                None => {
                    tokio::time::sleep(duration).await;
                    Wake::Elapsed
                }
            },
            () = tokio::time::sleep(duration) => Wake::Elapsed,
        }
    }
}

/// Runs the supervisor, restarting it from its current phase after a panic (at most [`PANIC_RESTART_LIMIT`] times per
/// [`PANIC_WINDOW`], each with an Info notice; then Unreachable, with our child, if any, left running in its slot for
/// the KillSwitch).
pub(crate) async fn run_guarded(mut supervisor: Supervisor) {
    let mut restarts: VecDeque<Instant> = VecDeque::new();
    loop {
        match AssertUnwindSafe(supervisor.run()).catch_unwind().await {
            Ok(()) => break,
            Err(payload) => {
                let message = panic_message(payload.as_ref());
                let now = Instant::now();
                while restarts
                    .front()
                    .is_some_and(|t| now.duration_since(*t) >= PANIC_WINDOW)
                {
                    restarts.pop_front();
                }
                if restarts.len() >= PANIC_RESTART_LIMIT {
                    tracing::error!(%message, "the Ollama host supervisor panicked again; it stops watching Ollama");
                    supervisor.shared.publish(HostState::Unreachable {
                        error: MSG_GAVE_UP.to_owned(),
                    });
                    break;
                }
                restarts.push_back(now);
                tracing::error!(%message, phase = ?supervisor.phase, "the Ollama host supervisor panicked; restarting it");
                supervisor.shared.notify(UserNotice::new(
                    NoticeLevel::Info,
                    TITLE_RESTARTED,
                    "Its Ollama monitor restarted after an internal error; Ollama itself was not affected. \
                     Details are in the log.",
                ));
            }
        }
    }
    supervisor
        .shared
        .supervisor_alive
        .store(false, Ordering::SeqCst);
}

/// Runs `f` on the blocking pool. A panic inside it is re-raised here (the supervisor's guard handles it); a
/// cancellation only happens when the runtime shuts down, and then this never resolves.
async fn blocking<T, F>(f: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    match tokio::task::spawn_blocking(f).await {
        Ok(value) => value,
        Err(err) => match err.try_into_panic() {
            Ok(payload) => std::panic::resume_unwind(payload),
            Err(_) => std::future::pending().await,
        },
    }
}

/// `HostConfig`'s timings within the bounds of the module docs (logged when a value had to change).
fn clamp_timings(mut cfg: HostConfig) -> HostConfig {
    let clamp = |name: &str, value: &mut Duration, min: Duration, max: Duration| {
        let clamped = (*value).clamp(min, max);
        if clamped != *value {
            tracing::warn!(setting = name, given = ?*value, used = ?clamped, "an Ollama host timing is out of range");
            *value = clamped;
        }
    };
    clamp("poll_interval", &mut cfg.poll_interval, POLL_MIN, POLL_MAX);
    clamp(
        "probe_timeout",
        &mut cfg.probe_timeout,
        PROBE_TIMEOUT_MIN,
        PROBE_TIMEOUT_MAX,
    );
    clamp(
        "readiness_timeout",
        &mut cfg.readiness_timeout,
        Duration::ZERO,
        WAIT_MAX,
    );
    clamp("tray_wait", &mut cfg.tray_wait, Duration::ZERO, WAIT_MAX);
    cfg
}

/// `now + d`, saturating far in the future instead of overflowing.
fn deadline_after(d: Duration) -> Instant {
    let now = Instant::now();
    now.checked_add(d)
        .or_else(|| now.checked_add(WAIT_MAX))
        .unwrap_or(now)
}

fn starting(message: &str) -> HostState {
    HostState::Starting {
        message: message.to_owned(),
    }
}

fn next_backoff(backoff: Duration) -> Duration {
    backoff.saturating_mul(2).min(BACKOFF_MAX)
}

fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a non-string panic".to_owned())
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Whether any configured model is listed (any model at all when none is configured).
fn models_present(tags: &[ModelInfo], expected: &[String]) -> bool {
    if expected.is_empty() {
        return !tags.is_empty();
    }
    expected
        .iter()
        .any(|want| tags.iter().any(|t| same_model(&t.name, want)))
}

/// `qwen3.5` = `qwen3.5:latest`, case-insensitive.
fn same_model(a: &str, b: &str) -> bool {
    fn norm(name: &str) -> String {
        let name = name.trim().to_ascii_lowercase();
        let tail = name.rsplit('/').next().unwrap_or(&name);
        if tail.contains(':') {
            name
        } else {
            format!("{name}:latest")
        }
    }
    norm(a) == norm(b)
}

/// The log says the bind failed (Go's `listen tcp ...: bind: ...`, WSAEADDRINUSE's or WSAEACCES's text, or the POSIX
/// one).
fn mentions_port_in_use(tail: &str) -> bool {
    let tail = tail.to_ascii_lowercase();
    tail.contains("address already in use")
        || tail.contains("only one usage of each socket address")
        || tail.contains("bind:")
}

/// The log says Windows refused the bind itself (WSAEACCES: the port is in a range Windows reserves, e.g. for
/// Hyper-V or WinNAT), rather than another program holding it.
fn mentions_port_forbidden(tail: &str) -> bool {
    tail.to_ascii_lowercase()
        .contains("forbidden by its access permissions")
}

fn with_tail(message: &str, tail: &str) -> String {
    if tail.is_empty() {
        message.to_owned()
    } else {
        format!("{message}\n\nLast lines of ollama-serve.log:\n{tail}")
    }
}

/// The last lines of the log (at most [`LOG_TAIL_BYTES`], [`LOG_TAIL_LINES`] lines); empty if it cannot be read.
fn read_tail(path: &Path) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(LOG_TAIL_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if file.take(LOG_TAIL_BYTES).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // most likely cut in the middle
    }
    lines.retain(|l| !l.trim().is_empty());
    let skip = lines.len().saturating_sub(LOG_TAIL_LINES);
    lines[skip..].join("\n")
}

#[cfg(test)]
mod tests;
