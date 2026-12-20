//! Dialogues: scripted replies that go through the steps of their depth word by word at the script's `tokens_per_s`
//! (TurnStarted, Working and Delta..., TurnFinished, StateChanged). While a reply is written, send, regenerate,
//! edit-and-resend and continue fail with `CoreError::busy()`; `stop_turn` cancels it and `hurry_turn` shortens it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cb_types::{
    Challenge, CoreEvent, CritiqueComment, CritiqueIssue, Depth, DialogueControl, DialogueEvent,
    DialogueId, DialogueMode, DialogueQuery, DialogueSummary, DialogueView, EntryDetail, EntryId,
    EntryOrigin, EntryStatus, EntrySummary, GenMetrics, HarvestResult, HeadlinePref,
    InsightCandidate, InsightKind, JobId, LinkKind, ModeStateView, ModelProvenance, OriginalText, Page,
    NEW_DIALOGUE, Refinement, RefinementId, RefinementKind, RefinementStatus, RelatedEntry, Seed,
    StartDialogue, StatedSource, TagView, Timestamp, TrashedDialogue, Turn, TurnId, TurnOptions, TurnRole,
    TurnStatus, WorkStep, Working, dialogue_title,
};

use super::state::{FakeDialogue, FakeEntry, Fx, KeyOwner, State, Step, Streaming, not_found, refused};
use super::text;
use crate::CoreError;

/// Default page size of `list_dialogues` when the caller passes 0.
const DEFAULT_DIALOGUES: u32 = 50;

/// In a message: its reply breaks off, the first time.
const FAILS: &str = "[fails]";
/// A message that takes the place of another and has this in it is stored, and then something goes wrong. The next
/// try works.
const ONLY_STORED: &str = "[only stored]";
/// In a message: its reply breaks off when it is answered again.
const FAILS_AGAIN: &str = "[fails again]";
/// In a message: other work holds the model first, for [`WAITS`].
const WAITS_FIRST: &str = "[waits]";
/// In a message: the model has to be loaded first, for [`WAITS`].
const LOADS_FIRST: &str = "[loads]";
/// In a message: after the first piece nothing comes any more, until `stop_turn` or `hurry_turn`.
const STALLS: &str = "[stalls]";
const WAITS: Duration = Duration::from_secs(2);

/// Within a step, signs of life are told at most this often.
const TELL_EVERY: Duration = Duration::from_millis(500);

/// What the steps before and after the draft are made of. Only their number of words matters.
const WEIGHS: &str = "One could say that it is vague, or that it is a count, or that the question is the wrong one. ";
const THINKS: &str = "Weighing what the claim depends on before answering.";
const THINKS_LONGER: &str = "First what is said, then what it needs to be true, and then a case in which it would not \
                             be. The case is the better place to begin, for it is nearer to what was asked. ";
const TESTS: &str = "Somebody who denies it would ask why the case is not simply a different one. ";

/// How long an answer "has taken lately" at this depth.
const fn usual_ms(depth: Depth) -> u32 {
    match depth {
        Depth::RightAway => 4_000,
        Depth::ThinkFirst => 30_000,
        Depth::ThinkTwice => 60_000,
        Depth::TakeYourTime => 120_000,
    }
}

pub(super) fn expected_times() -> Vec<(Depth, u32)> {
    Depth::ALL.into_iter().map(|d| (d, usual_ms(d))).collect()
}

