//! `DialogueEngine`: dialogues, streaming turns, controls, harvest and critique.
//!
//! Prototype implementation (reduced rigor): one reply streams at a time per dialogue; prompts are assembled
//! append-only from the stored system message and each turn's `sent_content`; old turns are dropped (not folded into
//! a `<record>`) when the context runs out. TODO(prototype): ledger folds, fold-ahead, book changes mid-dialogue.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use cb_llm::{LlmError, Scheduler};
use cb_prompts::dialogue::{
    GuideParts, MoveSpec, OPENER_USER_TEXT, OPENING_MAX_WORDS, OPENING_MOVE, Opener, TAKE_UP_MOVE,
    render_guide, spec, system_message,
};
use cb_store::{DialogueMetaPatch, DialogueRecord, NewDialogue, Store, StoreError};
use cb_types::settings::ModelProfile;
use cb_types::{
    ChatMessage, ContextReport, CoreEvent, CritiqueComment, CritiqueIssue, Depth, DialogueControl,
    DialogueEvent, DialogueId, DialogueMode, DialogueView, EntryId, EventSink, HarvestResult,
    InsightCapture, InsightCandidate, JobId, JobOwner, ModeStateView, ModelProvenance, ModelRole,
    NEW_DIALOGUE,
    Priority, Seed, Settings, StartDialogue, Turn, TurnId, TurnOptions, TurnRole, TurnStatus, Working,
    dialogue_title,
};
use tokio_util::sync::CancellationToken;

use crate::assemble::{ContextBudget, PromptPlan, StoredTurn, assemble};
use crate::book::BookContext;
use crate::error::DialogueError;
use crate::passes::{About, Plan, TO_WRITE};
use crate::phase::{ModeState, advance_phase};
use crate::planner::{MovePlan, find_move, plan_move};
use crate::progress::{Steps, Tracker};
use crate::reply::{Ask, CUT_OFF, Patience};
use crate::rewind;
use crate::times::KEEP;
use crate::writing::Job;

/// Seeds longer than this many characters get a head + tail excerpt (about 2000 tokens).
const MAX_SEED_CHARS: usize = 6400;
/// What `harvest` usually writes, in tokens.
const HARVEST_TOKENS: f32 = 400.0;

/// The dialogue engine. Cheap to clone (all clones share one set of replies being written). Where a reply is comes in
/// `CoreEvent::Dialogue` events through the [`cb_types::EventSink`]; at most one reply is written per dialogue.
#[derive(Clone)]
pub struct DialogueEngine {
    pub(crate) inner: Arc<Inner>,
}

/// Shared state: store, scheduler, events, settings, the book context and the replies being written.
pub(crate) struct Inner {
    pub(crate) store: Store,
    pub(crate) sched: Scheduler,
    events: Arc<dyn EventSink>,
    settings: tokio::sync::watch::Receiver<Settings>,
    book: Arc<dyn BookContext>,
    pub(crate) patience: Patience,
    /// Held while a dialogue's state is read, changed and written back, so that a mode chosen while a reply ends is not
    /// overwritten by what the reply had to note.
    pub(crate) states: tokio::sync::Mutex<()>,
    /// Held while the deeper model is opened or closed, so that nobody closes it in the moment somebody begins with it.
    pub(crate) deep_door: tokio::sync::Mutex<()>,
    /// Held while the times that answers take are read, added to and written back.
    pub(crate) times: tokio::sync::Mutex<()>,
    active: Mutex<HashMap<DialogueId, Active>>,
}

impl Inner {
    pub(crate) fn active(&self) -> MutexGuard<'_, HashMap<DialogueId, Active>> {
        self.active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The reply being written in a dialogue.
pub(crate) struct Active {
    turn: TurnId,
    stop: CancellationToken,
    hurry: CancellationToken,
    tracker: Tracker,
    /// It is written with the deeper model, which stays open until the last such reply is done.
    pub(crate) deep: bool,
}

/// A turn as the reader should see it. The store marks a reply that is still being written as partial, in case the app
/// ends before it does: it is streaming for as long as it is `writing`, and cut off for good once it is not.
fn as_seen(mut t: Turn, writing: Option<TurnId>) -> Turn {
    if writing == Some(t.id) {
        t.status = TurnStatus::Streaming;
        t.problem = None;
        return t;
    }
    if t.status == TurnStatus::Streaming {
        t.status = TurnStatus::Partial;
    }
    if t.role == TurnRole::Assistant
        && matches!(t.status, TurnStatus::Partial | TurnStatus::Failed)
        && t.problem.is_none()
    {
        t.problem = Some(CUT_OFF.into());
    }
    t
}

/// The turns that count. While a message is answered again, the new reply stands in the place of the one that it will
/// replace.
fn live(rec: &DialogueRecord, writing: Option<TurnId>) -> impl Iterator<Item = &Turn> {
    let turns = || rec.turns.iter().map(|(t, _)| t).filter(|t| t.status != TurnStatus::Superseded);
    let new = turns().find(|t| Some(t.id) == writing).map(|t| t.n);
    let asked = turns().filter(|t| t.role == TurnRole::User && Some(t.n) < new).map(|t| t.n).max();
    turns().filter(move |t| !(t.role == TurnRole::Assistant && Some(t.n) < new && Some(t.n) > asked))
}

/// A dialogue held for one reply: nothing else can be written in it until this is dropped (also on a panic).
pub(crate) struct Claim {
    inner: Arc<Inner>,
    pub(crate) id: DialogueId,
    pub(crate) turn: TurnId,
    pub(crate) stop: CancellationToken,
    /// Somebody wants the answer now.
    pub(crate) hurry: CancellationToken,
    pub(crate) tracker: Tracker,
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut active = self.inner.active();
        if active.get(&self.id).is_some_and(|a| a.turn == self.turn) {
            active.remove(&self.id);
        }
    }
}

