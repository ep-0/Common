//! Staying out of the way: while the PC runs on battery or another program fills the screen, notes wait for their
//! rewording, and models this app loaded leave the graphics memory when nothing has needed them for a while.
//!
//! A reply in a dialogue, or anything else the person asked for, is never held back.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use cb_ollama_host::PcState;
use cb_types::{LaneStatus, WaitReason};
use tokio::time::Instant;

use crate::api::Core;

/// How the PC is watched. Tests bring their own.
#[derive(Clone)]
pub(crate) struct Watch {
    pub(crate) look: Arc<dyn Fn() -> PcState + Send + Sync>,
    pub(crate) every: Duration,
    /// The models may go when nothing has used them for this long.
    pub(crate) idle: Duration,
    /// What the models have to make do with.
    pub(crate) machine: crate::fit::Machine,
}

impl Watch {
    /// What Windows says, four times a minute.
    pub(crate) fn windows() -> Self {
        Self {
            look: Arc::new(cb_ollama_host::pc_state),
            every: Duration::from_secs(15),
            idle: Duration::from_secs(10 * 60),
            machine: crate::fit::Machine::this(),
        }
    }
}

/// When a model was last asked for something.
pub(crate) struct LastUse(Mutex<Instant>);

impl Default for LastUse {
    fn default() -> Self {
        Self(Mutex::new(Instant::now()))
    }
}

impl LastUse {
    pub(crate) fn now(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn get(&self) -> Instant {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Looks at the PC once and holds notes back if it is busy. Returns what it is doing.
pub(crate) async fn look(c: &Core, watch: &Watch) -> PcState {
    let pc = if c.settings_tx.borrow().enrichment.pause_when_busy {
        let look = Arc::clone(&watch.look);
        tokio::task::spawn_blocking(move || look()).await.unwrap_or_default()
    } else {
        PcState::default()
    };
    crate::fit::hold_while(c, match pc {
        PcState { on_battery: true, .. } => Some(WaitReason::OnBattery),
        PcState { full_screen: true, .. } => Some(WaitReason::FullScreen),
        PcState { .. } => None,
    });
    pc
}

fn working(lanes: &[LaneStatus]) -> bool {
    lanes.iter().any(|l| l.running.is_some() || l.queued > 0)
}

/// Keeps looking until the core stops.
pub(crate) async fn keep_looking(c: Weak<Core>, watch: Watch) {
    let Some((mut lanes, mut settings)) = c.upgrade().map(|c| (c.sched.status(), c.settings_tx.subscribe())) else {
        return;
    };
    let mut next = Instant::now() + watch.every;
    // Nothing of ours is loaded yet.
    let mut freed = Instant::now();
    loop {
        tokio::select! {
            changed = lanes.changed() => {
                if changed.is_err() {
                    return;
                }
                if working(&lanes.borrow_and_update().lanes)
                    && let Some(c) = c.upgrade()
                {
                    c.ai_used.now();
                }
                continue;
            }
            // The checkbox in Settings works at once.
            changed = settings.changed() => if changed.is_err() { return },
            () = tokio::time::sleep_until(next) => next = Instant::now() + watch.every,
        }
        let Some(c) = c.upgrade().filter(|c| !c.stopped.load(Ordering::Acquire)) else { return };
        let pc = look(&c, &watch).await;
        if working(&lanes.borrow().lanes) {
            c.ai_used.now();
            continue;
        }
        let used = c.ai_used.get();
        // A game needs the memory now.
        if used > freed && (pc.full_screen || used.elapsed() >= watch.idle) {
            let now = Instant::now();
            // `None`: a model is just on its way in; next time.
            if let Some(names) = c.sched.free_memory().await {
                freed = now;
                if !names.is_empty() {
                    tracing::info!(?names, "nothing needed the models; freed their memory");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