fn ms(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

/// Where a piece of work is that takes as long as the fake's answers do (`latency`).
pub(super) fn signs_of_life(job: JobId, latency: Duration, fx: &mut Fx) {
    let at = move |part: u32| {
        let so_far = ms(latency * part / 4);
        let now = Working {
            step: if part == 0 { WorkStep::Reading } else { WorkStep::Writing },
            elapsed_ms: so_far,
            work_ms: so_far,
            signs: part,
            ..Working::default()
        };
        CoreEvent::Working { job, now }
    };
    fx.emit(at(0));
    for part in 1..4 {
        if latency.is_zero() {
            fx.emit(at(part));
        } else {
            fx.later(latency * part / 4, move |inner| inner.with(|_, fx| fx.emit(at(part))));
        }
    }
}

/// Fastest and slowest delta cadence.
const MIN_TICK: Duration = Duration::from_millis(10);
const MAX_TICK: Duration = Duration::from_secs(2);

/// What a reply will say.
#[derive(Default)]
struct Reply {
    body: String,
    /// `None` for the rest of a reply that was stopped.
    depth: Option<Depth>,
    thinking: Option<String>,
    /// What was asked, for the marks in it.
    asked: String,
}

impl Streaming {
    fn can_hurry(&self) -> bool {
        let to_skip = |s: &Step| !s.step.is_waiting() && s.step != WorkStep::Writing;
        !self.hurried && self.steps.iter().any(to_skip)
    }

    fn now(&self) -> Working {
        let waits = self.waiting_since.map_or(Duration::ZERO, |t| t.elapsed());
        let elapsed = self.started.elapsed();
        Working {
            step: self.steps.front().map_or(WorkStep::Starting, |s| s.step),
            elapsed_ms: ms(elapsed),
            work_ms: ms(elapsed.saturating_sub(self.waited + waits)),
            expected_ms: self.expected_ms,
            signs: self.signs,
            quiet_ms: ms(self.heard.elapsed()),
            can_hurry: self.can_hurry(),
        }
    }

    fn tell(&mut self, dialogue: DialogueId, fx: &mut Fx) {
        self.told = Instant::now();
        let (turn, now) = (self.turn, self.now());
        fx.emit(CoreEvent::Dialogue(DialogueEvent::Working { dialogue, turn, now }));
    }

    /// Begins the first of `steps`.
    fn begin_step(&mut self) {
        if let Some(t) = self.waiting_since.take() {
            self.waited += t.elapsed();
        }
        self.heard = Instant::now();
        if self.steps.front().is_some_and(|s| s.step.is_waiting()) {
            self.waiting_since = Some(Instant::now());
        }
    }
}

/// The replies there were to the message that `turn` answers.
fn earlier(turns: &[Turn], turn: TurnId) -> Vec<usize> {
    let at = turns.iter().position(|t| t.id == turn).unwrap_or(0);
    let live = turns[..at].iter().enumerate().rev().filter(|(_, t)| t.status != TurnStatus::Superseded);
    live.take_while(|(_, t)| t.role == TurnRole::Assistant).map(|(ix, _)| ix).collect()
}

/// Leaves one reply to the message that `turn` answers: a `whole` one takes the place of the earlier one, any other gives
/// way to it, unless there is nothing in that. As the store does it, only that it keeps the one that gave way.
fn one_reply(d: &mut FakeDialogue, turn: TurnId, whole: bool) {
    let turns = &mut d.view.turns;
    let earlier = earlier(turns, turn);
    if !whole && earlier.iter().any(|ix| !turns[*ix].content.trim().is_empty()) {
        turns.retain(|t| t.id != turn);
        return;
    }
    for ix in earlier {
        turns[ix].status = TurnStatus::Superseded;
    }
}

impl State {
    fn dialogue_mut(&mut self, id: DialogueId) -> Result<&mut FakeDialogue, CoreError> {
        self.dialogues
            .get_mut(&id)
            .ok_or_else(|| not_found("dialogue"))
    }

    pub(super) fn dialogue_view(&self, id: DialogueId) -> Result<DialogueView, CoreError> {
        let d = self.dialogues.get(&id).ok_or_else(|| not_found("dialogue"))?;
        let mut v = d.view.clone();
        if let Some(s) = &d.streaming {
            v.writing = Some(s.now());
            // While a message is answered again, the new reply stands in the place of the one it will replace.
            for ix in earlier(&v.turns, s.turn) {
                v.turns[ix].status = TurnStatus::Superseded;
            }
        }
        if let Seed::Lesson(seed) = &v.seed {
            v.lesson = Some(cb_text::lessons::now(seed, &v.turns));
        }
        Ok(v)
    }

    pub(super) fn dialogue_active(&self) -> bool {
        self.dialogues.values().any(|d| d.streaming.is_some())
    }

    fn model_for(&self, o: &TurnOptions) -> String {
        let depth = o.depth.unwrap_or(self.settings.dialogue.depth);
        match (&self.settings.models.deep, depth == Depth::TakeYourTime) {
            (Some(deep), true) => deep.name.clone(),
            _ if self.settings.models.dialogue_on_fast => self.settings.models.fast.name.clone(),
            _ => self.settings.models.primary.name.clone(),
        }
    }

    pub(super) fn start_dialogue(
        &mut self,
        s: StartDialogue,
        point: Option<String>,
        fx: &mut Fx,
    ) -> Result<DialogueView, CoreError> {
        let seed_text = match &s.seed {
            Seed::None => String::new(),
            Seed::Entry(e) => self.entry(*e)?.detail.summary.display_text.clone(),
            Seed::Selection { text, .. } | Seed::Text(text) => text.clone(),
            Seed::Lesson(l) => l.text.clone(),
        };
        let seed_text = seed_text.trim().to_owned();
        let title = s
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if seed_text.is_empty() {
                    NEW_DIALOGUE.to_owned()
                } else {
                    text::title_from(&seed_text)
                }
            });
        let id = DialogueId::new();
        let view = DialogueView {
            id,
            mode: s.mode,
            title,
            seed: s.seed,
            seed_text,
            turns: Vec::new(),
            state: mode_state(s.mode, s.challenge, s.use_book),
            context: cb_types::ContextReport {
                num_ctx: self.settings.models.primary.num_ctx,
                ..Default::default()
            },
            writing: None,
            lesson: None,
        };
        self.dialogues.insert(
            id,
            FakeDialogue {
                view,
                archived: false,
                updated_at: Timestamp::now(),
                deleted_at: None,
                streaming: None,
            },
        );
        if let Some(point) = point {
            self.open_ready_made(id, point)?;
            return self.dialogue_view(id);
        }
        let options = TurnOptions {
            depth: s.depth,
            ..TurnOptions::default()
        };
        match s.first_message.filter(|m| !m.trim().is_empty()) {
            Some(first) => {
                self.send_turn(id, first, &options, fx)?;
            }
            // Nothing to go on: the mode's ready-made first words.
            None if self.dialogue_mut(id)?.nothing_to_go_on() && s.mode != DialogueMode::Open => {
                self.open_ready_made(id, s.mode.opening_line().to_owned())?;
            }
            None => {
                self.begin_reply(id, None, &options, fx)?;
            }
        }
        self.dialogue_view(id)
    }

    pub(super) fn check_idle(&self, id: DialogueId) -> Result<(), CoreError> {
        let d = self
            .dialogues
            .get(&id)
            .ok_or_else(|| not_found("dialogue"))?;
        if d.streaming.is_some() {
            return Err(CoreError::busy());
        }
        if d.deleted_at.is_some() {
            return Err(not_found("dialogue"));
        }
        if d.archived {
            return Err(refused(
                "Archived",
                "Unarchive this dialogue to continue it.",
            ));
        }
        Ok(())
    }

    fn push_turn(
        &mut self,
        id: DialogueId,
        role: TurnRole,
        content: String,
        status: TurnStatus,
        model: Option<String>,
    ) -> Result<TurnId, CoreError> {
        let d = self.dialogue_mut(id)?;
        let n = d.view.turns.iter().map(|t| t.n).max().unwrap_or(0) + 1;
        let turn = TurnId::new();
        d.view.turns.push(Turn {
            id: turn,
            n,
            role,
            sent_content: content.clone(),
            content,
            thinking: None,
            mode: d.view.mode,
            move_id: None,
            status,
            model,
            metrics: None,
            problem: None,
            created_at: Timestamp::now(),
        });
        d.updated_at = Timestamp::now();
        if role == TurnRole::User {
            d.view.state.turn += 1;
        }
        Ok(turn)
    }

    /// Returns the assistant turn that streams the reply.
    pub(super) fn send_turn(
        &mut self,
        id: DialogueId,
        body: String,
        o: &TurnOptions,
        fx: &mut Fx,
    ) -> Result<TurnId, CoreError> {
        self.check_idle(id)?;
        if body.trim().is_empty() && o.move_id.is_none() {
            return Err(refused("Not sent", "The message is empty."));
        }
        let d = self.dialogue_mut(id)?;
        if o.move_id.as_deref() == Some("lesson_gap") && !d.can_miss_something(&body) {
            return Err(refused("Not sent", "Say something about the question first."));
        }
        if d.view.title == NEW_DIALOGUE && !d.spoken() && !body.trim().is_empty() {
            d.view.title = dialogue_title(&body);
            fx.emit(renamed(d));
        }
        self.push_turn(id, TurnRole::User, body.clone(), TurnStatus::Complete, None)?;
        self.begin_reply(id, Some(&body), o, fx)
    }

    pub(super) fn regenerate(
        &mut self,
        id: DialogueId,
        o: &TurnOptions,
        fx: &mut Fx,
    ) -> Result<TurnId, CoreError> {
        self.check_idle(id)?;
        let d = self.dialogue_mut(id)?;
        let turns = &mut d.view.turns;
        let live = |t: &Turn| t.status != TurnStatus::Superseded;
        if turns.is_empty() {
            return Err(refused("Nothing to regenerate", "There is no reply yet."));
        }
        let last = turns.iter().rfind(|t| t.role != TurnRole::Note && live(t));
        if matches!(d.view.seed, Seed::Lesson(_)) && last.is_some_and(|t| t.role == TurnRole::Assistant && t.model.is_none()) {
            return Err(refused("Not written again", "This question is from the lesson."));
        }
        let asked = turns
            .iter()
            .rposition(|t| t.role == TurnRole::User && live(t));
        let prompt = asked.map(|ix| turns[ix].content.replace(FAILS, "").replace(FAILS_AGAIN, FAILS));
        // The reply that is there stays until there is a whole new one: see `one_reply`.
        self.begin_reply(id, prompt.as_deref(), o, fx)
    }

    /// Supersedes `turn` (a user turn) and everything after it, then sends `body` in its place. Everything that can
    /// refuse the call is checked first, so a refused call changes nothing.
    pub(super) fn edit_and_resend(
        &mut self,
        id: DialogueId,
        turn: TurnId,
        body: String,
        o: &TurnOptions,
        fx: &mut Fx,
    ) -> Result<TurnId, CoreError> {
        self.check_idle(id)?;
        if body.trim().is_empty() {
            return Err(refused("Not sent", "The message is empty."));
        }
        let d = self.dialogue_mut(id)?;
        let pos = d
            .view
            .turns
            .iter()
            .position(|t| {
                t.id == turn && t.role == TurnRole::User && t.status != TurnStatus::Superseded
            })
            .ok_or_else(|| not_found("message"))?;
        // A dialogue that is called by the message follows it.
        let goes_wrong = body.contains(ONLY_STORED) && !d.view.turns[pos].content.contains(ONLY_STORED);
        if d.view.title == dialogue_title(&d.view.turns[pos].content) {
            d.view.title = dialogue_title(&body);
            fx.emit(renamed(d));
        }
        for t in &mut d.view.turns[pos..] {
            t.status = TurnStatus::Superseded;
        }
        let said = |t: &&Turn| {
            t.role == TurnRole::User && t.status != TurnStatus::Superseded && !t.content.trim().is_empty()
        };
        d.view.state.turn = d.view.turns.iter().filter(said).count() as u32;
        if goes_wrong {
            self.push_turn(id, TurnRole::User, body, TurnStatus::Complete, None)?;
            return Err(refused("Not sent", "The disk is full."));
        }
        self.send_turn(id, body, o, fx)
    }

    /// Continues the last reply in the same turn.
    pub(super) fn continue_reply(
        &mut self,
        id: DialogueId,
        fx: &mut Fx,
    ) -> Result<TurnId, CoreError> {
        self.check_idle(id)?;
        let tps = self.tokens_per_s;
        let d = self.dialogue_mut(id)?;
        let mode = d.view.mode;
        let last = d
            .view
            .turns
            .iter_mut()
            .rev()
            .find(|t| t.role == TurnRole::Assistant && t.status != TurnStatus::Superseded)
            .ok_or_else(|| refused("Nothing to continue", "There is no reply yet."))?;
        last.status = TurnStatus::Streaming;
        last.problem = None;
        let turn = last.id;
        let model = last.model.clone().unwrap_or_default();
        let more = format!(" {}", continuation(mode));
        let generation = self.generation();
        let reply = Reply { body: more, ..Reply::default() };
        self.stream(id, turn, generation, reply, tps, &model, fx)?;
        Ok(turn)
    }

    /// Adds an assistant turn and starts streaming the scripted reply to `prompt`.
    fn begin_reply(
        &mut self,
        id: DialogueId,
        prompt: Option<&str>,
        o: &TurnOptions,
        fx: &mut Fx,
    ) -> Result<TurnId, CoreError> {
        let model = self.model_for(o);
        let tps = self.tokens_per_s;
        let d = self
            .dialogues
            .get(&id)
            .ok_or_else(|| not_found("dialogue"))?;
        let n = d
            .view
            .turns
            .iter()
            .filter(|t| t.role == TurnRole::Assistant)
            .count();
        let reply = reply_text(
            d.view.mode,
            d.view.state.challenge,
            prompt,
            n,
            &d.view.seed_text,
            o,
        );
        let mut depth = o.depth.unwrap_or(self.settings.dialogue.depth);
        if prompt.is_none_or(|p| p.trim().is_empty()) {
            // First words are short and are thought about once.
            depth = depth.min(Depth::ThinkFirst);
        }
        let thinks = depth >= Depth::ThinkFirst || d.view.mode == DialogueMode::Crux;
        let turn = self.push_turn(
            id,
            TurnRole::Assistant,
            String::new(),
            TurnStatus::Streaming,
            Some(model.clone()),
        )?;
        if let Some(t) = self
            .dialogue_mut(id)?
            .view
            .turns
            .iter_mut()
            .find(|t| t.id == turn)
        {
            t.move_id.clone_from(&o.move_id);
            t.sent_content.clear();
        }
        let generation = self.generation();
        let reply = Reply {
            body: reply,
            depth: Some(depth),
            thinking: thinks.then(|| THINKS.to_owned()),
            asked: prompt.unwrap_or_default().to_owned(),
        };
        self.stream(id, turn, generation, reply, tps, &model, fx)?;
        Ok(turn)
    }

    fn stream(
        &mut self,
        id: DialogueId,
        turn: TurnId,
        generation: u64,
        reply: Reply,
        tps: f32,
        model: &str,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let Reply { body, depth, thinking, asked } = reply;
        let again = format!("{body} That is the answer once it was checked.");
        let per_tick = if tps.is_finite() && tps > 0.0 {
            // ceil(tps / 30) words per delta (about 30 deltas a second at most).
            let n = (tps / 30.0).ceil();
            if (1.0..1_000.0).contains(&n) {
                n as usize
            } else {
                1
            }
        } else {
            usize::MAX
        };
        let step = |step, words: &str| {
            let words: Vec<&str> = words.split_inclusive(' ').collect();
            Step { step, pieces: words.chunks(per_tick).map(|c| c.concat()).collect() }
        };
        let mut steps = VecDeque::new();
        if asked.contains(WAITS_FIRST) {
            steps.push_back(step(WorkStep::WaitingForOther, ""));
        }
        if asked.contains(LOADS_FIRST) {
            steps.push_back(step(WorkStep::Loading, ""));
        }
        let depth_or_least = depth.unwrap_or_default();
        if depth_or_least == Depth::TakeYourTime {
            steps.push_back(step(WorkStep::OtherLine, WEIGHS));
        }
        if depth_or_least >= Depth::ThinkFirst {
            steps.push_back(step(WorkStep::Thinking, THINKS_LONGER));
        }
        let mut writing = step(WorkStep::Writing, &body);
        let breaks = asked.contains(FAILS);
        if breaks {
            writing.pieces.truncate(writing.pieces.len() / 2);
        }
        steps.push_back(writing);
        if depth_or_least >= Depth::ThinkTwice {
            steps.push_back(step(WorkStep::Testing, TESTS));
            steps.push_back(step(WorkStep::Rewriting, &again));
        }
        let tick = if tps.is_finite() && tps > 0.0 {
            Duration::try_from_secs_f32(per_tick as f32 / tps)
                .map_or(MAX_TICK, |d| d.clamp(MIN_TICK, MAX_TICK))
        } else {
            MIN_TICK
        };
        let d = self.dialogue_mut(id)?;
        let began = Instant::now();
        let mut s = Streaming {
            turn,
            generation,
            steps,
            thinking,
            expected_ms: depth.map(usual_ms),
            started: began,
            waited: Duration::ZERO,
            waiting_since: None,
            signs: 0,
            heard: began,
            told: began,
            tokens: 0,
            drafted: false,
            again: String::new(),
            hurried: false,
            breaks,
            stalls: asked.contains(STALLS),
            stands_still: false,
        };
        s.begin_step();
        d.updated_at = Timestamp::now();
        fx.emit(CoreEvent::Dialogue(DialogueEvent::TurnStarted {
            dialogue: id,
            turn,
            model: model.to_owned(),
        }));
        s.tell(id, fx);
        let waits = s.waiting_since.is_some();
        d.streaming = Some(s);
        schedule_tick(id, generation, tick, waits, fx);
        Ok(())
    }

    fn stream_tick(&mut self, id: DialogueId, generation: u64, tick: Duration, fx: &mut Fx) {
        let tps = self.tokens_per_s;
        let Some(d) = self.dialogues.get_mut(&id) else {
            return;
        };
        let Some(s) = d.streaming.as_mut().filter(|s| s.generation == generation) else {
            return;
        };
        let turn = s.turn;
        let step = s.steps.front_mut().and_then(|f| f.pieces.pop_front().map(|p| (f.step, p)));
        if let Some((step, piece)) = step {
            s.signs += 1;
            s.heard = Instant::now();
            s.tokens += text::word_count(&piece);
            match step {
                WorkStep::Writing => {
                    let thinking = s.thinking.take().unwrap_or_default();
                    if let Some(t) = d.view.turns.iter_mut().find(|t| t.id == turn) {
                        t.content.push_str(&piece);
                        if !thinking.is_empty() {
                            t.thinking = Some(thinking.clone());
                        }
                    }
                    fx.emit(CoreEvent::Dialogue(DialogueEvent::Delta {
                        dialogue: id,
                        turn,
                        content: piece,
                        thinking,
                    }));
                }
                WorkStep::Rewriting => s.again.push_str(&piece),
                _ => {}
            }
            if s.told.elapsed() >= TELL_EVERY {
                s.tell(id, fx);
            }
            s.stands_still = s.stalls;
            if !s.stands_still {
                schedule_tick(id, generation, tick, false, fx);
            }
            return;
        }
        let wrote = s.steps.pop_front().is_some_and(|f| f.step == WorkStep::Writing);
        if wrote && s.breaks {
            d.streaming = None;
            if let Some(t) = d.view.turns.iter_mut().find(|t| t.id == turn) {
                t.problem = Some("The AI stopped answering. Try again in a moment.".to_owned());
            }
            finish_turn(d, turn, TurnStatus::Failed, None, fx);
            return;
        }
        if !s.steps.is_empty() {
            s.drafted |= wrote;
            s.begin_step();
            s.tell(id, fx);
            schedule_tick(id, generation, tick, s.waiting_since.is_some(), fx);
            if wrote {
                // From here on there is a whole reply.
                one_reply(d, turn, true);
            }
            return;
        }
        let elapsed = ms(s.started.elapsed());
        let tokens = s.tokens;
        let again = std::mem::take(&mut s.again);
        d.streaming = None;
        if !again.is_empty()
            && let Some(t) = d.view.turns.iter_mut().find(|t| t.id == turn)
        {
            t.content = again;
        }
        let metrics = GenMetrics {
            prompt_tokens: 400 + 40 * d.view.state.turn,
            cached_tokens: 300,
            output_tokens: tokens,
            load_ms: 0,
            total_ms: elapsed,
            tokens_per_s: tps.max(0.0),
        };
        finish_turn(d, turn, TurnStatus::Complete, Some(metrics), fx);
    }

    /// Cancels the streaming reply; Ok when nothing streams.
    pub(super) fn stop_turn(&mut self, id: DialogueId, fx: &mut Fx) -> Result<(), CoreError> {
        let d = self.dialogue_mut(id)?;
        if let Some(s) = d.streaming.take() {
            // Stopped while it was being tested: the draft is a whole reply.
            let status = if s.drafted { TurnStatus::Complete } else { TurnStatus::Cancelled };
            finish_turn(d, s.turn, status, None, fx);
        }
        Ok(())
    }

    /// Only what is needed for a reply is still done; with a whole draft, nothing.
    pub(super) fn hurry_turn(&mut self, id: DialogueId, fx: &mut Fx) -> Result<(), CoreError> {
        let tick = Duration::from_millis(30);
        let d = self.dialogue_mut(id)?;
        let Some(s) = d.streaming.as_mut().filter(|s| s.can_hurry()) else { return Ok(()) };
        if s.drafted {
            let turn = s.turn;
            d.streaming = None;
            finish_turn(d, turn, TurnStatus::Complete, None, fx);
            return Ok(());
        }
        s.hurried = true;
        let before = s.steps.front().map(|f| f.step);
        s.steps.retain(|f| f.step.is_waiting() || f.step == WorkStep::Writing);
        if s.steps.front().map(|f| f.step) != before {
            s.begin_step();
        }
        s.tell(id, fx);
        s.stalls = false;
        if std::mem::take(&mut s.stands_still) {
            schedule_tick(id, s.generation, tick, false, fx);
        }
        Ok(())
    }

    pub(super) fn dialogue_control(
        &mut self,
        id: DialogueId,
        c: DialogueControl,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let d = self.dialogue_mut(id)?;
        match c {
            DialogueControl::SwitchMode(mode) => d.switch_mode(mode),
            DialogueControl::SetChallenge(ch) => d.view.state.challenge = ch,
            DialogueControl::NextPhase => {
                let st = &mut d.view.state;
                if st.phase_ix + 1 < st.phases.len() {
                    st.phase_ix += 1;
                    st.phase = st.phases.get(st.phase_ix).cloned();
                }
            }
            DialogueControl::Rename(name) => {
                let name = name.trim();
                if name.is_empty() {
                    return Err(refused("Not renamed", "A dialogue needs a title."));
                }
                d.view.title = name.to_owned();
                fx.emit(renamed(d));
                return Ok(());
            }
            DialogueControl::Archive(archived) => {
                d.archived = archived;
                return Ok(());
            }
            DialogueControl::SetUseBook(on) => d.view.state.use_book = on,
        }
        fx.emit(CoreEvent::Dialogue(DialogueEvent::StateChanged {
            dialogue: id,
            state: d.view.state.clone(),
        }));
        Ok(())
    }

    /// See `CoreApi::open_in_mode`.
    pub(super) fn open_in_mode(
        &mut self,
        id: DialogueId,
        mode: DialogueMode,
        o: &TurnOptions,
        fx: &mut Fx,
    ) -> Result<DialogueView, CoreError> {
        self.check_idle(id)?;
        let d = self.dialogue_mut(id)?;
        d.switch_mode(mode);
        let spoken = d.spoken();
        if !spoken && matches!(d.view.seed, Seed::Lesson(_)) {
            // The question is the lesson's and stays, whatever the mode.
            return self.dialogue_view(id);
        }
        if !spoken {
            for t in &mut d.view.turns {
                t.status = TurnStatus::Superseded;
            }
        }
        if mode != DialogueMode::Open {
            if d.nothing_to_go_on() {
                self.open_ready_made(id, mode.opening_line().to_owned())?;
            } else {
                let about = d.last_said();
                self.push_turn(id, TurnRole::User, String::new(), TurnStatus::Complete, None)?;
                self.begin_reply(id, about.as_deref(), o, fx)?;
            }
        }
        self.dialogue_view(id)
    }

    fn open_ready_made(&mut self, id: DialogueId, line: String) -> Result<(), CoreError> {
        self.say_ready_made(id, line)?;
        self.dialogue_mut(id)?.view.state.turn = 0;
        Ok(())
    }

    /// Words that are there already, after a message that isn't shown.
    pub(super) fn say_ready_made(&mut self, id: DialogueId, words: String) -> Result<(), CoreError> {
        let turn = self.dialogue_mut(id)?.view.state.turn;
        self.push_turn(id, TurnRole::User, String::new(), TurnStatus::Complete, None)?;
        self.push_turn(id, TurnRole::Assistant, words, TurnStatus::Complete, None)?;
        self.dialogue_mut(id)?.view.state.turn = turn;
        Ok(())
    }

    pub(super) fn delete_dialogue(
        &mut self,
        id: DialogueId,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        self.stop_turn(id, fx)?;
        self.dialogue_mut(id)?
            .deleted_at
            .get_or_insert_with(Timestamp::now);
        fx.emit(CoreEvent::Dialogue(DialogueEvent::Trashed {
            dialogue: id,
            deleted: true,
        }));
        Ok(())
    }

    pub(super) fn restore_dialogue(
        &mut self,
        id: DialogueId,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        self.dialogue_mut(id)?.deleted_at = None;
        fx.emit(CoreEvent::Dialogue(DialogueEvent::Trashed {
            dialogue: id,
            deleted: false,
        }));
        Ok(())
    }

    pub(super) fn dialogue_is_there(&self, id: DialogueId) -> bool {
        self.dialogues.get(&id).is_some_and(|d| d.deleted_at.is_none())
    }

    /// What was said last in a dialogue, or first in the newest one.
    pub(super) fn said_last(&self, id: Option<DialogueId>) -> Option<&str> {
        let d = match id {
            Some(id) => self.dialogues.get(&id),
            None => self.dialogues.values().filter(|d| d.is_listed()).max_by_key(|d| d.updated_at),
        }?;
        let mut said = d.view.turns.iter().filter(|t| t.role == TurnRole::User && t.status != TurnStatus::Superseded);
        let turn = if id.is_some() { said.next_back() } else { said.next() };
        turn.map(|t| t.content.as_str())
    }

    pub(super) fn deleted_dialogues(&self) -> Vec<TrashedDialogue> {
        let mut all: Vec<TrashedDialogue> = self
            .dialogues
            .values()
            .filter_map(|d| {
                d.deleted_at.map(|deleted_at| TrashedDialogue {
                    dialogue: d.summary(),
                    deleted_at,
                })
            })
            .collect();
        all.sort_by_key(|t| std::cmp::Reverse(t.deleted_at));
        all
    }

    pub(super) fn list_dialogues(&self, q: &DialogueQuery) -> Page<DialogueSummary> {
        let want = q.text.as_deref().map(text::terms).unwrap_or_default();
        let mut hits: Vec<&FakeDialogue> = self
            .dialogues
            .values()
            .filter(|d| d.is_listed() && (q.include_archived || !d.archived))
            .filter(|d| {
                if want.is_empty() {
                    return true;
                }
                let mut hay = d.view.title.clone();
                for t in &d.view.turns {
                    hay.push(' ');
                    hay.push_str(&t.content);
                }
                let hay = text::casefold(&hay);
                want.iter().all(|w| hay.contains(w.as_str()))
            })
            .collect();
        hits.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.view.id.cmp(&a.view.id))
        });
        let total = u64::try_from(hits.len()).unwrap_or(u64::MAX);
        let limit = if q.limit == 0 {
            DEFAULT_DIALOGUES
        } else {
            q.limit
        };
        let items = hits
            .into_iter()
            .skip(usize::try_from(q.offset).unwrap_or(usize::MAX))
            .take(usize::try_from(limit).unwrap_or(usize::MAX))
            .map(FakeDialogue::summary)
            .collect();
        Page {
            items,
            total,
            offset: q.offset,
        }
    }

    /// What the user stated becomes points in their own words, the AI's first statement one that it words, and what it
    /// asked open questions.
    pub(super) fn harvest(&self, id: DialogueId) -> Result<HarvestResult, CoreError> {
        let view = self.dialogue_view(id)?;
        let live = || {
            view.turns
                .iter()
                .filter(|t| t.status != TurnStatus::Superseded && !t.content.trim().is_empty())
        };
        let sentence = |t: &Turn, wanted: fn(&str) -> bool| {
            text::sentences(&t.content)
                .into_iter()
                .filter_map(|(s, e)| t.content.get(s..e).map(str::to_owned))
                .find(|s| wanted(s))
        };
        let own = live().filter(|t| t.role == TurnRole::User && !t.content.trim().ends_with('?'));
        let mut insights: Vec<InsightCandidate> = own
            .take(5)
            .map(|t| {
                let words = t.content.trim().to_owned();
                InsightCandidate {
                    statement: super::enrich::rephrase(&words, cb_types::RefineStyle::Concise),
                    kind: InsightKind::Claim,
                    turns: vec![t.n],
                    user_words: Some(words),
                }
            })
            .collect();
        let replies = || live().filter(|t| t.role == TurnRole::Assistant);
        let by_the_ai = |statement: String, kind, t: &Turn| InsightCandidate {
            statement,
            kind,
            turns: vec![t.n],
            user_words: None,
        };
        let worded = replies().find_map(|t| sentence(t, |s| !s.ends_with('?')).map(|s| (s, t)));
        insights.extend(worded.map(|(s, t)| by_the_ai(s, InsightKind::Distinction, t)));
        let mut open: Vec<(String, &Turn)> = Vec::new();
        for (q, t) in replies().filter_map(|t| sentence(t, |s| s.ends_with('?')).map(|q| (q, t))) {
            if open.len() < 2 && open.iter().all(|(o, _)| *o != q) {
                open.push((q, t));
            }
        }
        let open_questions = open.iter().map(|(q, _)| q.clone()).collect();
        insights.extend(open.into_iter().map(|(q, t)| by_the_ai(q, InsightKind::Question, t)));
        let notes = self.entries.values().filter(|e| !e.trashed);
        let of_this = notes.filter(|e| matches!(e.detail.origin, EntryOrigin::Dialogue { dialogue, .. } if dialogue == id));
        let kept: Vec<String> = of_this.flat_map(|e| &e.detail.originals).map(|o| o.text.clone()).collect();
        insights.retain(|p| !p.is_among(&kept));
        Ok(HarvestResult {
            insights,
            thesis_suggestion: None,
            open_questions,
            strongest_unanswered_objection: None,
        })
    }

    pub(super) fn save_insights(
        &mut self,
        id: DialogueId,
        picks: Vec<InsightCandidate>,
        fx: &mut Fx,
    ) -> Result<Vec<EntryId>, CoreError> {
        let d = self
            .dialogues
            .get(&id)
            .ok_or_else(|| not_found("dialogue"))?;
        let seed = match d.view.seed {
            Seed::Entry(e) => self.entries.get(&e).map(|_| e),
            _ => None,
        };
        let turn_ids = |ns: &[u32]| -> Vec<TurnId> {
            d.view
                .turns
                .iter()
                .filter(|t| ns.contains(&t.n))
                .map(|t| t.id)
                .collect()
        };
        let resolved: Vec<(InsightCandidate, Vec<TurnId>)> = picks
            .into_iter()
            .filter(|p| {
                !p.statement.trim().is_empty()
                    || p.user_words
                        .as_deref()
                        .is_some_and(|w| !w.trim().is_empty())
            })
            .map(|p| {
                let turns = turn_ids(&p.turns);
                (p, turns)
            })
            .collect();
        let model = self.settings.models.primary.name.clone();
        let mut out = Vec::new();
        for (pick, turns) in resolved {
            let entry = EntryId::new();
            let now = Timestamp::now();
            let author = pick.author_with(&model);
            let original = pick
                .user_words
                .clone()
                .filter(|w| !w.trim().is_empty())
                .unwrap_or_else(|| pick.statement.clone());
            let title = text::title_from(&original);
            let base = text::base_key(None, None, None, None, &title);
            let cite_key = self.unique_key(&base);
            let mut refinements = Vec::new();
            if pick.statement.trim() != original.trim() && !pick.statement.trim().is_empty() {
                refinements.push(Refinement {
                    id: RefinementId::new(),
                    entry,
                    original_version: 1,
                    kind: RefinementKind::Distilled,
                    text: pick.statement.clone(),
                    provenance: Some(ModelProvenance {
                        model: model.clone(),
                        digest: None,
                        prompt_id: "harvest".to_owned(),
                        prompt_version: 2,
                    }),
                    faith: None,
                    status: RefinementStatus::Ok,
                    created_at: now,
                });
            }
            let related: Vec<RelatedEntry> = seed
                .and_then(|s| self.entries.get(&s))
                .map(|s| RelatedEntry {
                    id: s.detail.summary.id,
                    title: s.detail.summary.title.clone(),
                    excerpt: s.detail.summary.display_text.chars().take(120).collect(),
                    score: 1.0,
                    kind: LinkKind::DerivedFrom,
                })
                .into_iter()
                .collect();
            let summary = EntrySummary {
                id: entry,
                kind: pick.kind.entry_kind(),
                title,
                display_text: original.clone(),
                showing_refinement: false,
                tags: vec![TagView {
                    name: "dialogue".to_owned(),
                    provenance: cb_types::Provenance::Heuristic,
                }],
                created_at: now,
                updated_at: now,
                status: EntryStatus::Ready,
                pinned: false,
                archived: false,
                private: false,
                placed_in_docs: 0,
                saved_resources: 0,
                resources: 0,
                attribution: None,
                flagged: false,
                starred: false,
                insight_kind: Some(pick.kind),
                author: None,
                last_seen_at: None,
                cite_key: cite_key.clone(),
                in_inbox: false,
            };
            let links = related.iter().map(|r| (r.id, r.kind)).collect();
            let detail = EntryDetail {
                summary: summary.clone(),
                originals: vec![OriginalText {
                    version: 1,
                    text: original,
                    author,
                    created_at: now,
                }],
                refinements,
                analysis: None,
                resources: Vec::new(),
                attribution: None,
                related,
                stages: Vec::new(),
                origin: EntryOrigin::Dialogue {
                    dialogue: id,
                    turns,
                },
                user_source: None,
                source: StatedSource::default(),
                placements: Vec::new(),
                headline: HeadlinePref::Auto,
                near_duplicates: Vec::new(),
                sent_to_internet: Vec::new(),
            };
            self.keys
                .insert(text::casefold(&cite_key), KeyOwner::Entry(entry));
            let seq = self.next_seq;
            self.next_seq += 1;
            self.entries.insert(
                entry,
                FakeEntry {
                    detail,
                    seq,
                    trashed: false,
                    links,
                    blocked_tags: Default::default(),
                    work: None,
                    locator: None,
                },
            );
            fx.emit(CoreEvent::EntryCreated(summary));
            out.push(entry);
        }
        Ok(out)
    }
}