/// The room a prompt was made for.
#[derive(Clone, Copy)]
struct Room {
    /// The most tokens a call for this reply may carry.
    prompt: u32,
    /// The most it may think.
    thought: u32,
    num_ctx: u32,
}

/// What a reply is asked for with.
#[derive(Clone, Copy)]
enum Said<'a> {
    /// The author's next message.
    Text(&'a str),
    /// The author's message in place of the one with this number, and of all that came after it.
    Instead(&'a str, u32),
    /// Nothing: the AI speaks first, and does this.
    Opening(&'static MoveSpec),
}

fn now() -> cb_types::Timestamp {
    jiff::Timestamp::now()
}

pub(crate) fn load_state(rec: &DialogueRecord) -> ModeState {
    serde_json::from_str(&rec.state_json)
        .unwrap_or_else(|_| ModeState::new(rec.summary.mode, rec.challenge))
}

/// Goes over to mode `m` from its first phase on.
pub(crate) fn switch_mode(state: &mut ModeState, m: DialogueMode) {
    if m == state.mode {
        return;
    }
    state.mode = m;
    state.phase_ix = 0;
    state.user_turns_in_phase = 0;
    state.card.clear();
    state.lints_for_next.clear();
    state.pending_mode_switch = true;
}

/// Whether the author has said anything in the dialogue.
fn spoken(rec: &DialogueRecord) -> bool {
    rec.turns.iter().any(|(t, _)| {
        t.role == TurnRole::User
            && t.status != TurnStatus::Superseded
            && !t.content.trim().is_empty()
    })
}

fn seed_kind(seed: &Seed) -> &'static str {
    match seed {
        Seed::None => "none",
        Seed::Entry(_) => "entry",
        Seed::Selection { .. } => "selection",
        Seed::Text(_) => "text",
        Seed::Lesson(_) => "lesson",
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
            // What the model said is what it is shown again; only the user's turns were sent with something added.
            sent_content: match t.role {
                TurnRole::Assistant => t.content.clone(),
                _ => t.sent_content.clone(),
            },
            status: t.status,
            folded: t.n <= rec.folded_through,
        })
        .collect()
}

/// The messages of a prompt, in order.
fn messages_of(p: PromptPlan) -> Vec<ChatMessage> {
    let mut messages = Vec::with_capacity(p.history.len() + 2);
    messages.push(ChatMessage::system(p.system));
    messages.extend(p.history);
    messages.push(p.new_user);
    messages
}

