//! Running one chat job on a lane (DESIGN §6.2, §7.4, §8.10): the lifecycle gate first, then the request built from
//! the lane's profile, streamed into the job's events. Preemption and user cancellation drop the HTTP stream (Ollama
//! aborts), and a load that did not finish is reported to the gate as interrupted, so "ours" stays right.

use std::sync::Arc;
use std::time::Duration;

use cb_ollama::{ChatDelta, DoneReason, OllamaError, RawMetrics, Think};
use cb_types::{GenMetrics, Lane, ModelProfile};
use futures::StreamExt as _;
use tokio_util::sync::CancellationToken;

use super::state::{Inner, Job, idx, purpose_for};
use crate::error::LlmError;
use crate::gate::{Admission, LoadObservation, LoadTicket};
use crate::job::{DoneReasonT, GenEvent, GenOutcome};
use crate::request::{build_chat, load_options, placement};

/// Attempts per job for transient errors (§8.10: 1 s, 4 s, 16 s backoff, at most 3 attempts).
const MAX_TRANSIENT_ATTEMPTS: u32 = 3;
/// Characters the chat template adds per message, for the context-overflow estimate.
const TEMPLATE_CHARS_PER_MESSAGE: usize = 16;

/// How a run ended.
pub(super) enum RunEnd {
    Finished(Result<GenOutcome, LlmError>),
    /// Preempted (R1) or drained: back to the queue, attempt count unchanged; `Restarted` on the next start.
    Requeue,
    /// Background work the gate deferred: back to the queue, re-checked after `recheck` (§7.4).
    Defer {
        model: String,
        recheck: Duration,
    },
}

/// Frees the lane if the runner unwinds (the job's caller then sees `ShuttingDown` from a dropped answer).
struct SlotGuard {
    inner: Arc<Inner>,
    lane: Lane,
    armed: bool,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if self.armed {
            tracing::error!(lane = ?self.lane, "a lane task ended abnormally; freeing the lane");
            self.inner.state().slots[idx(self.lane)].running = None;
            self.inner.signals.idle.notify_waiters();
            self.inner.signals.wake.notify_one();
        }
    }
}

pub(super) async fn run(
    inner: Arc<Inner>,
    mut job: Job,
    lane: Lane,
    profile: ModelProfile,
    run: CancellationToken,
) {
    let mut guard = SlotGuard {
        inner: Arc::clone(&inner),
        lane,
        armed: true,
    };
    let end = attempt(&inner, &mut job, lane, &profile, &run).await;
    if !job.opts.audited_by_caller {
        audit_plain(&inner, &job, lane, &profile.name, &end);
    }
    guard.armed = false;
    inner.finish_run(lane, job, end);
}

/// One record for a plain `submit()` job (the repair ladder writes its own per attempt).
fn audit_plain(inner: &Inner, job: &Job, lane: Lane, model: &str, end: &RunEnd) {
    let (outcome, raw, metrics) = match end {
        RunEnd::Finished(Ok(o)) => (
            match o.done_reason {
                DoneReasonT::Stop => "ok".to_owned(),
                DoneReasonT::Length => "length".to_owned(),
                DoneReasonT::Other(ref r) => format!("done: {r}"),
            },
            o.text.clone(),
            Some(o.metrics.clone()),
        ),
        RunEnd::Finished(Err(e)) => (format!("error: {e}"), String::new(), None),
        RunEnd::Requeue | RunEnd::Defer { .. } => return,
    };
    inner.audit_attempt(
        job.req.task,
        job.opts,
        model,
        lane,
        1,
        outcome,
        Vec::new(),
        raw,
        metrics,
        job.req.owner,
    );
}

/// The interrupted-run answer: a cancelled job ends, a preempted one goes back to the queue.
fn interrupted(inner: &Inner, job: &Job) -> RunEnd {
    if job.cancel.is_cancelled() {
        let shutting = inner.state().shutting_down;
        RunEnd::Finished(Err(if shutting {
            LlmError::ShuttingDown
        } else {
            LlmError::Cancelled
        }))
    } else {
        RunEnd::Requeue
    }
}

enum StreamEnd {
    Done {
        text: String,
        thinking: String,
        reason: DoneReason,
        metrics: RawMetrics,
    },
    Interrupted,
    Failed {
        error: OllamaError,
        streamed: bool,
    },
}