impl FakeDialogue {
    /// Whether the author has said anything.
    fn spoken(&self) -> bool {
        self.last_said().is_some()
    }

    fn last_said(&self) -> Option<String> {
        let said = |t: &&Turn| {
            t.role == TurnRole::User
                && t.status != TurnStatus::Superseded
                && !t.content.trim().is_empty()
        };
        self.view.turns.iter().rfind(said).map(|t| t.content.clone())
    }

    fn nothing_to_go_on(&self) -> bool {
        !self.spoken() && self.view.seed_text.is_empty()
    }

    /// In the lists and in search: not in the trash, and more than a mode's first words or a question from a lesson.
    pub(super) fn is_listed(&self) -> bool {
        let opened_only = self.nothing_to_go_on() || (matches!(self.view.seed, Seed::Lesson(_)) && !self.spoken());
        self.deleted_at.is_none() && (self.view.turns.is_empty() || !opened_only)
    }

    pub(super) fn began_at(&self) -> Timestamp {
        self.view.turns.first().map_or(self.updated_at, |t| t.created_at)
    }

    /// Whether "What am I missing?" has an answer to go by, with `body` said along with it.
    fn can_miss_something(&self, body: &str) -> bool {
        let Seed::Lesson(seed) = &self.view.seed else { return false };
        let question = if body.trim().is_empty() {
            cb_text::lessons::current_question(seed, &self.view.turns)
        } else {
            cb_text::lessons::last_question(seed, &self.view.turns)
        };
        question.is_some_and(|q| !q.covers.is_empty())
    }

