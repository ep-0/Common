//! Writing one reply into its turn: which model does it, how long it may take, what is told meanwhile and what is kept.
//! What is done for it is in `passes`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cb_llm::{GenEvent, GenOutcome, GenRequest, LlmError};
use cb_types::settings::{ModelFamily, ModelProfile};
use cb_types::{
    ChatMessage, Depth, DialogueEvent, JobOwner, ModelRole, Priority, TaskKind, TurnStatus, WorkStep,
};
use tokio::time::Instant;

use crate::engine::{Claim, DialogueEngine, load_state};
use crate::lint::lint_reply;
use crate::passes::{self, About, Desk, Pace, Plan};
use crate::phase::ModeState;
use crate::reply::{self, Ask, Broken, Call, End, Kind, Next, TOO_LONG, Why, Written};
use crate::times::{self, Times};

/// How often a reply that is being written is kept.
const CHECKPOINT_EVERY: Duration = Duration::from_secs(2);
/// A model reads about this many times as fast as it writes, as long as nothing was measured.
const READS_FASTER: f32 = 60.0;
/// What a conversation usually comes to, in tokens, for a guess before there is one.
const USUAL_PROMPT: u32 = 1500;
/// Room for what `harvest` and `critique` write, in tokens.
const TO_LIST: u32 = 2000;

/// One reply to write.
pub(crate) struct Job {
    pub ask: Ask,
    pub plan: Plan,
    pub about: About,
    /// `None` for the rest of a reply that was cut off.
    pub depth: Option<Depth>,
    /// The context the question was fitted to.
    pub num_ctx: u32,
}

/// Who writes a reply: the models in the order they are tried, and what is known of the first.
struct Writer {
    models: Vec<ModelRole>,
    profile: ModelProfile,
}

/// What the passes of one reply work with.
struct AtWork<'a> {
    engine: &'a DialogueEngine,
    claim: &'a Claim,
    models: Vec<ModelRole>,
    family: ModelFamily,
    /// The name its tokens are counted by.
    model: String,
    state: Option<ModeState>,
    /// Something follows the first draft, and can be left out.
    goes_on: bool,
    /// The reader was told that it has begun.
    begun: AtomicBool,
}

impl Desk for AtWork<'_> {
    async fn call(&self, c: Call) -> Result<GenOutcome, Broken> {
        self.make(c).await
    }

    fn tokens(&self, text: &str) -> u32 {
        self.engine.inner.sched.estimator().estimate(&self.model, text)
    }

    fn work(&self) -> Duration {
        self.claim.tracker.work()
    }

    fn hurried(&self) -> bool {
        self.claim.hurry.is_cancelled()
    }

    fn lint(&self, reply: &str) -> Vec<String> {
        let state = self.state.clone();
        state.map_or_else(Vec::new, |mut s| lint_reply(cb_prompts::dialogue::spec(s.mode), &mut s, reply))
    }

    async fn keep(&self, whole: &Written) {
        self.engine.store_reply(self.claim, whole, TurnStatus::Complete, None).await;
    }
}

