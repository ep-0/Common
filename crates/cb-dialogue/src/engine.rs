//! `DialogueEngine`: dialogues, streaming turns, controls, harvest and critique.
//!
//! Prototype implementation (reduced rigor): one reply streams at a time per dialogue; prompts are assembled
//! append-only from the stored system message and each turn's `sent_content`; old turns are dropped (not folded into
//! a `<record>`) when the context runs out. TODO(prototype): ledger folds, fold-ahead, book changes mid-dialogue.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cb_llm::{DoneReasonT, GenEvent, GenRequest, LlmError, Scheduler};
use cb_prompts::dialogue::{
    CONTINUE_GUIDE, GuideParts, OPENER_USER_TEXT, Opener, render_guide, spec, system_message,
};
use cb_store::{DialogueMetaPatch, DialogueRecord, NewDialogue, Store};
use cb_types::{
    ChatMessage, ContextReport, CoreEvent, CritiqueComment, CritiqueIssue, DialogueControl,
    DialogueEvent, DialogueId, DialogueMode, DialogueView, EntryId, EventSink, HarvestResult,
    InsightCapture, InsightCandidate, JobId, JobOwner, ModeStateView, ModelProvenance, ModelRole,
    Priority, Seed, Settings, StartDialogue, TaskKind, Turn, TurnId, TurnOptions, TurnRole,
    TurnStatus,
};
use tokio_util::sync::CancellationToken;

use crate::assemble::{ContextBudget, StoredTurn, assemble};
use crate::book::BookContext;
use crate::error::DialogueError;
use crate::lint::lint_reply;
use crate::phase::{ModeState, advance_phase};
use crate::planner::{find_move, plan_move};

/// Seeds longer than this many characters get a head + tail excerpt (about 2000 tokens).
const MAX_SEED_CHARS: usize = 6400;
/// How often a streaming reply is checkpointed to the store.
const CHECKPOINT_EVERY: Duration = Duration::from_secs(2);

/// The dialogue engine. Cheap to clone (all clones share one set of streaming dialogues). Replies stream as
/// `CoreEvent::Dialogue` events through the [`cb_types::EventSink`]; at most one reply streams per dialogue.
#[derive(Clone)]
pub struct DialogueEngine {
    inner: Arc<Inner>,
}

/// Shared state: store, scheduler, events, settings, the book context and the streaming replies.
struct Inner {
    store: Store,
    sched: Scheduler,
    events: Arc<dyn EventSink>,
    settings: tokio::sync::watch::Receiver<Settings>,
    book: Arc<dyn BookContext>,
    active: Mutex<HashMap<DialogueId, (TurnId, CancellationToken)>>,
}

/// Removes a dialogue's entry from `active` when the streaming task ends (also on panic).
struct ActiveGuard {
    inner: Arc<Inner>,
    id: DialogueId,
    turn: TurnId,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        let mut active = self
            .inner
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if active.get(&self.id).is_some_and(|(t, _)| *t == self.turn) {
            active.remove(&self.id);
        }
    }
}

fn now() -> cb_types::Timestamp {
    jiff::Timestamp::now()
}

fn load_state(rec: &DialogueRecord) -> ModeState {
    serde_json::from_str(&rec.state_json)
        .unwrap_or_else(|_| ModeState::new(rec.summary.mode, rec.challenge))
}

fn seed_kind(seed: &Seed) -> &'static str {
    match seed {
        Seed::None => "none",
        Seed::Entry(_) => "entry",
        Seed::Selection { .. } => "selection",
        Seed::Text(_) => "text",
    }
}

/// A head + tail excerpt of a long seed.
fn excerpt(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= MAX_SEED_CHARS {
        return text.to_owned();
    }
    let head: String = chars[..MAX_SEED_CHARS * 2 / 3].iter().collect();
    let tail: String = chars[chars.len() - MAX_SEED_CHARS / 3..].iter().collect();
    format!("{head}\n[…]\n{tail}")
}