    fn switch_mode(&mut self, mode: DialogueMode) {
        self.view.mode = mode;
        let st = &self.view.state;
        let mut next = mode_state(mode, st.challenge, st.use_book);
        next.turn = st.turn;
        self.view.state = next;
    }

    fn summary(&self) -> DialogueSummary {
        let live = |t: &&Turn| t.status != TurnStatus::Superseded;
        DialogueSummary {
            id: self.view.id,
            mode: self.view.mode,
            title: self.view.title.clone(),
            turns: u32::try_from(self.view.turns.iter().filter(live).count()).unwrap_or(u32::MAX),
            updated_at: self.updated_at,
        }
    }
}

fn renamed(d: &FakeDialogue) -> CoreEvent {
    CoreEvent::Dialogue(DialogueEvent::Renamed {
        dialogue: d.view.id,
        title: d.view.title.clone(),
    })
}

fn schedule_tick(id: DialogueId, generation: u64, tick: Duration, waits: bool, fx: &mut Fx) {
    fx.later(if waits { WAITS } else { tick }, move |inner| {
        inner.with(|st, fx| st.stream_tick(id, generation, tick, fx));
    });
}

fn finish_turn(
    d: &mut FakeDialogue,
    turn: TurnId,
    status: TurnStatus,
    metrics: Option<cb_types::GenMetrics>,
    fx: &mut Fx,
) {
    let id = d.view.id;
    if let Some(t) = d.view.turns.iter_mut().find(|t| t.id == turn) {
        t.status = status;
        t.metrics.clone_from(&metrics);
    }
    one_reply(d, turn, status == TurnStatus::Complete);
    d.updated_at = Timestamp::now();
    fx.emit(CoreEvent::Dialogue(DialogueEvent::TurnFinished {
        dialogue: id,
        turn,
        status,
        metrics,
    }));
    fx.emit(CoreEvent::Dialogue(DialogueEvent::StateChanged {
        dialogue: id,
        state: d.view.state.clone(),
    }));
}