impl AtWork<'_> {
    /// One call to the model: follows what comes, keeps a reply while it is written, and ends thinking that takes too
    /// long or that somebody does not want to wait for.
    async fn make(&self, c: Call) -> Result<GenOutcome, Broken> {
        let (claim, engine) = (self.claim, self.engine);
        let (dialogue, turn) = (claim.id, claim.turn);
        if claim.stop.is_cancelled() {
            return Err(Broken::new(Why::Stopped, String::new()));
        }
        // "Answer now" ends whatever is not the reply, and thinking.
        let only_helps = c.kind != Kind::Reply;
        let hurry = |thinks: bool| only_helps || thinks;
        let can_hurry = |thinks: bool| (self.goes_on || hurry(thinks)) && !claim.hurry.is_cancelled();
        claim.tracker.call(c.steps, can_hurry(c.think.is_some()));
        let handle = engine.inner.sched.submit(GenRequest {
            task: TaskKind::DialogueTurn,
            priority: Priority::Interactive,
            models: self.models.clone(),
            sampling: c.sampling(self.family),
            format: c.format(),
            messages: c.messages,
            think: c.think.is_some(),
            family: "dialogue",
            owner: JobOwner::Dialogue(dialogue),
        });
        let mut content = String::new();
        let mut thinking = String::new();
        let mut thought = 0;
        let mut thinks_since: Option<Instant> = None;
        let mut last_checkpoint = Instant::now();
        let broken = loop {
            let patience = if content.is_empty() && thinking.is_empty() {
                engine.inner.patience.first
            } else {
                engine.inner.patience.next
            };
            let thinks = c.think.is_some() && content.is_empty();
            let enough = async {
                let in_time = async {
                    match (c.think, thinks_since) {
                        (Some(l), Some(since)) if thinks => tokio::time::sleep_until(since + l.time).await,
                        _ => std::future::pending().await,
                    }
                };
                let wanted_now = async {
                    if hurry(thinks) { claim.hurry.cancelled().await } else { std::future::pending().await }
                };
                tokio::select! { () = in_time => {}, () = wanted_now => {} }
            };
            let event = async { handle.events.recv().await.ok() };
            let event = match reply::next(event, &claim.stop, enough, patience).await {
                Next::Stopped => break Some(Why::Stopped),
                Next::Silent => break Some(Why::Silent),
                Next::Enough => break Some(Why::Enough { notes: thinking }),
                Next::Over | Next::Event(GenEvent::Done(_)) => break None,
                Next::Event(ev) => ev,
            };
            claim.tracker.event(&event);
            match event {
                GenEvent::Started { model, .. } => {
                    if !self.begun.swap(true, Ordering::Relaxed) {
                        engine.emit(DialogueEvent::TurnStarted { dialogue, turn, model });
                    }
                }
                GenEvent::Restarted { .. } => {
                    content.clear();
                    thinking.clear();
                    (thought, thinks_since) = (0, None);
                    claim.tracker.can_hurry(can_hurry(c.think.is_some()));
                }
                GenEvent::Thinking(t) => {
                    thinks_since.get_or_insert_with(Instant::now);
                    // Mostly one token; what came while nobody listened is in one piece.
                    thought += u32::try_from(t.chars().count() / 8).unwrap_or(u32::MAX).max(1);
                    thinking.push_str(&t);
                    if content.is_empty() && c.think.is_some_and(|l| thought >= l.tokens) {
                        break Some(Why::Enough { notes: thinking });
                    }
                }
                GenEvent::Content(t) => {
                    if content.is_empty() {
                        claim.tracker.can_hurry(can_hurry(false));
                    }
                    content.push_str(&t);
                }
                GenEvent::Queued { .. } | GenEvent::Loading { .. } | GenEvent::Done(_) => {}
            }
            if c.kind == Kind::Reply && last_checkpoint.elapsed() >= CHECKPOINT_EVERY {
                last_checkpoint = Instant::now();
                let text = reply::join(&c.so_far, &content);
                let thinking = (!thinking.is_empty()).then(|| thinking.clone());
                let _ = engine.inner.store.dialogues().checkpoint_turn(turn, text, thinking).await;
            }
        };
        if let Some(why) = broken {
            handle.cancel();
            return Err(Broken::new(why, content));
        }
        handle.finish().await.map_err(|e| {
            tracing::info!(error = %e, "a call for a dialogue reply broke");
            let why = match e {
                LlmError::Cancelled => Why::Stopped,
                e => Why::Failed(e),
            };
            Broken::new(why, content)
        })
    }
}