async fn attempt(
    inner: &Arc<Inner>,
    job: &mut Job,
    lane: Lane,
    profile: &ModelProfile,
    run: &CancellationToken,
) -> RunEnd {
    let model = profile.name.as_str();
    let load = load_options(profile);
    let placement = placement(profile);
    let purpose = purpose_for(job.priority());
    let mut failures = 0u32;
    loop {
        if run.is_cancelled() {
            return interrupted(inner, job);
        }
        let chars = job.prompt_chars + TEMPLATE_CHARS_PER_MESSAGE * job.req.messages.len();
        let estimated = inner.estimator.estimate_chars(model, chars);
        if estimated > profile.num_ctx {
            return RunEnd::Finished(Err(LlmError::ContextOverflow {
                estimated,
                limit: profile.num_ctx,
            }));
        }

        let admitted = tokio::select! {
            biased;
            () = run.cancelled() => return interrupted(inner, job),
            a = inner.gate.admit_ticket(model, &load, placement, purpose) => a,
        };
        let ticket = match admitted {
            Ok((Admission::Ready, _)) => None,
            Ok((Admission::WillLoad, ticket)) => {
                job.events.push(GenEvent::Loading {
                    model: model.to_owned(),
                });
                ticket
            }
            Ok((Admission::Defer { model, recheck }, _)) => {
                return RunEnd::Defer { model, recheck };
            }
            Ok((Admission::Refused { model }, _)) => {
                return RunEnd::Finished(Err(LlmError::ForeignModel { model }));
            }
            Err(e) => {
                failures += 1;
                if e.is_transient() && failures < MAX_TRANSIENT_ATTEMPTS {
                    if !backoff(failures, job, run).await {
                        return interrupted(inner, job);
                    }
                    continue;
                }
                return RunEnd::Finished(Err(map_error(&e, estimated, profile.num_ctx)));
            }
        };

        if job.started_once {
            job.events.push(GenEvent::Restarted { lane });
        }
        job.started_once = true;
        job.events.push(GenEvent::Started {
            model: model.to_owned(),
            lane,
        });
        let req = build_chat(
            profile,
            &job.req.messages,
            Think::Bool(job.req.think),
            &job.req.sampling,
            job.req.format.clone(),
        );
        let end = stream(inner, job, req, run).await;
        match end {
            StreamEnd::Done {
                text,
                thinking,
                reason,
                metrics,
            } => {
                let load_ms = metrics.load_duration.map_or(0, |ns| ns / 1_000_000);
                match ticket {
                    Some(t) => {
                        let evicted = t
                            .finish(LoadObservation::Done {
                                load_duration_ms: load_ms,
                            })
                            .await;
                        if !evicted.is_empty() {
                            tracing::info!(
                                ?evicted,
                                "the server evicted models after our load: R6 for this session"
                            );
                        }
                    }
                    None => inner.gate.note_reloaded_by_us(model, load_ms),
                }
                inner.estimator.observe(
                    model,
                    job.prompt_chars,
                    metrics.prompt_eval_count.unwrap_or(0),
                    metrics.prompt_eval_cached_count.unwrap_or(0),
                );
                inner.state().stats[idx(lane)].observe(&metrics);
                return RunEnd::Finished(Ok(GenOutcome {
                    model: model.to_owned(),
                    lane,
                    text,
                    thinking: (!thinking.is_empty()).then_some(thinking),
                    done_reason: done_reason(reason),
                    metrics: gen_metrics(&metrics),
                }));
            }
            StreamEnd::Interrupted => {
                finish_interrupted(ticket).await;
                return interrupted(inner, job);
            }
            StreamEnd::Failed { error, streamed } => {
                finish_interrupted(ticket).await;
                failures += 1;
                if error.is_transient() && failures < MAX_TRANSIENT_ATTEMPTS {
                    tracing::debug!(model, %error, streamed, "transient Ollama error; retrying");
                    if !backoff(failures, job, run).await {
                        return interrupted(inner, job);
                    }
                    continue;
                }
                return RunEnd::Finished(Err(map_error(&error, estimated, profile.num_ctx)));
            }
        }
    }
}

async fn finish_interrupted(ticket: Option<LoadTicket>) {
    if let Some(t) = ticket {
        t.finish(LoadObservation::Interrupted).await;
    }
}

