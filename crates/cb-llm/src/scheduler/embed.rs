//! The Embed lane (DESIGN §6.2 R5, §8.8): its own slot, so embeddings are never serialized behind the 4B. Texts from
//! concurrent `embed()` calls are batched: a batch is sent when it holds 32 texts or 50 ms after its oldest text
//! arrived. Every batch passes the lifecycle gate first (Background work defers while a foreign copy of the embedder
//! is resident; Interactive work asks).

use std::sync::{Arc, Weak};
use std::time::Duration;

use cb_types::{Lane, Priority};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::runner::map_error;
use super::state::{HostGate, Inner, Signals, idx, purpose_for};
use crate::error::LlmError;
use crate::gate::{Admission, LoadObservation};
use crate::job::EmbedKind;
use crate::request::{build_embed, embed_load_options};

/// R5: at most this many texts per `/api/embed` call.
pub(super) const BATCH_TEXTS: usize = 32;
/// R5: a batch waits at most this long for more texts.
pub(super) const BATCH_WINDOW: Duration = Duration::from_millis(50);
const MAX_TRANSIENT_ATTEMPTS: u32 = 3;

pub(super) struct EmbedReq {
    pub seq: u64,
    pub priority: Priority,
    pub enqueued: Instant,
    pub texts: Vec<String>,
    /// Index of the next text to send.
    pub next: usize,
    pub vectors: Vec<Vec<f32>>,
    pub reply: Option<oneshot::Sender<Result<Vec<Vec<f32>>, LlmError>>>,
}

impl EmbedReq {
    fn fail(&mut self, e: LlmError) {
        if let Some(tx) = self.reply.take() {
            let _ = tx.send(Err(e));
        }
    }

    fn gone(&self) -> bool {
        self.reply.as_ref().is_none_or(oneshot::Sender::is_closed)
    }
}

#[derive(Default)]
pub(super) struct EmbedQueue {
    pub reqs: Vec<EmbedReq>,
    /// A batch is in flight.
    pub busy: bool,
    /// The gate deferred the embedder until then (a foreign copy is resident).
    pub deferred: Option<(Instant, String)>,
}

/// The text sent for `kind` (§8.8): documents as they are, queries with the instruction prefix.
pub(super) fn embed_input(kind: EmbedKind, text: String) -> String {
    match kind {
        EmbedKind::Document => text,
        EmbedKind::Query { instruct } => format!("Instruct: {instruct}\nQuery: {text}"),
    }
}

/// One part of a batch: `count` texts of request `seq`, starting at `start`.
struct Part {
    seq: u64,
    count: usize,
}

enum Step {
    Wait(Option<Instant>),
    Run {
        profile: cb_types::EmbedProfile,
        texts: Vec<String>,
        parts: Vec<Part>,
        interactive: bool,
    },
    Stop,
}