impl DialogueEngine {
    /// Writes one reply into its turn and lets the dialogue go.
    pub(crate) async fn write_reply(&self, claim: Claim, job: Job) {
        let Job { ask, plan, about, depth, num_ctx } = job;
        let times = self.times().await;
        let wanted = depth.is_some_and(|d| self.deeper_model(d).is_some());
        let Writer { models, profile } = self.writer(&claim, wanted, num_ctx).await;
        let pace = self.pace(&times, &profile.name);
        claim.tracker.expect(depth.map(|d| {
            let tokens = |m: &ChatMessage| self.inner.sched.estimator().estimate(&profile.name, &m.content);
            let prompt = ask.messages.iter().map(tokens).sum();
            times.expected(d.key(), &profile.name, plan.guess(pace, prompt))
        }));
        let desk = AtWork {
            engine: self,
            claim: &claim,
            models,
            family: profile.family,
            model: profile.name,
            state: self.record(claim.id).await.ok().map(|r| load_state(&r)),
            goes_on: plan.test.is_some(),
            begun: AtomicBool::new(false),
        };
        let done = passes::run(&plan, &ask, &about, pace, &desk).await;
        drop(desk);
        let written = done.written;
        let (status, problem) = match &written.end {
            End::Whole => (TurnStatus::Complete, None),
            End::CutOff => (TurnStatus::Partial, Some(TOO_LONG)),
            End::Broken(Why::Stopped) => (TurnStatus::Cancelled, None),
            End::Broken(why) => {
                tracing::warn!(?why, "a dialogue reply failed twice");
                (TurnStatus::Failed, Some(why.in_words()))
            }
        };
        let stands = self.store_reply(&claim, &written, status, problem).await;
        if stands && matches!(status, TurnStatus::Complete | TurnStatus::Partial) {
            let _state = self.inner.states.lock().await;
            if let Ok(rec) = self.record(claim.id).await {
                let mut state = load_state(&rec);
                lint_reply(cb_prompts::dialogue::spec(state.mode), &mut state, &written.text);
                let _ = self.save_state(claim.id, &state, rec.use_book).await;
            }
        }
        // Only a reply that one model wrote from beginning to end says anything about it.
        if let Some(model) = written.models.first().filter(|_| written.models.len() == 1) {
            let took = depth.filter(|_| done.in_full).map(|d| (d.key(), claim.tracker.work()));
            self.learn(|t| {
                if let Some(m) = &written.metrics {
                    t.note_speed(model, m.output_tokens, m.tokens_per_s);
                }
                if let Some((what, took)) = took {
                    t.note_time(what, model, took);
                }
            })
            .await;
        }
        let (dialogue, turn) = (claim.id, claim.turn);
        // Let go first: whoever hears that the reply is finished may send the next message at once.
        drop(claim);
        self.emit(DialogueEvent::TurnFinished {
            dialogue,
            turn,
            status,
            metrics: written.metrics,
        });
    }