/// Waits 1 s, then 4 s (±20%), unless the run is cancelled first (`false`).
async fn backoff(failures: u32, job: &Job, run: &CancellationToken) -> bool {
    let base = 4f64.powi(i32::try_from(failures.saturating_sub(1)).unwrap_or(0));
    // Jitter from the job id (no RNG dependency): uniform enough to spread simultaneous retries.
    let spread = f64::from(job.id.as_uuid().as_u128() as u16) / f64::from(u16::MAX); // 0..1
    let secs = base * (0.8 + 0.4 * spread);
    tokio::select! {
        biased;
        () = run.cancelled() => false,
        () = tokio::time::sleep(Duration::from_secs_f64(secs)) => true,
    }
}

async fn stream(
    inner: &Inner,
    job: &mut Job,
    req: cb_ollama::ChatRequest,
    run: &CancellationToken,
) -> StreamEnd {
    let opened = tokio::select! {
        biased;
        () = run.cancelled() => return StreamEnd::Interrupted,
        s = inner.client.chat_stream(req, run.clone()) => s,
    };
    let mut s = match opened {
        Ok(s) => s,
        Err(OllamaError::Cancelled) => return StreamEnd::Interrupted,
        Err(error) => {
            return StreamEnd::Failed {
                error,
                streamed: false,
            };
        }
    };
    let mut text = String::new();
    let mut thinking = String::new();
    loop {
        let item = tokio::select! {
            biased;
            () = run.cancelled() => return StreamEnd::Interrupted,
            item = s.next() => item,
        };
        let streamed = !text.is_empty() || !thinking.is_empty();
        match item {
            Some(Ok(ChatDelta::Thinking(d))) => {
                thinking.push_str(&d);
                job.events.push(GenEvent::Thinking(d));
            }
            Some(Ok(ChatDelta::Content(d))) => {
                text.push_str(&d);
                job.events.push(GenEvent::Content(d));
            }
            Some(Ok(ChatDelta::Done { reason, metrics })) => {
                return StreamEnd::Done {
                    text,
                    thinking,
                    reason,
                    metrics,
                };
            }
            Some(Err(OllamaError::Cancelled)) => return StreamEnd::Interrupted,
            Some(Err(error)) => return StreamEnd::Failed { error, streamed },
            None => {
                return StreamEnd::Failed {
                    error: OllamaError::Incomplete,
                    streamed,
                };
            }
        }
    }
}

pub(super) fn done_reason(r: DoneReason) -> DoneReasonT {
    match r {
        DoneReason::Stop => DoneReasonT::Stop,
        DoneReason::Length => DoneReasonT::Length,
        DoneReason::Load => DoneReasonT::Other("load".to_owned()),
        DoneReason::Unload => DoneReasonT::Other("unload".to_owned()),
        DoneReason::Other(s) => DoneReasonT::Other(s),
    }
}

fn ns_to_ms(ns: Option<u64>) -> u32 {
    u32::try_from(ns.unwrap_or(0) / 1_000_000).unwrap_or(u32::MAX)
}

pub(super) fn gen_metrics(m: &RawMetrics) -> GenMetrics {
    let tokens_per_s = match (m.eval_count, m.eval_duration) {
        (Some(c), Some(ns)) if ns > 0 => c as f32 / (ns as f32 / 1e9),
        _ => 0.0,
    };
    GenMetrics {
        prompt_tokens: m.prompt_eval_count.unwrap_or(0),
        cached_tokens: m.prompt_eval_cached_count.unwrap_or(0),
        output_tokens: m.eval_count.unwrap_or(0),
        load_ms: ns_to_ms(m.load_duration),
        total_ms: ns_to_ms(m.total_duration),
        tokens_per_s,
    }
}

/// Maps a final Ollama error onto the scheduler's error.
pub(super) fn map_error(e: &OllamaError, estimated: u32, limit: u32) -> LlmError {
    match e {
        OllamaError::Connect(m) => LlmError::Unavailable(format!("cannot connect to Ollama: {m}")),
        OllamaError::ModelNotFound(m) => LlmError::Unavailable(format!("{m} is not installed")),
        OllamaError::ContextOverflow(_) => LlmError::ContextOverflow { estimated, limit },
        OllamaError::Cancelled => LlmError::Cancelled,
        other => LlmError::Ollama(other.to_string()),
    }
}