/// The mode's phases and moves.
pub(super) fn mode_state(
    mode: DialogueMode,
    challenge: Challenge,
    use_book: bool,
) -> ModeStateView {
    let phases: &[&str] = match mode {
        DialogueMode::Socratic => &["Elicit", "Examine", "Test", "Reconstruct"],
        DialogueMode::Steelman => &["Restate", "Strengthen", "Test"],
        DialogueMode::Dialectic => &["Thesis", "Antithesis", "Synthesis"],
        DialogueMode::FiveWhys => &["Why 1", "Why 2", "Why 3", "Why 4", "Why 5"],
        DialogueMode::PreMortem => &["Imagine failure", "Causes", "Safeguards"],
        DialogueMode::Toulmin => &[
            "Claim",
            "Grounds",
            "Warrant",
            "Backing",
            "Qualifier",
            "Rebuttal",
        ],
        DialogueMode::Quaestio => &[
            "Question",
            "Objections",
            "Sed contra",
            "Response",
            "Replies",
        ],
        _ => &[],
    };
    let phases: Vec<String> = phases.iter().map(|p| (*p).to_owned()).collect();
    ModeStateView {
        phase: phases.first().cloned(),
        phases,
        phase_ix: 0,
        moves: vec![
            ("define".to_owned(), "Ask for a definition".to_owned()),
            ("example".to_owned(), "Ask for an example".to_owned()),
            ("objection".to_owned(), "Raise an objection".to_owned()),
        ],
        card: Vec::new(),
        moves_used: Vec::new(),
        turn: 0,
        challenge,
        use_book,
    }
}