    /// Stores what there is of the reply. Returns whether it stands: one that is not whole gives way to an earlier one.
    async fn store_reply(&self, claim: &Claim, w: &Written, status: TurnStatus, problem: Option<&str>) -> bool {
        let stored = self
            .inner
            .store
            .dialogues()
            .finish_turn(
                claim.turn,
                w.text.clone(),
                w.thinking.clone(),
                status,
                w.metrics.clone(),
                problem.map(str::to_owned),
            )
            .await;
        stored.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "could not store the finished dialogue turn");
            true
        })
    }

    /// Who writes this reply: the deeper model where it is wanted and can be loaded, else the usual one. The scheduler
    /// unloads the others first, so two large models are never kept at once. As long as any reply is written with the
    /// deeper model it stays, and other replies go there too rather than push it out; the first that comes afterwards
    /// closes it.
    async fn writer(&self, claim: &Claim, wanted: bool, num_ctx: u32) -> Writer {
        let sched = self.inner.sched.clone();
        let usual = || Writer { models: vec![ModelRole::Primary], profile: self.usual_model() };
        let Some(deep) = sched.profile(ModelRole::Deep) else { return usual() };
        let deeper = || Writer {
            models: vec![ModelRole::Deep, ModelRole::Primary],
            profile: deep.clone(),
        };
        // What does not fit there waits for the usual one.
        let beside = || if deep.num_ctx >= num_ctx { deeper() } else { usual() };
        let open = sched.status().borrow().deep_active;
        if wanted {
            self.holds_deep(claim, true);
            if open {
                return deeper();
            }
        } else if self.deep_in_use() {
            return beside();
        } else if !open {
            return usual();
        }
        claim.tracker.wait_for(WorkStep::Loading);
        // In a task of its own: Stop does not wait for a model to load, and the loading is not left half done.
        let engine = self.clone();
        let change = tokio::spawn(async move {
            let _door = engine.inner.deep_door.lock().await;
            if wanted {
                return engine.inner.sched.enter_deep().await;
            }
            if !engine.deep_in_use() {
                engine.inner.sched.leave_deep().await;
            }
            Ok(())
        });
        let changed = tokio::select! {
            () = claim.stop.cancelled() => return usual(),
            r = change => r,
        };
        match changed {
            Ok(Ok(())) if wanted => deeper(),
            Ok(Ok(())) if self.deep_in_use() => beside(),
            Ok(Err(e)) => {
                tracing::info!(error = %e, "the deeper model is not available; using the usual one");
                self.holds_deep(claim, false);
                usual()
            }
            _ => usual(),
        }
    }

    fn holds_deep(&self, claim: &Claim, holds: bool) {
        if let Some(a) = self.inner.active().get_mut(&claim.id) {
            a.deep = holds;
        }
    }

    /// Whether a reply is being written with the deeper model.
    fn deep_in_use(&self) -> bool {
        self.inner.active().values().any(|a| a.deep)
    }

    /// The models for work that is done beside the replies: whichever is loaded, if this fits there.
    pub(crate) fn models_beside(&self, messages: &[ChatMessage]) -> Vec<ModelRole> {
        let sched = &self.inner.sched;
        let open = sched.status().borrow().deep_active || self.deep_in_use();
        let fits = |d: ModelProfile| {
            let tokens: u32 = messages.iter().map(|m| sched.estimator().estimate(&d.name, &m.content)).sum();
            tokens + TO_LIST <= d.num_ctx
        };
        if open && sched.profile(ModelRole::Deep).is_some_and(fits) {
            vec![ModelRole::Deep, ModelRole::Primary]
        } else {
            vec![ModelRole::Primary]
        }
    }

    /// How fast `model` is: as remembered, else as the scheduler has just measured, else as models of its size are.
    pub(crate) fn pace(&self, times: &Times, model: &str) -> Pace {
        let sched = &self.inner.sched;
        let usual = self.usual_model();
        let health = sched.status().borrow().health.clone();
        // The scheduler measures a lane, whichever model is on it.
        let lane = health.into_iter().find(|h| model == usual.name && h.lane == usual.lane);
        let write = times.speed(model, lane.as_ref().and_then(|h| h.tok_s_ema));
        let read = lane.and_then(|h| h.prefill_tok_s_ema).filter(|r| r.is_finite() && *r > 1.0);
        Pace { write, read: read.unwrap_or(write * READS_FASTER) }
    }

    /// How long answers take here.
    pub(crate) async fn times(&self) -> Times {
        let stored = self.inner.store.meta().get(times::KEY.into()).await;
        Times::read(stored.ok().flatten().as_deref())
    }

    pub(crate) async fn note_time(&self, what: &str, model: &str, took: Duration) {
        self.learn(|t| t.note_time(what, model, took)).await;
    }

    async fn learn(&self, what: impl FnOnce(&mut Times)) {
        let _alone = self.inner.times.lock().await;
        let before = self.times().await;
        let mut times = before.clone();
        what(&mut times);
        if times != before
            && let Err(e) = self.inner.store.meta().set(times::KEY.into(), times.json()).await
        {
            tracing::warn!(%e, "could not remember how long an answer took");
        }
    }

    /// How long an answer takes at each depth, in milliseconds: a guess until a few have been timed.
    pub async fn expected_times(&self) -> Vec<(Depth, u32)> {
        let times = self.times().await;
        let expected = |depth: Depth| {
            let usual = self.usual_model().name;
            // The deeper model may be set up and yet not be there: then the usual one has done the work so far.
            let model = match self.deeper_model(depth) {
                Some(deep) if times.knows(depth.key(), &deep.name) || !times.knows(depth.key(), &usual) => deep.name,
                _ => usual,
            };
            let guess = Plan::of(depth).guess(self.pace(&times, &model), USUAL_PROMPT);
            (depth, times.expected(depth.key(), &model, guess))
        };
        Depth::ALL.into_iter().map(expected).collect()
    }
}