pub(crate) fn next_n(rec: &DialogueRecord) -> u32 {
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
                patience: Patience::default(),
                states: tokio::sync::Mutex::new(()),
                deep_door: tokio::sync::Mutex::new(()),
                times: tokio::sync::Mutex::new(()),
                active: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub(crate) fn emit(&self, e: DialogueEvent) {
        self.inner.events.emit(CoreEvent::Dialogue(e));
    }

    fn check_idle(&self, id: DialogueId) -> Result<(), DialogueError> {
        match self.inner.active().get(&id) {
            Some(a) => Err(DialogueError::Busy {
                dialogue: id,
                turn: a.turn,
            }),
            None => Ok(()),
        }
    }

    /// Holds the dialogue for the reply `turn`, or says which reply is being written.
    pub(crate) fn claim(&self, id: DialogueId, turn: TurnId) -> Result<Claim, DialogueError> {
        let mut active = self.inner.active();
        if let Some(a) = active.get(&id) {
            return Err(DialogueError::Busy {
                dialogue: id,
                turn: a.turn,
            });
        }
        let (stop, hurry) = (CancellationToken::new(), CancellationToken::new());
        let events = Arc::clone(&self.inner.events);
        let tracker = Tracker::new(move |now| {
            events.emit(CoreEvent::Dialogue(DialogueEvent::Working { dialogue: id, turn, now }));
        });
        active.insert(
            id,
            Active {
                turn,
                stop: stop.clone(),
                hurry: hurry.clone(),
                tracker: tracker.clone(),
                deep: false,
            },
        );
        Ok(Claim {
            inner: Arc::clone(&self.inner),
            id,
            turn,
            stop,
            hurry,
            tracker,
        })
    }

    fn writing(&self, id: DialogueId) -> Option<(TurnId, Working)> {
        self.inner.active().get(&id).map(|a| (a.turn, a.tracker.now()))
    }

    pub(crate) async fn record(&self, id: DialogueId) -> Result<DialogueRecord, DialogueError> {
        self.inner
            .store
            .dialogues()
            .load(id)
            .await?
            .ok_or(DialogueError::NotFound(id))
    }

    /// The record of a dialogue something can be written in: one in the trash has to be brought back first.
    pub(crate) async fn open_record(&self, id: DialogueId) -> Result<DialogueRecord, DialogueError> {
        let rec = self.record(id).await?;
        if rec.deleted_at.is_some() {
            return Err(DialogueError::NotFound(id));
        }
        Ok(rec)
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
            Seed::Lesson(l) => l.text.clone(),
        })
    }

    /// Builds the byte-stable system message once and stores it with Dialogues::create(NewDialogue{..}). Without a
    /// `first_message` the AI speaks first (not in plain discussion): the model writes the opening about the seed (§2.3);
    /// with nothing to go on, the mode's ready-made line stands there at once.
    pub async fn start(&self, s: StartDialogue) -> Result<DialogueView, DialogueError> {
        self.begin(s, None).await
    }

    /// The same for a dialogue that begins with `point`, something the AI has said about the seed elsewhere. The model
    /// sees it later as its own words.
    pub async fn start_from_point(
        &self,
        s: StartDialogue,
        point: String,
    ) -> Result<DialogueView, DialogueError> {
        self.begin(s, Some(point)).await
    }

    async fn begin(
        &self,
        s: StartDialogue,
        point: Option<String>,
    ) -> Result<DialogueView, DialogueError> {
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
                    NEW_DIALOGUE.to_owned()
                } else {
                    preview(&seed_text, 60)
                }
            });
        let state = ModeState::new(s.mode, s.challenge);
        let model = self.usual_model().name;
        let id = DialogueId::new();
        self.inner
            .store
            .dialogues()
            .create(NewDialogue {
                id,
                mode: s.mode,
                title,
                seed: s.seed.clone(),
                seed_text: seed_text.clone(),
                system_prompt: system,
                context_block,
                challenge: s.challenge,
                use_book: s.use_book,
                model: Some(model),
                state_json: serde_json::to_string(&state).unwrap_or_default(),
            })
            .await?;
        let opts = TurnOptions {
            depth: s.depth,
            ..TurnOptions::default()
        };
        let opened = match (point, s.first_message) {
            (Some(point), _) => self.open_ready_made(id, 1, s.mode, &point).await,
            (_, Some(first)) if !first.trim().is_empty() => {
                self.send(id, first, opts).await.map(drop)
            }
            _ if mode_spec.opener == Opener::User => Ok(()),
            _ if seed_text.is_empty() => {
                self.open_ready_made(id, 1, s.mode, s.mode.opening_line()).await
            }
            _ => self.open_about_seed(id, &opts).await,
        };
        if let Err(e) = opened {
            // Nothing was said, so there is nothing to list: each retry would leave another empty dialogue.
            if let Err(e) = self.inner.store.dialogues().remove_if_empty(id).await {
                tracing::warn!(%e, "could not remove an empty dialogue");
            }
            return Err(e);
        }
        self.view(id).await
    }

    async fn open_about_seed(&self, id: DialogueId, opts: &TurnOptions) -> Result<(), DialogueError> {
        let claim = self.claim(id, TurnId::new())?;
        let rec = self.open_record(id).await?;
        let state = load_state(&rec);
        self.ask(claim, &rec, state, Said::Opening(&OPENING_MOVE), opts)
            .await
            .map(drop)
    }

    /// First words that are there already (a mode's, or a point made elsewhere) as the AI's first turn, from turn
    /// number `n` on. The model sees them later as its own.
    async fn open_ready_made(
        &self,
        id: DialogueId,
        n: u32,
        mode: DialogueMode,
        words: &str,
    ) -> Result<(), DialogueError> {
        self.say_ready_made(id, n, mode, OPENER_USER_TEXT, words).await
    }

    /// The same as an answer to `asked`, which the model sees as the author's and which is not shown.
    pub(crate) async fn say_ready_made(
        &self,
        id: DialogueId,
        n: u32,
        mode: DialogueMode,
        asked: &str,
        words: &str,
    ) -> Result<(), DialogueError> {
        let turn = |n, role, content: &str, sent: &str| Turn {
            id: TurnId::new(),
            n,
            role,
            content: content.to_owned(),
            sent_content: sent.to_owned(),
            thinking: None,
            mode,
            move_id: None,
            status: TurnStatus::Complete,
            model: None,
            metrics: None,
            problem: None,
            created_at: now(),
        };
        let dialogues = self.inner.store.dialogues();
        dialogues
            .append_turn(id, turn(n, TurnRole::User, "", asked))
            .await?;
        dialogues
            .append_turn(id, turn(n + 1, TurnRole::Assistant, words, ""))
            .await?;
        Ok(())
    }

    /// Stores what was `said`, in place of the turns from `instead` on if that is given, with `words` as the answer to it:
    /// the model is not asked.
    async fn answered(
        &self,
        claim: Claim,
        rec: &DialogueRecord,
        mut state: ModeState,
        said: &str,
        instead: Option<u32>,
        words: String,
    ) -> Result<TurnId, DialogueError> {
        let (id, reply) = (claim.id, claim.turn);
        let turn = |turn_id, n, role, text: &str, sent: &str| Turn {
            id: turn_id,
            n,
            role,
            content: text.to_owned(),
            sent_content: sent.to_owned(),
            thinking: None,
            mode: state.mode,
            move_id: None,
            status: TurnStatus::Complete,
            model: None,
            metrics: None,
            problem: None,
            created_at: now(),
        };
        let n = next_n(rec);
        let asked = turn(TurnId::new(), n, TurnRole::User, said, said);
        let answer = turn(reply, n + 1, TurnRole::Assistant, &words, "");
        let dialogues = self.inner.store.dialogues();
        match instead {
            Some(from) => dialogues.replace_from(id, from, asked).await?,
            None => dialogues.append_turn(id, asked).await?,
        }
        dialogues.append_turn(id, answer).await?;
        advance_phase(spec(state.mode), &mut state, None);
        self.save_state(id, &state, rec.use_book).await?;
        drop(claim);
        self.emit(DialogueEvent::TurnFinished { dialogue: id, turn: reply, status: TurnStatus::Complete, metrics: None });
        Ok(reply)
    }

    /// Goes over to `mode` and lets the AI speak first in it, about the point where the dialogue stands. As long as the
    /// author has said nothing, the opening of another mode gives way to this one's. Going back to plain discussion says
    /// nothing. `Err(Busy)` while a reply is being written.
    pub async fn open_in_mode(
        &self,
        id: DialogueId,
        mode: DialogueMode,
        opts: TurnOptions,
    ) -> Result<DialogueView, DialogueError> {
        let claim = self.claim(id, TurnId::new())?;
        let mut rec = self.open_record(id).await?;
        let mut state = load_state(&rec);
        switch_mode(&mut state, mode);
        let silent = spec(mode).opener == Opener::User;
        if spoken(&rec) {
            self.save_state(id, &state, rec.use_book).await?;
            if !silent {
                self.ask(claim, &rec, state, Said::Opening(&TAKE_UP_MOVE), &opts)
                    .await?;
            }
            return self.view(id).await;
        }
        // Nothing was said yet: as if the dialogue had begun in this mode.
        state.pending_mode_switch = false;
        rec.system_prompt = system_message(
            spec(mode),
            seed_kind(&rec.seed),
            &rec.seed_text,
            rec.context_block.as_deref(),
        );
        let dialogues = self.inner.store.dialogues();
        dialogues
            .set_system_prompt(
                id,
                rec.system_prompt.clone(),
                rec.context_block.clone(),
                rec.folded_through,
            )
            .await?;
        if matches!(rec.seed, Seed::Lesson(_)) {
            // The question is the lesson's and stays, whatever the mode.
            self.save_state(id, &state, rec.use_book).await?;
            drop(claim);
            return self.view(id).await;
        }
        dialogues.supersede(id, 1, None).await?;
        self.save_state(id, &state, rec.use_book).await?;
        for (t, _) in &mut rec.turns {
            t.status = TurnStatus::Superseded;
        }
        if silent {
            drop(claim);
        } else if rec.seed_text.is_empty() {
            self.open_ready_made(id, next_n(&rec), mode, mode.opening_line()).await?;
            drop(claim);
        } else {
            self.ask(claim, &rec, state, Said::Opening(&OPENING_MOVE), &opts)
                .await?;
        }
        self.view(id).await
    }

    /// Rebuilt from Dialogues::load (DialogueRecord).
    pub async fn view(&self, id: DialogueId) -> Result<DialogueView, DialogueError> {
        // Asked before and after the turns are read: a reply that begins or ends in between is read again, so that it is
        // never taken for one that was cut off.
        let (mut writing, mut rec) = (self.writing(id), self.record(id).await?);
        while self.writing(id).map(|w| w.0) != writing.map(|w| w.0) {
            (writing, rec) = (self.writing(id), self.record(id).await?);
        }
        let state = load_state(&rec);
        let num_ctx = self.usual_model().num_ctx;
        Ok(DialogueView {
            id,
            mode: rec.summary.mode,
            title: rec.summary.title.clone(),
            seed: rec.seed.clone(),
            seed_text: rec.seed_text.clone(),
            turns: live(&rec, writing.map(|w| w.0))
                .map(|t| as_seen(t.clone(), writing.map(|w| w.0)))
                .collect(),
            state: state_view(&state, rec.use_book),
            context: ContextReport {
                num_ctx,
                ..ContextReport::default()
            },
            writing: writing.map(|w| w.1),
            lesson: crate::lesson::now(&rec),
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
        if text.trim().is_empty() && opts.move_id.is_none() {
            return Err(DialogueError::NotEditable("the message is empty".into()));
        }
        let claim = self.claim(id, TurnId::new())?;
        let rec = self.open_record(id).await?;
        // A dialogue that began with the AI's first words is called by the author's.
        if rec.summary.title == NEW_DIALOGUE && !spoken(&rec) && !text.trim().is_empty() {
            self.rename(id, dialogue_title(&text)).await?;
        }
        let state = load_state(&rec);
        if let Some(words) = crate::lesson::answer(&rec, &text, None, &opts) {
            return self.answered(claim, &rec, state, &text, None, words).await;
        }
        let opts = crate::lesson::guided(&rec, &text, None, opts)?;
        self.ask(claim, &rec, state, Said::Text(&text), &opts).await
    }

    /// Appends a user turn (what was `said` and its `<guide>`) and starts the reply `claim` is for. Where the AI speaks
    /// first the turn holds only the guide and is not shown.
    async fn ask(
        &self,
        claim: Claim,
        rec: &DialogueRecord,
        mut state: ModeState,
        said: Said<'_>,
        opts: &TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        let id = claim.id;
        let (text, replaces, opening) = match said {
            Said::Text(text) => (text, None, None),
            Said::Instead(text, from) => (text, Some(from), None),
            Said::Opening(m) => ("", None, Some(m)),
        };
        let mode_spec = spec(state.mode);
        let plan = match opening {
            Some(m) => MovePlan {
                move_id: Some(m.id),
                extra: Vec::new(),
                max_words: mode_spec.max_words.min(OPENING_MAX_WORDS),
            },
            None => plan_move(mode_spec, &state, text, opts.move_id.as_deref(), opts.length),
        };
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
        let depth = self.depth(opts, opening.is_some());
        // Begun about a passage, the conversation starts with a message like any other. Later the guide is enough.
        let begins = opening.is_some() && !spoken(rec);
        let mut turns = stored_turns(rec);
        turns.retain(|t| replaces.is_none_or(|from| t.n < from));
        let (prompt, room) = self.prompt(
            &rec.system_prompt,
            &turns,
            if begins { OPENER_USER_TEXT } else { text },
            &guide,
            depth,
        )?;
        let n = next_n(rec);
        let user_turn = Turn {
            id: TurnId::new(),
            n,
            role: TurnRole::User,
            content: text.to_owned(),
            sent_content: prompt.new_user.content.clone(),
            thinking: None,
            mode: state.mode,
            move_id: plan.move_id.map(str::to_owned),
            status: TurnStatus::Complete,
            model: None,
            metrics: None,
            problem: None,
            created_at: now(),
        };
        let dialogues = self.inner.store.dialogues();
        match replaces {
            Some(from) => dialogues.replace_from(id, from, user_turn).await?,
            None => dialogues.append_turn(id, user_turn).await?,
        }
        if opening.is_none() {
            advance_phase(mode_spec, &mut state, plan.move_id);
        }
        state.pending_mode_switch = false;
        self.save_state(id, &state, rec.use_book).await?;
        self.emit(DialogueEvent::Context {
            dialogue: id,
            report: prompt.report.clone(),
        });
        let job = self.job(depth, messages_of(prompt), room, rec, text);
        self.start_reply(claim, job, n + 1, state.mode, plan.move_id)
            .await
    }

    /// How long a reply may take: as chosen for this one, else as set. First words are short and are thought about once.
    fn depth(&self, opts: &TurnOptions, opening: bool) -> Depth {
        let depth = opts.depth.unwrap_or_else(|| self.inner.settings.borrow().dialogue.depth);
        if opening { depth.min(Depth::ThinkFirst) } else { depth }
    }

    /// What is done for a reply to `said`.
    fn job(&self, depth: Depth, messages: Vec<ChatMessage>, room: Room, rec: &DialogueRecord, said: &str) -> Job {
        Job {
            ask: Ask {
                messages,
                so_far: String::new(),
                think: None,
                steps: Steps::PLAIN,
                room: room.prompt,
            },
            plan: Plan::of(depth).with_room(room.thought),
            about: About {
                passage: rec.seed_text.clone(),
                said: said.to_owned(),
                lesson: crate::lesson::in_lesson(&rec.seed),
            },
            depth: Some(depth),
            num_ctx: room.num_ctx,
        }
    }

    /// The model that writes replies: the one that was chosen for this PC, with the context it is really loaded with.
    /// The settings may name another.
    pub(crate) fn usual_model(&self) -> ModelProfile {
        let chosen = self.inner.sched.profile(ModelRole::Primary);
        chosen.unwrap_or_else(|| self.inner.settings.borrow().models.primary.clone())
    }

    /// The deeper model, if one is set up and this depth asks for it.
    pub(crate) fn deeper_model(&self, depth: Depth) -> Option<ModelProfile> {
        (depth == Depth::TakeYourTime).then(|| self.inner.sched.profile(ModelRole::Deep)).flatten()
    }

    /// The model a reply is written with, and the room its prompt has. What goes to the deeper model has to fit the usual
    /// one, too, which takes its place when it cannot be loaded.
    fn model_and_budget(&self, depth: Depth) -> (String, ContextBudget) {
        let usual = self.usual_model();
        let (name, num_ctx) = match self.deeper_model(depth) {
            Some(deep) => (deep.name, deep.num_ctx.min(usual.num_ctx)),
            None => (usual.name, usual.num_ctx),
        };
        let thinks = Plan::of(depth).thinks();
        let mut budget = ContextBudget::new(num_ctx, thinks > 0);
        // Long thinking may have more room, but never so much that little is left for the conversation.
        let most = thinks + TO_WRITE;
        if thinks > 0 && most > budget.reserve_output {
            budget.reserve_output = (num_ctx / 5 * 2).clamp(budget.reserve_output, most);
        }
        (name, budget)
    }

    /// Assembles the prompt and says what room there is. Where the last exchanges do not fit whole, fewer of them are
    /// sent, and in the end none is kept for thinking: a long dialogue goes on rather than fail.
    fn prompt(
        &self,
        system: &str,
        turns: &[StoredTurn],
        text: &str,
        guide: &str,
        depth: Depth,
    ) -> Result<(PromptPlan, Room), DialogueError> {
        let (model, mut budget) = self.model_and_budget(depth);
        let est = |t: &str| self.inner.sched.estimator().estimate(&model, t);
        let least = ContextBudget::new(budget.num_ctx, false).reserve_output;
        loop {
            match assemble(system, turns, text, guide, &budget, &est) {
                Err(LlmError::ContextOverflow { .. }) if budget.min_verbatim_turns > 1 => {
                    budget.min_verbatim_turns /= 2;
                }
                Err(LlmError::ContextOverflow { .. }) if budget.reserve_output > least => {
                    budget.reserve_output = least;
                }
                r => {
                    let room = Room {
                        prompt: budget.room(),
                        thought: if budget.reserve_output > least { budget.reserve_output - TO_WRITE } else { 0 },
                        num_ctx: budget.num_ctx,
                    };
                    return Ok((r?, room));
                }
            }
        }
    }

    pub(crate) async fn save_state(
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

    /// Appends the reply `claim` is for as turn `n` and spawns the task that writes it.
    async fn start_reply(
        &self,
        claim: Claim,
        job: Job,
        n: u32,
        mode: DialogueMode,
        move_id: Option<&'static str>,
    ) -> Result<TurnId, DialogueError> {
        let (model, _) = self.model_and_budget(job.depth.unwrap_or_default());
        let turn = Turn {
            id: claim.turn,
            n,
            role: TurnRole::Assistant,
            content: String::new(),
            sent_content: String::new(),
            thinking: None,
            mode,
            move_id: move_id.map(str::to_owned),
            status: TurnStatus::Streaming,
            model: Some(model),
            metrics: None,
            problem: None,
            created_at: now(),
        };
        self.inner
            .store
            .dialogues()
            .append_turn(claim.id, turn)
            .await?;
        Ok(self.spawn_reply(claim, job))
    }

    fn spawn_reply(&self, claim: Claim, job: Job) -> TurnId {
        let (engine, turn) = (self.clone(), claim.turn);
        tokio::spawn(async move { engine.write_reply(claim, job).await });
        turn
    }

    /// Writes the reply to the last user turn again. The one that is there stays until the first whole text of the new one
    /// takes its place; if that never comes, the new one goes (`Dialogues::finish_turn`).
    pub async fn regenerate(
        &self,
        id: DialogueId,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        let claim = self.claim(id, TurnId::new())?;
        let rec = self.open_record(id).await?;
        let state = load_state(&rec);
        let asked = live(&rec, None)
            .filter(|t| t.role == TurnRole::User)
            .last()
            .ok_or_else(|| DialogueError::NotEditable("no reply to regenerate".into()))?;
        crate::lesson::check_not_the_lessons(&rec)?;
        // What the AI said first was asked for without a word of the author's.
        let depth = self.depth(&opts, asked.content.trim().is_empty());
        let (messages, room) = self.replay(&rec, depth)?;
        let move_id = asked
            .move_id
            .as_deref()
            .and_then(|m| find_move(spec(state.mode), m))
            .map(|m| m.id);
        let job = self.job(depth, messages, room, &rec, &asked.content);
        self.start_reply(claim, job, next_n(&rec), state.mode, move_id)
            .await
    }

    /// The prompt that asks for a reply to the last user turn, as it was sent, and the room it has.
    fn replay(
        &self,
        rec: &DialogueRecord,
        depth: Depth,
    ) -> Result<(Vec<ChatMessage>, Room), DialogueError> {
        let mut turns = stored_turns(rec);
        let Some(pos) = turns
            .iter()
            .rposition(|t| t.role == TurnRole::User && t.status != TurnStatus::Superseded)
        else {
            return Err(DialogueError::NotEditable("no user turn to answer".into()));
        };
        let last_user = turns.remove(pos);
        turns.truncate(pos);
        let (prompt, room) =
            self.prompt(&rec.system_prompt, &turns, &last_user.sent_content, "", depth)?;
        Ok((messages_of(prompt), room))
    }

    /// Sends `text` in place of the author's message `turn`, as if that and everything after it had not been said. Both
    /// stay in the database as superseded. Whatever can go wrong before the reply begins leaves the dialogue as it was.
    pub async fn edit_and_resend(
        &self,
        id: DialogueId,
        turn: TurnId,
        text: String,
        opts: TurnOptions,
    ) -> Result<TurnId, DialogueError> {
        if text.trim().is_empty() {
            return Err(DialogueError::NotEditable("the message is empty".into()));
        }
        let claim = self.claim(id, TurnId::new())?;
        let rec = self.open_record(id).await?;
        let turns = || rec.turns.iter().map(|(t, _)| t);
        let old = turns().find(|t| t.id == turn).ok_or(DialogueError::TurnNotFound(turn))?;
        if old.role != TurnRole::User
            || old.status == TurnStatus::Superseded
            || old.content.trim().is_empty()
        {
            return Err(DialogueError::NotEditable("only your own messages can be changed".into()));
        }
        let state = rewind::before(old, turns(), &load_state(&rec));
        let reply = match crate::lesson::answer(&rec, &text, Some(old.n), &opts) {
            Some(words) => self.answered(claim, &rec, state, &text, Some(old.n), words).await?,
            None => {
                let opts = crate::lesson::guided(&rec, &text, Some(old.n), opts)?;
                self.ask(claim, &rec, state, Said::Instead(&text, old.n), &opts).await?
            }
        };
        // A dialogue that is called by the message follows it. The reply is on its way whatever becomes of the name.
        if rec.summary.title == dialogue_title(&old.content)
            && let Err(e) = self.rename(id, dialogue_title(&text)).await
        {
            tracing::warn!(%e, "could not name a dialogue after its changed first message");
        }
        Ok(reply)
    }

    /// Goes on with a reply that was cut off or stopped, in the same turn: the reader gets one reply.
    pub async fn continue_reply(&self, id: DialogueId) -> Result<TurnId, DialogueError> {
        self.check_idle(id)?;
        let rec = self.open_record(id).await?;
        let last = rec
            .turns
            .iter()
            .map(|(t, _)| t)
            .rfind(|t| t.status != TurnStatus::Superseded && t.role != TurnRole::Note)
            .filter(|t| t.role == TurnRole::Assistant && !t.content.trim().is_empty())
            .ok_or_else(|| DialogueError::NotEditable("no reply to continue".into()))?;
        let claim = self.claim(id, last.id)?;
        let (messages, room) = self.replay(&rec, Depth::RightAway)?;
        self.inner.store.dialogues().reopen_turn(last.id).await?;
        let mut job = self.job(Depth::RightAway, messages, room, &rec, "");
        job.ask.so_far.clone_from(&last.content);
        // Half a sentence or half a page: the time it takes says nothing about another reply.
        job.depth = None;
        Ok(self.spawn_reply(claim, job))
    }

    /// Stops the reply being written in this dialogue, if any. Never blocks.
    pub fn stop(&self, id: DialogueId) {
        if let Some(a) = self.inner.active().get(&id) {
            a.stop.cancel();
        }
    }

    /// Ends the thinking for the reply being written, or gives the draft there is. Does nothing if there is nothing to
    /// hurry. Never blocks.
    pub fn hurry(&self, id: DialogueId) {
        if let Some(a) = self.inner.active().get(&id) {
            a.hurry.cancel();
        }
    }

    async fn rename(&self, id: DialogueId, title: String) -> Result<(), DialogueError> {
        let title = title.trim().to_owned();
        if title.is_empty() {
            return Err(DialogueError::NotEditable("a dialogue needs a name".into()));
        }
        let patch = DialogueMetaPatch {
            title: Some(title.clone()),
            ..DialogueMetaPatch::default()
        };
        self.inner.store.dialogues().update_meta(id, patch).await?;
        self.emit(DialogueEvent::Renamed {
            dialogue: id,
            title,
        });
        Ok(())
    }

    /// Puts a dialogue in the trash and stops a reply that is being written in it. Everything in it is kept.
    pub async fn delete(&self, id: DialogueId) -> Result<(), DialogueError> {
        self.inner.store.dialogues().trash(id).await.map_err(|e| match e {
            StoreError::NotFound => DialogueError::NotFound(id),
            e => e.into(),
        })?;
        self.stop(id);
        self.emit(DialogueEvent::Trashed { dialogue: id, deleted: true });
        Ok(())
    }

    /// Brings a dialogue back from the trash, as it was.
    pub async fn restore(&self, id: DialogueId) -> Result<(), DialogueError> {
        self.inner.store.dialogues().restore(id).await.map_err(|e| match e {
            StoreError::NotFound => DialogueError::NotFound(id),
            e => e.into(),
        })?;
        self.emit(DialogueEvent::Trashed { dialogue: id, deleted: false });
        Ok(())
    }

    /// Every control carries the DialogueId. Persists through `Dialogues::update_meta` and `save_state`; never rewrites
    /// the stored system prompt (only a fold does).
    pub async fn control(&self, id: DialogueId, c: DialogueControl) -> Result<(), DialogueError> {
        let _state = self.inner.states.lock().await;
        let rec = self.record(id).await?;
        let mut state = load_state(&rec);
        let mut patch = DialogueMetaPatch::default();
        let mut use_book = rec.use_book;
        match c {
            DialogueControl::SwitchMode(m) => {
                switch_mode(&mut state, m);
                patch.mode = Some(m);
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
            // A new name is no activity: the dialogue keeps its place in the lists.
            DialogueControl::Rename(t) => return self.rename(id, t).await,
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

    /// Follows a piece of work for whoever asked for it under the name `job`.
    fn follow(&self, job: JobId) -> Tracker {
        let events = Arc::clone(&self.inner.events);
        Tracker::new(move |now| events.emit(CoreEvent::Working { job, now }))
    }

    /// What the dialogue worked out, with `user_words` aligned to author turns. Of one that is too long for the model the
    /// end is read. Stops when nobody waits for it any more. Where it is comes in `CoreEvent::Working` with this `job`.
    pub async fn harvest(&self, id: DialogueId, job: JobId) -> Result<HarvestResult, DialogueError> {
        let rec = self.record(id).await?;
        let writing = self.writing(id).map(|w| w.0);
        let turns: Vec<(u32, TurnRole, &str)> = live(&rec, writing)
            .filter(|t| !t.content.trim().is_empty())
            .map(|t| (t.n, t.role, t.content.as_str()))
            .collect();
        let mut turns = turns.as_slice();
        let tracker = self.follow(job);
        let (times, model) = (self.times().await, self.usual_model().name);
        let guess = HARVEST_TOKENS / self.pace(&times, &model).write * 1000.0;
        tracker.expect(Some(times.expected(KEEP, &model, guess as u32)));
        tracker.call(Steps::PLAIN, false);
        loop {
            // TODO(prototype): pass the rendered ledger record once folds exist.
            let req = cb_prompts::harvest::build(turns, "");
            let ctx = req.ctx.clone();
            let models = self.models_beside(&req.messages);
            let heard = tracker.clone();
            let found = self
                .inner
                .sched
                .structured_watched::<cb_prompts::harvest::Out>(
                    req,
                    // Somebody waits for it, right after a conversation.
                    Priority::Interactive,
                    models,
                    JobOwner::Dialogue(id),
                    Box::new(move |ev| heard.event(ev)),
                )
                .await;
            match found {
                Err(LlmError::ContextOverflow { .. }) if turns.len() > 2 => {
                    turns = &turns[turns.len().div_ceil(4)..];
                }
                found => {
                    let v = found?;
                    self.note_time(KEEP, &v.model, tracker.work()).await;
                    return Ok(v.value.into_result(&ctx, &v.model));
                }
            }
        }
    }

    /// A note per pick, all of them or none: user_words -> original by the user, with the statement as a Distilled
    /// refinement where it says the same in other words; no user_words -> original by Model{model} (author_model set).
    /// Links derived_from the seed entry.
    pub async fn save_insights(
        &self,
        id: DialogueId,
        picks: Vec<InsightCandidate>,
    ) -> Result<Vec<EntryId>, DialogueError> {
        let rec = self.record(id).await?;
        let model = rec
            .model
            .clone()
            .unwrap_or_else(|| self.usual_model().name);
        let seed = match rec.seed {
            Seed::Entry(e) => Some(e),
            _ => None,
        };
        let mut notes = Vec::with_capacity(picks.len());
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
                Some(words) => {
                    let statement = pick.statement.trim();
                    let other = !statement.is_empty() && statement != words.trim();
                    let provenance = || ModelProvenance {
                        model: model.clone(),
                        digest: None,
                        prompt_id: "harvest".into(),
                        prompt_version: 2,
                    };
                    let distilled = other.then(|| (statement.to_owned(), provenance()));
                    (words, distilled)
                }
                None => (pick.statement.clone(), None),
            };
            notes.push(InsightCapture {
                dialogue: id,
                turns,
                kind: pick.kind,
                original,
                author,
                distilled,
                tags: Vec::new(),
                seed,
                private: false,
            });
        }
        let kept = self.inner.store.entries().create_insights(notes).await?;
        Ok(kept.into_iter().map(|s| s.id).collect())
    }

    /// Located comments on `passage`, whose first byte is at document offset `base`; each comment's quote is aligned to
    /// the passage (exact or fuzzy >= 0.9) and unalignable comments are dropped.
    /// A message somebody sends meanwhile interrupts it; it is read again afterwards. Where it is comes in
    /// `CoreEvent::Working` with this `job`.
    pub async fn critique(
        &self,
        passage: String,
        base: usize,
        focus: Option<CritiqueIssue>,
        job: JobId,
    ) -> Result<Vec<CritiqueComment>, DialogueError> {
        let req = cb_prompts::critic::build(&passage, focus);
        let models = self.models_beside(&req.messages);
        let tracker = self.follow(job);
        tracker.call(Steps::PLAIN, false);
        let v = self
            .inner
            .sched
            .structured_watched::<cb_prompts::critic::Out>(
                req,
                Priority::UserVisible,
                models,
                JobOwner::Transient(job),
                Box::new(move |ev| tracker.event(ev)),
            )
            .await?;
        Ok(v.value.into_comments(&passage, base))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_streaming_until_it_is_written() {
        let turn = |status| cb_types::Turn {
            id: TurnId::new(),
            n: 2,
            role: TurnRole::Assistant,
            content: "I".into(),
            sent_content: String::new(),
            thinking: None,
            mode: cb_types::DialogueMode::Open,
            move_id: None,
            status,
            model: None,
            metrics: None,
            problem: None,
            created_at: cb_types::Timestamp::now(),
        };
        // The store calls it partial from the first checkpoint on.
        for status in [TurnStatus::Partial, TurnStatus::Streaming] {
            let t = turn(status);
            assert_eq!(as_seen(t.clone(), Some(t.id)).status, TurnStatus::Streaming);
            let cut = as_seen(t.clone(), None);
            assert_eq!(cut.status, TurnStatus::Partial, "cut off for good, not being written for ever");
            assert_eq!(cut.problem.as_deref(), Some(CUT_OFF));
            assert_eq!(as_seen(t, Some(TurnId::new())).status, TurnStatus::Partial);
        }
        assert_eq!(as_seen(turn(TurnStatus::Complete), None).problem, None);
        assert_eq!(as_seen(turn(TurnStatus::Cancelled), None).problem, None, "the reader stopped it");
    }

    #[test]
    fn long_seeds_are_excerpted() {
        let long = "word ".repeat(3000);
        let e = excerpt(&long);
        assert!(e.chars().count() < long.chars().count());
        assert!(e.contains("[…]"));
        assert_eq!(excerpt("short"), "short");
    }
}