/// The scripted reply: shaped by the mode, the challenge level and the user's words.
fn reply_text(
    mode: DialogueMode,
    challenge: Challenge,
    prompt: Option<&str>,
    n: usize,
    seed: &str,
    o: &TurnOptions,
) -> String {
    let source = prompt.unwrap_or(seed);
    let topic = text::content_terms(source)
        .into_iter()
        .next()
        .unwrap_or_else(|| "this".to_owned());
    let opener = match mode {
        DialogueMode::Socratic => format!(
            "What exactly do you mean by \"{topic}\"? Give me one case where it holds and one where it fails."
        ),
        DialogueMode::DevilsAdvocate => {
            format!("Let me argue the other side: \"{topic}\" may matter far less than you think.")
        }
        DialogueMode::Steelman => format!(
            "The strongest version of the view on \"{topic}\" would say it is necessary, not just useful."
        ),
        DialogueMode::FiveWhys => format!("Why does \"{topic}\" matter to you here?"),
        DialogueMode::Feynman => format!(
            "Explain \"{topic}\" as if to a curious twelve-year-old. Where does the explanation get hard?"
        ),
        DialogueMode::EssayCritic => {
            "The thesis is clear, but the second paragraph asserts more than it shows.".to_owned()
        }
        _ => format!("Let's think about \"{topic}\" together. What made you start here?"),
    };
    let follow = match challenge {
        Challenge::Gentle => "Take your time; there is no wrong place to begin.",
        Challenge::Firm => "Be specific: which claim would you defend if pressed?",
        Challenge::Relentless => "And what would convince you that you are wrong?",
    };
    let mut reply = format!("{opener} {follow}");
    if n > 0 {
        reply.push_str(" Earlier you put it differently; is this the same claim, or a new one?");
    }
    match o.length {
        cb_types::LengthHint::Shorter => {
            reply = opener;
        }
        cb_types::LengthHint::Longer => {
            reply.push_str(" Consider also how the idea would look from the side of someone who has to act on it tomorrow.");
        }
        cb_types::LengthHint::Normal => {}
    }
    if let Some(steer) = o.steer.as_deref().filter(|s| !s.trim().is_empty()) {
        reply.push_str(&format!(" (Steering toward: {}.)", steer.trim()));
    }
    reply
}