fn preview(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max {
        one_line
    } else {
        let mut s: String = one_line.chars().take(max.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

fn state_view(state: &ModeState, use_book: bool) -> ModeStateView {
    let spec = spec(state.mode);
    let phase = spec
        .phases
        .get(state.phase_ix)
        .or_else(|| spec.phases.last());
    ModeStateView {
        phase: phase.map(|p| p.label.to_owned()),
        phases: spec.phases.iter().map(|p| p.label.to_owned()).collect(),
        phase_ix: state.phase_ix,
        moves: phase
            .map(|p| {
                p.moves
                    .iter()
                    .map(|m| (m.id.to_owned(), m.label.to_owned()))
                    .collect()
            })
            .unwrap_or_default(),
        card: state
            .card
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        moves_used: state.moves_used.clone(),
        turn: state.turn,
        challenge: state.challenge,
        use_book,
    }
}

fn stored_turns(rec: &DialogueRecord) -> Vec<StoredTurn> {
    rec.turns
        .iter()
        .map(|(t, _)| StoredTurn {
            n: t.n,
            role: t.role,
            sent_content: t.sent_content.clone(),
            status: t.status,
            folded: t.n <= rec.folded_through,
        })
        .collect()
}

fn next_n(rec: &DialogueRecord) -> u32 {
    rec.turns.iter().map(|(t, _)| t.n).max().map_or(1, |n| n + 1)
}

impl DialogueEngine {
    /// `events` is cb_types::EventSink (cb-dialogue does not depend on cb-enrich).
    #[must_use]
    pub fn new(
        store: Store,
        sched: Scheduler,
        events: Arc<dyn EventSink>,
        settings: tokio::sync::watch::Receiver<Settings>,
        book: Arc<dyn BookContext>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                sched,
                events,
                settings,
                book,
                active: Mutex::new(HashMap::new()),
            }),
        }
    }

    fn emit(&self, e: DialogueEvent) {
        self.inner.events.emit(CoreEvent::Dialogue(e));
    }

    fn check_idle(&self, id: DialogueId) -> Result<(), DialogueError> {
        let active = self
            .inner
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match active.get(&id) {
            Some((turn, _)) => Err(DialogueError::Busy {
                dialogue: id,
                turn: *turn,
            }),
            None => Ok(()),
        }
    }

    async fn record(&self, id: DialogueId) -> Result<DialogueRecord, DialogueError> {
        self.inner
            .store
            .dialogues()
            .load(id)
            .await?
            .ok_or(DialogueError::NotFound(id))
    }

    async fn seed_text(&self, seed: &Seed) -> Result<String, DialogueError> {
        Ok(match seed {
            Seed::None => String::new(),
            Seed::Entry(e) => self
                .inner
                .store
                .entries()
                .originals(*e)
                .await?
                .into_iter()
                .max_by_key(|o| o.version)
                .map(|o| o.text)
                .unwrap_or_default(),
            Seed::Selection { text, .. } | Seed::Text(text) => text.clone(),
        })
    }

    /// Builds the byte-stable system message once and stores it with Dialogues::create(NewDialogue{..}). For an
    /// Opener::Model mode without first_message it appends the synthetic opener user turn (§2.3) and starts the reply.
    pub async fn start(&self, s: StartDialogue) -> Result<DialogueView, DialogueError> {
        let mode_spec = spec(s.mode);
        let seed_text = excerpt(self.seed_text(&s.seed).await?.trim());
        let context_block = if s.use_book {
            self.inner.book.context_block(&s.seed).await
        } else {
            None
        };
        let system = system_message(
            mode_spec,
            seed_kind(&s.seed),
            &seed_text,
            context_block.as_deref(),
        );
        let title = s
            .title
            .clone()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| {
                if seed_text.is_empty() {
                    mode_spec.name.to_owned()
                } else {
                    preview(&seed_text, 60)
                }
            });
        let state = ModeState::new(s.mode, s.challenge);
        let model = self.inner.settings.borrow().models.primary.name.clone();
        let id = DialogueId::new();
        self.inner
            .store
            .dialogues()
            .create(NewDialogue {
                id,
                mode: s.mode,
                title,
                seed: s.seed.clone(),
                seed_text,
                system_prompt: system,
                context_block,
                challenge: s.challenge,
                use_book: s.use_book,
                model: Some(model),
                state_json: serde_json::to_string(&state).unwrap_or_default(),
            })
            .await?;
        let opts = TurnOptions {
            think_deeper: s.think_deeper,
            ..TurnOptions::default()
        };
        match s.first_message {
            Some(first) if !first.trim().is_empty() => {
                self.send(id, first, opts).await?;
            }
            _ if mode_spec.opener == Opener::Model => {
                self.send_inner(id, OPENER_USER_TEXT.to_owned(), opts, true)
                    .await?;
            }
            _ => {}
        }
        self.view(id).await
    }

    /// Rebuilt from Dialogues::load (DialogueRecord).
    pub async fn view(&self, id: DialogueId) -> Result<DialogueView, DialogueError> {
        let rec = self.record(id).await?;
        let state = load_state(&rec);
        let num_ctx = self.inner.settings.borrow().models.primary.num_ctx;
        Ok(DialogueView {
            id,
            mode: rec.summary.mode,
            title: rec.summary.title.clone(),
            seed: rec.seed.clone(),
            seed_preview: preview(&rec.seed_text, 200),
            turns: rec
                .turns
                .iter()
                .filter(|(t, _)| t.status != TurnStatus::Superseded)
                .map(|(t, _)| t.clone())
                .collect(),
            state: state_view(&state, rec.use_book),
            context: ContextReport {
                num_ctx,
                ..ContextReport::default()
            },
        })
    }

    /// Err(Busy) while a reply is streaming in this dialogue (also for regenerate, edit_and_resend, continue_reply).
    /// Appends the user turn (text + `<guide>`) and starts the reply, which streams via events.
    pub async fn send(
        &self,
        id: DialogueId,
        text: String,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        self.send_inner(id, text, opts, false).await
    }

    async fn send_inner(
        &self,
        id: DialogueId,
        text: String,
        opts: TurnOptions,
        opener: bool,
    ) -> Result<TurnId, DialogueError> {
        self.check_idle(id)?;
        let rec = self.record(id).await?;
        let mut state = load_state(&rec);
        let mode_spec = spec(state.mode);
        let plan = plan_move(
            mode_spec,
            &state,
            &text,
            opts.move_id.as_deref(),
            opts.length,
        );
        let Some(phase) = mode_spec
            .phases
            .get(state.phase_ix)
            .or_else(|| mode_spec.phases.last())
        else {
            return Err(DialogueError::NotEditable("mode has no phases".into()));
        };
        let move_spec = plan.move_id.and_then(|m| find_move(mode_spec, m));
        let lints = std::mem::take(&mut state.lints_for_next);
        let guide = render_guide(&GuideParts {
            mode_switch: state.pending_mode_switch.then_some(mode_spec),
            phase,
            move_spec,
            challenge: state.challenge,
            steer: opts.steer.as_deref(),
            max_words: plan.max_words,
            lints: &lints,
            turn: state.turn + 1,
            record_note: None,
            book_change: None,
        });
        let (model, budget) = self.model_and_budget(&opts);
        let est = |t: &str| self.inner.sched.estimator().estimate(&model, t);
        let prompt = assemble(
            &rec.system_prompt,
            &stored_turns(&rec),
            if opener { OPENER_USER_TEXT } else { &text },
            &guide,
            &budget,
            &est,
        )?;
        let n = next_n(&rec);
        let user_turn = Turn {
            id: TurnId::new(),
            n,
            role: TurnRole::User,
            content: if opener { String::new() } else { text.clone() },
            sent_content: prompt.new_user.content.clone(),
            thinking: None,
            mode: state.mode,
            move_id: plan.move_id.map(str::to_owned),
            status: TurnStatus::Complete,
            model: None,
            metrics: None,
            created_at: now(),
        };
        self.inner
            .store
            .dialogues()
            .append_turn(id, user_turn)
            .await?;
        if !opener {
            advance_phase(mode_spec, &mut state, plan.move_id);
        }
        state.pending_mode_switch = false;
        self.save_state(id, &state, rec.use_book).await?;
        self.emit(DialogueEvent::Context {
            dialogue: id,
            report: prompt.report.clone(),
        });
        let mut messages = Vec::with_capacity(prompt.history.len() + 2);
        messages.push(ChatMessage::system(prompt.system));
        messages.extend(prompt.history);
        messages.push(prompt.new_user);
        self.start_reply(id, messages, n + 1, state.mode, plan.move_id, &opts)
            .await
    }

    fn model_and_budget(&self, opts: &TurnOptions) -> (String, ContextBudget) {
        let settings = self.inner.settings.borrow();
        let profile = match (&settings.models.deep, opts.deep_model) {
            (Some(deep), true) => deep,
            _ => &settings.models.primary,
        };
        (
            profile.name.clone(),
            ContextBudget::new(profile.num_ctx, opts.think_deeper),
        )
    }

    async fn save_state(
        &self,
        id: DialogueId,
        state: &ModeState,
        use_book: bool,
    ) -> Result<(), DialogueError> {
        self.inner
            .store
            .dialogues()
            .save_state(
                id,
                state.mode,
                serde_json::to_string(state).unwrap_or_default(),
            )
            .await?;
        self.emit(DialogueEvent::StateChanged {
            dialogue: id,
            state: state_view(state, use_book),
        });
        Ok(())
    }

    /// Appends the streaming assistant turn `n` and spawns the task that streams the reply into it.
    async fn start_reply(
        &self,
        id: DialogueId,
        messages: Vec<ChatMessage>,
        n: u32,
        mode: DialogueMode,
        move_id: Option<&'static str>,
        opts: &TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        let (model, _) = self.model_and_budget(opts);
        let family = self.inner.settings.borrow().models.primary.family;
        let turn_id = TurnId::new();
        let turn = Turn {
            id: turn_id,
            n,
            role: TurnRole::Assistant,
            content: String::new(),
            sent_content: String::new(),
            thinking: None,
            mode,
            move_id: move_id.map(str::to_owned),
            status: TurnStatus::Streaming,
            model: Some(model.clone()),
            metrics: None,
            created_at: now(),
        };
        self.inner.store.dialogues().append_turn(id, turn).await?;
        let token = CancellationToken::new();
        {
            let mut active = self
                .inner
                .active
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some((busy, _)) = active.get(&id) {
                return Err(DialogueError::Busy {
                    dialogue: id,
                    turn: *busy,
                });
            }
            active.insert(id, (turn_id, token.clone()));
        }
        let models = if opts.deep_model {
            vec![ModelRole::Deep, ModelRole::Primary]
        } else {
            vec![ModelRole::Primary]
        };
        let req = GenRequest {
            task: TaskKind::DialogueTurn,
            priority: Priority::Interactive,
            models,
            messages,
            think: opts.think_deeper,
            sampling: cb_prompts::sampling(TaskKind::DialogueTurn, family, opts.think_deeper),
            format: None,
            family: "dialogue",
            owner: JobOwner::Dialogue(id),
        };
        let guard = ActiveGuard {
            inner: self.inner.clone(),
            id,
            turn: turn_id,
        };
        let engine = self.clone();
        tokio::spawn(async move {
            let _guard = guard;
            engine.stream(id, turn_id, req, token).await;
        });
        Ok(turn_id)
    }

    /// Runs one reply: forwards deltas as events, checkpoints, finishes the turn, lints the reply.
    async fn stream(&self, id: DialogueId, turn: TurnId, req: GenRequest, token: CancellationToken) {
        let handle = self.inner.sched.submit(req);
        let mut content = String::new();
        let mut thinking = String::new();
        let mut last_checkpoint = Instant::now();
        let mut cancelled = false;
        loop {
            tokio::select! {
                () = token.cancelled() => {
                    handle.cancel();
                    cancelled = true;
                    break;
                }
                ev = handle.events.recv() => {
                    let Ok(ev) = ev else { break };
                    match ev {
                        GenEvent::Started { model, .. } => {
                            self.emit(DialogueEvent::TurnStarted { dialogue: id, turn, model });
                        }
                        GenEvent::Restarted { .. } => {
                            content.clear();
                            thinking.clear();
                            self.emit(DialogueEvent::Restarted { dialogue: id, turn });
                        }
                        GenEvent::Queued { .. } | GenEvent::Loading { .. } => {
                            self.emit(DialogueEvent::Waiting {
                                dialogue: id,
                                reason: "Waiting for the model".into(),
                            });
                        }
                        GenEvent::Thinking(t) => {
                            thinking.push_str(&t);
                            self.emit(DialogueEvent::Delta {
                                dialogue: id, turn, content: String::new(), thinking: t,
                            });
                        }
                        GenEvent::Content(c) => {
                            content.push_str(&c);
                            self.emit(DialogueEvent::Delta {
                                dialogue: id, turn, content: c, thinking: String::new(),
                            });
                        }
                        GenEvent::Done(_) => break,
                    }
                    if last_checkpoint.elapsed() >= CHECKPOINT_EVERY {
                        last_checkpoint = Instant::now();
                        let _ = self
                            .inner
                            .store
                            .dialogues()
                            .checkpoint_turn(turn, content.clone(), (!thinking.is_empty()).then(|| thinking.clone()))
                            .await;
                    }
                }
            }
        }
        let result = if cancelled {
            Err(LlmError::Cancelled)
        } else {
            handle.finish().await
        };
        let (status, metrics, final_content, final_thinking) = match result {
            Ok(out) => {
                let status = match out.done_reason {
                    DoneReasonT::Length => TurnStatus::Partial,
                    _ => TurnStatus::Complete,
                };
                (status, Some(out.metrics), out.text, out.thinking)
            }
            Err(LlmError::Cancelled) => (
                TurnStatus::Cancelled,
                None,
                content,
                (!thinking.is_empty()).then_some(thinking),
            ),
            Err(e) => {
                tracing::warn!(error = %e, "dialogue reply failed");
                let text = if content.is_empty() {
                    e.to_string()
                } else {
                    content
                };
                (TurnStatus::Failed, None, text, None)
            }
        };
        if let Err(e) = self
            .inner
            .store
            .dialogues()
            .finish_turn(
                turn,
                final_content.clone(),
                final_thinking,
                status,
                metrics.clone(),
            )
            .await
        {
            tracing::warn!(error = %e, "could not store the finished dialogue turn");
        }
        if matches!(status, TurnStatus::Complete | TurnStatus::Partial)
            && let Ok(rec) = self.record(id).await
        {
            let mut state = load_state(&rec);
            lint_reply(spec(state.mode), &mut state, &final_content);
            let _ = self.save_state(id, &state, rec.use_book).await;
        }
        self.emit(DialogueEvent::TurnFinished {
            dialogue: id,
            turn,
            status,
            metrics,
        });
    }

    /// Supersedes the last reply and resends the same prompt with a new seed.
    pub async fn regenerate(
        &self,
        id: DialogueId,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        self.check_idle(id)?;
        let rec = self.record(id).await?;
        let last_assistant = rec
            .turns
            .iter()
            .rev()
            .find(|(t, _)| t.role == TurnRole::Assistant && t.status != TurnStatus::Superseded)
            .map(|(t, _)| t.n)
            .ok_or_else(|| DialogueError::NotEditable("no reply to regenerate".into()))?;
        self.inner
            .store
            .dialogues()
            .supersede(id, last_assistant, None)
            .await?;
        let rec = self.record(id).await?;
        let state = load_state(&rec);
        let messages = self.replay_messages(&rec, &opts)?;
        let move_id = rec
            .turns
            .iter()
            .rev()
            .find(|(t, _)| t.role == TurnRole::User && t.status != TurnStatus::Superseded)
            .and_then(|(t, _)| t.move_id.as_deref())
            .and_then(|m| find_move(spec(state.mode), m))
            .map(|m| m.id);
        self.start_reply(id, messages, next_n(&rec), state.mode, move_id, &opts)
            .await
    }

    /// The prompt for the stored turns as they are (the last one must be a user turn).
    fn replay_messages(
        &self,
        rec: &DialogueRecord,
        opts: &TurnOptions,
    ) -> Result<Vec<ChatMessage>, DialogueError> {
        let mut turns = stored_turns(rec);
        let Some(pos) = turns
            .iter()
            .rposition(|t| t.role == TurnRole::User && t.status != TurnStatus::Superseded)
        else {
            return Err(DialogueError::NotEditable("no user turn to answer".into()));
        };
        let last_user = turns.remove(pos);
        turns.truncate(pos);
        let (model, budget) = self.model_and_budget(opts);
        let est = |t: &str| self.inner.sched.estimator().estimate(&model, t);
        let prompt = assemble(
            &rec.system_prompt,
            &turns,
            &last_user.sent_content,
            "",
            &budget,
            &est,
        )?;
        let mut messages = vec![ChatMessage::system(prompt.system)];
        messages.extend(prompt.history);
        messages.push(prompt.new_user);
        Ok(messages)
    }

    /// Supersedes user turn `turn` (the last user turn) and everything after it, then sends `text` in its place.
    pub async fn edit_and_resend(
        &self,
        id: DialogueId,
        turn: TurnId,
        text: String,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        self.check_idle(id)?;
        let rec = self.record(id).await?;
        let (t, _) = rec
            .turns
            .iter()
            .find(|(t, _)| t.id == turn)
            .ok_or(DialogueError::TurnNotFound(turn))?;
        if t.role != TurnRole::User {
            return Err(DialogueError::NotEditable("only author turns can be edited".into()));
        }
        self.inner
            .store
            .dialogues()
            .supersede(id, t.n, None)
            .await?;
        // TODO(prototype): roll the phase state back to before the edited turn.
        self.send(id, text, opts).await
    }

    /// After done_reason == length: asks the model to continue exactly where it stopped.
    pub async fn continue_reply(&self, id: DialogueId) -> Result<TurnId, DialogueError> {
        self.check_idle(id)?;
        let rec = self.record(id).await?;
        let state = load_state(&rec);
        let opts = TurnOptions::default();
        let (model, budget) = self.model_and_budget(&opts);
        let est = |t: &str| self.inner.sched.estimator().estimate(&model, t);
        let prompt = assemble(
            &rec.system_prompt,
            &stored_turns(&rec),
            "",
            CONTINUE_GUIDE,
            &budget,
            &est,
        )?;
        let n = next_n(&rec);
        self.inner
            .store
            .dialogues()
            .append_turn(
                id,
                Turn {
                    id: TurnId::new(),
                    n,
                    role: TurnRole::User,
                    content: String::new(),
                    sent_content: prompt.new_user.content.clone(),
                    thinking: None,
                    mode: state.mode,
                    move_id: None,
                    status: TurnStatus::Complete,
                    model: None,
                    metrics: None,
                    created_at: now(),
                },
            )
            .await?;
        let mut messages = vec![ChatMessage::system(prompt.system)];
        messages.extend(prompt.history);
        messages.push(prompt.new_user);
        self.start_reply(id, messages, n + 1, state.mode, None, &opts)
            .await
    }

    /// Stops the reply streaming in this dialogue, if any. Never blocks.
    pub fn stop(&self, id: DialogueId) {
        let active = self
            .inner
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, token)) = active.get(&id) {
            token.cancel();
        }
    }

    /// Every control carries the DialogueId. Persists through `Dialogues::update_meta` and `save_state`; never rewrites
    /// the stored system prompt (only a fold does).
    pub async fn control(&self, id: DialogueId, c: DialogueControl) -> Result<(), DialogueError> {
        let rec = self.record(id).await?;
        let mut state = load_state(&rec);
        let mut patch = DialogueMetaPatch::default();
        let mut use_book = rec.use_book;
        match c {
            DialogueControl::SwitchMode(m) => {
                if m != state.mode {
                    state.mode = m;
                    state.phase_ix = 0;
                    state.user_turns_in_phase = 0;
                    state.card.clear();
                    state.pending_mode_switch = true;
                    patch.mode = Some(m);
                }
            }
            DialogueControl::SetChallenge(ch) => {
                state.challenge = ch;
                patch.challenge = Some(ch);
            }
            DialogueControl::NextPhase => {
                let last = spec(state.mode).phases.len().saturating_sub(1);
                state.phase_ix = (state.phase_ix + 1).min(last);
                state.user_turns_in_phase = 0;
            }
            DialogueControl::Rename(t) => patch.title = Some(t),
            DialogueControl::Archive(a) => patch.archived = Some(a),
            DialogueControl::SetUseBook(b) => {
                // TODO(prototype): carry the book change in the next guide (GuideParts::book_change).
                use_book = b;
                patch.use_book = Some(b);
            }
        }
        if patch != DialogueMetaPatch::default() {
            self.inner
                .store
                .dialogues()
                .update_meta(id, patch)
                .await?;
        }
        self.save_state(id, &state, use_book).await
    }

    /// Extracts insight candidates (plus the thesis, open-question and objection extras) with `user_words` aligned to
    /// author turns.
    pub async fn harvest(&self, id: DialogueId) -> Result<HarvestResult, DialogueError> {
        let rec = self.record(id).await?;
        let turns: Vec<(u32, TurnRole, &str)> = rec
            .turns
            .iter()
            .filter(|(t, _)| t.status != TurnStatus::Superseded && !t.content.trim().is_empty())
            .map(|(t, _)| (t.n, t.role, t.content.as_str()))
            .collect();
        // TODO(prototype): pass the rendered ledger record once folds exist.
        let req = cb_prompts::harvest::build(&turns, "");
        let ctx = req.ctx.clone();
        let v = self
            .inner
            .sched
            .structured::<cb_prompts::harvest::Out>(
                req,
                Priority::UserVisible,
                vec![ModelRole::Primary],
                JobOwner::Dialogue(id),
            )
            .await?;
        Ok(v.value.into_result(&ctx, &v.model))
    }

    /// One Entries::create_insight(InsightCapture) per pick: user_words -> original by the user + Distilled refinement;
    /// no user_words -> original by Model{model} (author_model set). Links derived_from the seed entry.
    pub async fn save_insights(
        &self,
        id: DialogueId,
        picks: Vec<InsightCandidate>,
    ) -> Result<Vec<EntryId>, DialogueError> {
        let rec = self.record(id).await?;
        let model = rec
            .model
            .clone()
            .unwrap_or_else(|| self.inner.settings.borrow().models.primary.name.clone());
        let seed = match rec.seed {
            Seed::Entry(e) => Some(e),
            _ => None,
        };
        let mut out = Vec::with_capacity(picks.len());
        for pick in picks {
            let turns: Vec<TurnId> = rec
                .turns
                .iter()
                .filter(|(t, _)| pick.turns.contains(&t.n))
                .map(|(t, _)| t.id)
                .collect();
            let author = pick.author_with(&model);
            let user_words = pick
                .user_words
                .clone()
                .filter(|w| !w.trim().is_empty());
            let (original, distilled) = match user_words {
                Some(words) => (
                    words,
                    Some((
                        pick.statement.clone(),
                        ModelProvenance {
                            model: model.clone(),
                            digest: None,
                            prompt_id: "harvest".into(),
                            prompt_version: 1,
                        },
                    )),
                ),
                None => (pick.statement.clone(), None),
            };
            let summary = self
                .inner
                .store
                .entries()
                .create_insight(InsightCapture {
                    dialogue: id,
                    turns,
                    kind: pick.kind,
                    original,
                    author,
                    distilled,
                    tags: Vec::new(),
                    seed,
                    private: false,
                })
                .await?;
            out.push(summary.id);
        }
        Ok(out)
    }

    /// Located comments on `passage`, whose first byte is at document offset `base`; each comment's quote is aligned to
    /// the passage (exact or fuzzy >= 0.9) and unalignable comments are dropped.
    pub async fn critique(
        &self,
        passage: String,
        base: usize,
        focus: Option<CritiqueIssue>,
    ) -> Result<Vec<CritiqueComment>, DialogueError> {
        let req = cb_prompts::critic::build(&passage, focus);
        let v = self
            .inner
            .sched
            .structured::<cb_prompts::critic::Out>(
                req,
                Priority::UserVisible,
                vec![ModelRole::Primary],
                JobOwner::Transient(JobId::new()),
            )
            .await?;
        Ok(v.value.into_comments(&passage, base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_seeds_are_excerpted() {
        let long = "word ".repeat(3000);
        let e = excerpt(&long);
        assert!(e.chars().count() < long.chars().count());
        assert!(e.contains("[…]"));
        assert_eq!(excerpt("short"), "short");
    }
}