impl Inner {
    pub(super) async fn embed(
        self: &Arc<Self>,
        texts: Vec<String>,
        kind: EmbedKind,
        priority: Priority,
    ) -> Result<Vec<Vec<f32>>, LlmError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut st = self.state();
            if st.shutting_down {
                return Err(LlmError::ShuttingDown);
            }
            if st.profiles.embed.is_none() {
                return Err(LlmError::Unavailable(
                    "embeddings are turned off".to_owned(),
                ));
            }
            let seq = st.next_seq();
            let texts: Vec<String> = texts.into_iter().map(|t| embed_input(kind, t)).collect();
            st.embed.reqs.push(EmbedReq {
                seq,
                priority,
                enqueued: Instant::now(),
                vectors: Vec::with_capacity(texts.len()),
                texts,
                next: 0,
                reply: Some(tx),
            });
        }
        self.signals.embed.notify_one();
        self.publish_status();
        rx.await.unwrap_or(Err(LlmError::ShuttingDown))
    }

    fn embed_step(&self) -> Step {
        let now = Instant::now();
        let mut st = self.state();
        st.embed.reqs.retain(|r| !r.gone());
        if st.shutting_down {
            for r in &mut st.embed.reqs {
                r.fail(LlmError::ShuttingDown);
            }
            st.embed.reqs.clear();
            return Step::Stop;
        }
        if st.embed.reqs.is_empty() {
            return Step::Wait(None);
        }
        match self.host_gate() {
            HostGate::Ready => {}
            HostGate::Wait => return Step::Wait(None),
            HostGate::Down(e) => {
                for r in &mut st.embed.reqs {
                    r.fail(e.clone());
                }
                st.embed.reqs.clear();
                return Step::Wait(None);
            }
        }
        // Deep mode pauses the lane; so does a drain.
        if st.deep.is_some() || st.slots[idx(Lane::Embed)].paused > 0 {
            return Step::Wait(None);
        }
        // Deferred background work waits; an Interactive query goes ahead (the gate asks for it).
        let interactive_waiting = st
            .embed
            .reqs
            .iter()
            .any(|r| r.priority == Priority::Interactive);
        if let Some((until, _)) = &st.embed.deferred
            && *until > now
            && !interactive_waiting
        {
            return Step::Wait(Some(*until));
        }
        let Some(profile) = st.profiles.embed.clone() else {
            for r in &mut st.embed.reqs {
                r.fail(LlmError::Unavailable(
                    "embeddings are turned off".to_owned(),
                ));
            }
            st.embed.reqs.clear();
            return Step::Wait(None);
        };
        let pending: usize = st.embed.reqs.iter().map(|r| r.texts.len() - r.next).sum();
        let oldest = st
            .embed
            .reqs
            .iter()
            .map(|r| r.enqueued)
            .min()
            .unwrap_or(now);
        if pending < BATCH_TEXTS && now < oldest + BATCH_WINDOW {
            return Step::Wait(Some(oldest + BATCH_WINDOW));
        }
        st.embed.reqs.sort_by_key(|r| (r.priority, r.seq));
        let mut texts = Vec::new();
        let mut parts = Vec::new();
        // An Interactive batch carries only Interactive texts: if the user declines displacing a foreign embedder,
        // background work keeps waiting instead of failing with it.
        let interactive = interactive_waiting;
        for r in st
            .embed
            .reqs
            .iter()
            .filter(|r| !interactive || r.priority == Priority::Interactive)
        {
            let room = BATCH_TEXTS - texts.len();
            if room == 0 {
                break;
            }
            let take = (r.texts.len() - r.next).min(room);
            texts.extend(r.texts[r.next..r.next + take].iter().cloned());
            parts.push(Part {
                seq: r.seq,
                count: take,
            });
        }
        st.embed.busy = true;
        Step::Run {
            profile,
            texts,
            parts,
            interactive,
        }
    }

    async fn embed_batch(
        &self,
        profile: &cb_types::EmbedProfile,
        texts: Vec<String>,
        interactive: bool,
    ) -> Result<Vec<Vec<f32>>, BatchEnd> {
        let model = profile.name.as_str();
        let load = embed_load_options(profile);
        let purpose = purpose_for(if interactive {
            Priority::Interactive
        } else {
            Priority::Background
        });
        let mut failures = 0u32;
        loop {
            let ticket = match self
                .gate
                .admit_ticket(model, &load, crate::gate::Placement::Cpu, purpose)
                .await
            {
                Ok((Admission::Ready, _)) => None,
                Ok((Admission::WillLoad, t)) => t,
                Ok((Admission::Defer { model, recheck }, _)) => {
                    return Err(BatchEnd::Defer { model, recheck });
                }
                Ok((Admission::Refused { model }, _)) => {
                    return Err(BatchEnd::Failed(LlmError::ForeignModel { model }));
                }
                Err(e) => {
                    failures += 1;
                    if e.is_transient() && failures < MAX_TRANSIENT_ATTEMPTS {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                    return Err(BatchEnd::Failed(map_error(&e, 0, profile.num_ctx)));
                }
            };
            let cancel = self.signals.stop.child_token();
            let result = self
                .client
                .embed(build_embed(profile, texts.clone()), cancel)
                .await;
            if let Some(t) = ticket {
                // `/api/embed` replies carry no load_duration here: the gate re-reads /api/ps.
                t.finish(LoadObservation::Interrupted).await;
            }
            match result {
                Ok(v) => return Ok(v),
                Err(e) => {
                    failures += 1;
                    if e.is_transient() && failures < MAX_TRANSIENT_ATTEMPTS {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        continue;
                    }
                    return Err(BatchEnd::Failed(map_error(&e, 0, profile.num_ctx)));
                }
            }
        }
    }

    fn embed_done(&self, parts: &[Part], result: Result<Vec<Vec<f32>>, BatchEnd>) {
        let now = Instant::now();
        let mut st = self.state();
        st.embed.busy = false;
        match result {
            Ok(vectors) => {
                st.embed.deferred = None;
                let mut it = vectors.into_iter();
                for p in parts {
                    let Some(r) = st.embed.reqs.iter_mut().find(|r| r.seq == p.seq) else {
                        // The caller went away: skip its vectors.
                        it.by_ref().take(p.count).for_each(drop);
                        continue;
                    };
                    r.vectors.extend(it.by_ref().take(p.count));
                    r.next += p.count;
                }
                let mut i = 0;
                while i < st.embed.reqs.len() {
                    if st.embed.reqs[i].next >= st.embed.reqs[i].texts.len() {
                        let mut r = st.embed.reqs.remove(i);
                        if let Some(tx) = r.reply.take() {
                            let _ = tx.send(Ok(std::mem::take(&mut r.vectors)));
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            Err(BatchEnd::Defer { model, recheck }) => {
                tracing::debug!(model, ?recheck, "embedding waits for a foreign embedder");
                st.embed.deferred = Some((now + recheck, model));
            }
            Err(BatchEnd::Failed(e)) => {
                for p in parts {
                    if let Some(pos) = st.embed.reqs.iter().position(|r| r.seq == p.seq) {
                        let mut r = st.embed.reqs.remove(pos);
                        r.fail(e.clone());
                    }
                }
            }
        }
        drop(st);
        self.signals.idle.notify_waiters();
        self.publish_status();
    }
}

enum BatchEnd {
    Defer { model: String, recheck: Duration },
    Failed(LlmError),
}

/// The Embed lane task.
pub(super) async fn embed_loop(inner: Weak<Inner>, signals: Arc<Signals>) {
    loop {
        let step = match inner.upgrade() {
            Some(i) => i.embed_step(),
            None => return,
        };
        match step {
            Step::Stop => return,
            Step::Wait(until) => {
                let sleep = async {
                    match until {
                        Some(t) => tokio::time::sleep_until(t).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    () = signals.stop.cancelled() => return,
                    () = signals.embed.notified() => {}
                    () = sleep => {}
                }
            }
            Step::Run {
                profile,
                texts,
                parts,
                interactive,
            } => {
                let Some(i) = inner.upgrade() else { return };
                i.signals.health.notify_one();
                i.publish_status();
                let result = tokio::select! {
                    () = signals.stop.cancelled() => Err(BatchEnd::Failed(LlmError::ShuttingDown)),
                    r = i.embed_batch(&profile, texts, interactive) => r,
                };
                i.embed_done(&parts, result);
            }
        }
    }
}