fn continuation(mode: DialogueMode) -> &'static str {
    match mode {
        DialogueMode::Socratic => {
            "To put the question another way: what would have to be true for your answer to fail?"
        }
        _ => "One more thought: the best test of an idea is the case it was not built for.",
    }
}

/// Critique of a passage: a comment on the first sentence (the focus, or clarity) and on any long or hedged sentence.
/// Refused (nothing computed) when `base_offset` + the passage length does not fit a `usize`.
pub(super) fn critique(
    passage: &str,
    base_offset: usize,
    focus: Option<CritiqueIssue>,
) -> Result<Vec<CritiqueComment>, CoreError> {
    if base_offset.checked_add(passage.len()).is_none() {
        return Err(refused(
            "Not checked",
            "The passage offset is out of range.",
        ));
    }
    /// What a critical reader could ask about any claim.
    const ASKS: [(CritiqueIssue, &str); 3] = [
        (
            CritiqueIssue::Premise,
            "This needs something that is not said. What would somebody have to believe already to accept it?",
        ),
        (
            CritiqueIssue::Counterexample,
            "Is there no case in which it is the other way round? One would be enough.",
        ),
        (
            CritiqueIssue::Inference,
            "Why does this follow from the sentence before it? The step could be denied by somebody who grants that one.",
        ),
    ];
    let mut out = Vec::new();
    let claims = text::sentences(passage).into_iter().filter_map(|(s, e)| {
        // Below a heading, not with it.
        let s = passage.get(s..e)?.rfind('\n').map_or(s, |at| s + at + 1);
        let quote = passage.get(s..e)?;
        (text::word_count(quote) >= 4 && !quote.starts_with('>')).then_some((s, e, quote))
    });
    for ((issue, comment), (s, e, quote)) in ASKS.into_iter().zip(claims) {
        if focus.is_some_and(|f| f != issue) {
            continue;
        }
        // Cannot overflow (checked above: s <= e <= passage.len()); skipped rather than wrapped if it ever did.
        let (Some(start), Some(end)) = (base_offset.checked_add(s), base_offset.checked_add(e))
        else {
            continue;
        };
        out.push(CritiqueComment {
            range: (start, end),
            quote: quote.to_owned(),
            issue,
            comment: comment.to_owned(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn critique_ranges_are_offset_and_on_boundaries() {
        let passage = "Écrire, c'est penser deux fois. This is really quite a very hedged sentence. Short.";
        let comments = critique(passage, 100, None).expect("critique");
        assert!(comments.len() >= 2);
        for c in &comments {
            let (s, e) = (c.range.0 - 100, c.range.1 - 100);
            assert_eq!(&passage[s..e], c.quote);
        }
        assert_eq!(comments[0].issue, CritiqueIssue::Premise);
        let focused = critique(passage, 0, Some(CritiqueIssue::Counterexample)).expect("critique");
        assert!(focused.iter().all(|c| c.issue == CritiqueIssue::Counterexample));
        assert!(critique("", 0, None).expect("critique").is_empty());
    }

    #[test]
    fn critique_refuses_an_offset_that_would_overflow() {
        let e = critique("One sentence here. Another one.", usize::MAX - 3, None)
            .expect_err("an overflowing offset is refused");
        assert_eq!(e.title, "Not checked");
        let fits = critique("This fits just so.", usize::MAX - 18, None).expect("the range still fits");
        assert_eq!(fits[0].range, (usize::MAX - 18, usize::MAX));
    }

    #[test]
    fn mode_state_has_phases() {
        let st = mode_state(DialogueMode::Socratic, Challenge::Firm, true);
        assert_eq!(st.phase.as_deref(), Some("Elicit"));
        assert_eq!(st.phases.len(), 4);
        assert!(
            mode_state(DialogueMode::Open, Challenge::Gentle, false)
                .phase
                .is_none()
        );
    }
}
