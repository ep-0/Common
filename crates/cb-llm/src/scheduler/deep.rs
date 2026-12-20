//! Deep mode (DESIGN §6.2 exclusivity, §7.3): opt-in, exclusive, behind a RAM gate. Entering it unloads our
//! Primary, Fast and Embed models through the gate (a foreign copy of any of them asks first, and "no" refuses Deep
//! with nothing unloaded), checks that 12 GB of RAM are free, then loads Deep. While Deep is on, the CPU and Embed
//! lanes are paused and the GPU lane serves only jobs that accept the Deep role. A watchdog polls free RAM every
//! 5 s: below 2 GB, or after 2 idle minutes, Deep is unloaded through `gate.unload(Background)` (only if it is ours:
//! a Deep model another client loaded is never unloaded) and Deep mode ends.

use std::sync::{Arc, Weak};
use std::time::Duration;

use cb_types::Lane;
use tokio::time::Instant;

use super::state::{DeepOn, Inner, Signals, idx};
use crate::error::LlmError;
use crate::gate::{Approval, Placement, Purpose, UnloadOutcome};
use crate::request::load_options;

const GIB: u64 = 1024 * 1024 * 1024;
/// Free RAM required before Deep loads.
pub(crate) const DEEP_MIN_FREE_BEFORE_LOAD: u64 = 12 * GIB;
/// Below this while Deep is resident, the watchdog closes Deep.
pub(crate) const DEEP_MIN_FREE_WHILE_LOADED: u64 = 2 * GIB;
/// The watchdog's period.
pub(crate) const DEEP_WATCH_EVERY: Duration = Duration::from_secs(5);
/// Deep closes after this long without a job.
pub(crate) const DEEP_IDLE_CLOSE: Duration = Duration::from_secs(120);

fn gb(bytes: u64) -> f64 {
    bytes as f64 / GIB as f64
}

impl Inner {
    pub(super) async fn enter_deep(self: &Arc<Self>) -> Result<(), LlmError> {
        let _m = self.maint.lock().await;
        self.require_host()?;
        let (deep, names) = {
            let st = self.state();
            if st.deep.is_some() {
                return Ok(());
            }
            let Some(deep) = st.profiles.deep.clone() else {
                return Err(LlmError::Unavailable(
                    "no Deep model is configured".to_owned(),
                ));
            };
            let mut names = vec![
                st.profiles.primary.name.clone(),
                st.profiles.fast.name.clone(),
            ];
            names.extend(st.profiles.embed.as_ref().map(|e| e.name.clone()));
            (deep, names)
        };
        // Asked first: a model that is not there would only be missed after the others were unloaded for it.
        let installed = self
            .client
            .tags()
            .await
            .map_err(|e| LlmError::Unavailable(e.to_string()))?;
        if !installed.iter().any(|m| m.name == deep.name) {
            return Err(LlmError::Unavailable(format!(
                "{} is not installed",
                deep.name
            )));
        }
        let _busy = self.busy_guard();
        let drain = self.drain(&[Lane::Gpu, Lane::Cpu, Lane::Embed]).await;

        // Every approval first, so a "no" leaves everything as it was.
        let snap = self
            .gate
            .refresh()
            .await
            .map_err(|e| LlmError::Unavailable(e.to_string()))?;
        let mut ours = Vec::new();
        let mut approved = Vec::new();
        for m in &snap {
            if self.gate.is_ours(&m.name) {
                if names.contains(&m.name) || m.name == deep.name {
                    ours.push(m.name.clone());
                }
                continue;
            }
            // A foreign model Deep would displace: a copy of a role's model or of Deep itself, or a GPU model.
            if names.contains(&m.name) || m.name == deep.name || m.size_vram > 0 {
                match self
                    .gate
                    .approve(&m.name, &deep.name, Purpose::UserInitiated)
                    .await
                {
                    Approval::Approved => approved.push(m.name.clone()),
                    Approval::Defer | Approval::Refused => {
                        return Err(LlmError::ForeignModel {
                            model: m.name.clone(),
                        });
                    }
                }
            }
        }
        let deep_already_ours = ours.contains(&deep.name);
        for name in ours
            .iter()
            .filter(|n| **n != deep.name)
            .chain(approved.iter())
        {
            let outcome = self.gate.release_approved(name).await;
            tracing::info!(model = name, ?outcome, "unloaded for Deep mode");
        }

        // The RAM gate (§7.3): 12 GB free before loading.
        if !deep_already_ours {
            let free = self.free_ram().unwrap_or(0);
            if free < DEEP_MIN_FREE_BEFORE_LOAD {
                return Err(LlmError::Unavailable(format!(
                    "Deep thinking needs at least {:.0} GB of free memory; {:.1} GB are free",
                    gb(DEEP_MIN_FREE_BEFORE_LOAD),
                    gb(free)
                )));
            }
        }
        self.ensure_loaded(
            &deep.name,
            &load_options(&deep),
            Placement::Gpu,
            &deep.keep_alive,
            Purpose::UserInitiated,
        )
        .await?;
        self.state().deep = Some(DeepOn {
            model: deep.name.clone(),
            last_used: Instant::now(),
        });
        drop(drain);
        let weak = Arc::downgrade(self);
        let signals = Arc::clone(&self.signals);
        self.rt.spawn(deep_watchdog(weak, signals));
        self.wake();
        self.publish_status();
        Ok(())
    }

    /// Ends Deep mode, unloading Deep through the gate only if it is ours.
    pub(super) async fn leave_deep(self: &Arc<Self>) {
        let _m = self.maint.lock().await;
        self.close_deep("left by the user").await;
    }

    async fn close_deep(self: &Arc<Self>, why: &str) {
        let Some(model) = self.state().deep.as_ref().map(|d| d.model.clone()) else {
            return;
        };
        // Let a running Deep job finish its turn first.
        let drain = self.drain(&[Lane::Gpu]).await;
        let outcome = self.gate.unload(&model, Purpose::Background).await;
        if outcome == UnloadOutcome::SkippedForeign {
            tracing::info!(model, "Deep model belongs to another client: left loaded");
        }
        tracing::info!(model, why, ?outcome, "Deep mode ended");
        self.state().deep = None;
        drop(drain);
        self.wake();
        self.publish_status();
    }

    /// One watchdog check: `Some(reason)` when Deep should close.
    fn deep_check(&self) -> Option<&'static str> {
        let (busy, last_used) = {
            let st = self.state();
            let d = st.deep.as_ref()?;
            (st.slots[idx(Lane::Gpu)].running.is_some(), d.last_used)
        };
        if self
            .free_ram()
            .is_some_and(|free| free < DEEP_MIN_FREE_WHILE_LOADED)
        {
            return Some("free memory fell below 2 GB");
        }
        (!busy && last_used.elapsed() >= DEEP_IDLE_CLOSE).then_some("idle for 2 minutes")
    }
}

async fn deep_watchdog(inner: Weak<Inner>, signals: Arc<Signals>) {
    loop {
        tokio::select! {
            () = signals.stop.cancelled() => return,
            () = tokio::time::sleep(DEEP_WATCH_EVERY) => {}
        }
        let Some(inner) = inner.upgrade() else { return };
        if inner.state().deep.is_none() {
            return;
        }
        if let Some(why) = inner.deep_check() {
            let _m = inner.maint.lock().await;
            if why.starts_with("free memory") {
                tracing::warn!("Deep thinking was closed to keep the PC responsive");
            }
            inner.close_deep(why).await;
            return;
        }
    }
}
