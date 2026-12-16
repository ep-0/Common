//! Dialogues: scripted replies streamed word by word at the script's `tokens_per_s` (TurnStarted, Delta...,
//! TurnFinished, StateChanged). While a reply streams, send, regenerate, edit-and-resend and continue fail with
//! `CoreError::busy()`; `stop_turn` cancels it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cb_types::{
    Challenge, CoreEvent, CritiqueComment, CritiqueIssue, DialogueControl, DialogueEvent,
    DialogueId, DialogueMode, DialogueQuery, DialogueSummary, DialogueView, EntryDetail, EntryId,
    EntryOrigin, EntryStatus, EntrySummary, GenMetrics, HarvestResult, HeadlinePref,
    InsightCandidate, InsightKind, LinkKind, ModeStateView, ModelProvenance, OriginalText, Page,
    Refinement, RefinementId, RefinementKind, RefinementStatus, RelatedEntry, Seed, StartDialogue,
    TagView, Timestamp, Turn, TurnId, TurnOptions, TurnRole, TurnStatus,
};

use super::state::{FakeDialogue, FakeEntry, Fx, KeyOwner, State, Streaming, not_found, refused};
use super::text;
use crate::CoreError;

/// Default page size of `list_dialogues` when the caller passes 0.
const DEFAULT_DIALOGUES: u32 = 50;

/// Fastest and slowest delta cadence.
const MIN_TICK: Duration = Duration::from_millis(10);
const MAX_TICK: Duration = Duration::from_secs(2);

impl State {
    fn dialogue_mut(&mut self, id: DialogueId) -> Result<&mut FakeDialogue, CoreError> {
        self.dialogues
            .get_mut(&id)
            .ok_or_else(|| not_found("dialogue"))
    }

    pub(super) fn dialogue_view(&self, id: DialogueId) -> Result<DialogueView, CoreError> {
        self.dialogues
            .get(&id)
            .map(|d| d.view.clone())
            .ok_or_else(|| not_found("dialogue"))
    }

    pub(super) fn dialogue_active(&self) -> bool {
        self.dialogues.values().any(|d| d.streaming.is_some())
    }

    fn model_for(&self, o: &TurnOptions) -> String {
        match (&self.settings.models.deep, o.deep_model) {
            (Some(deep), true) => deep.name.clone(),
            _ if self.settings.models.dialogue_on_fast => self.settings.models.fast.name.clone(),
            _ => self.settings.models.primary.name.clone(),
        }
    }

    pub(super) fn start_dialogue(
        &mut self,
        s: StartDialogue,
        fx: &mut Fx,
    ) -> Result<DialogueView, CoreError> {
        let preview = match &s.seed {
            Seed::None => String::new(),
            Seed::Entry(e) => self.entry(*e)?.detail.summary.display_text.clone(),
            Seed::Selection { text, .. } | Seed::Text(text) => text.clone(),
        };
        let seed_preview: String = preview
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(160)
            .collect();
        let title = s
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if seed_preview.is_empty() {
                    "New dialogue".to_owned()
                } else {
                    text::title_from(&seed_preview)
                }
            });
        let id = DialogueId::new();
        let view = DialogueView {
            id,
            mode: s.mode,
            title,
            seed: s.seed,
            seed_preview,
            turns: Vec::new(),
            state: mode_state(s.mode, s.challenge, s.use_book),
            context: cb_types::ContextReport {
                num_ctx: self.settings.models.primary.num_ctx,
                ..Default::default()
            },
        };
        self.dialogues.insert(
            id,
            FakeDialogue {
                view,
                archived: false,
                updated_at: Timestamp::now(),
                streaming: None,
            },
        );
        let options = TurnOptions {
            think_deeper: s.think_deeper,
            ..TurnOptions::default()
        };
        match s.first_message.filter(|m| !m.trim().is_empty()) {
            Some(first) => {
                self.send_turn(id, first, &options, fx)?;
            }
            None => {
                self.begin_reply(id, None, &options, fx)?;
            }
        }
        self.dialogue_view(id)
    }

    fn check_idle(&self, id: DialogueId) -> Result<(), CoreError> {
        let d = self
            .dialogues
            .get(&id)
            .ok_or_else(|| not_found("dialogue"))?;
        if d.streaming.is_some() {
            return Err(CoreError::busy());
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
        if body.trim().is_empty() {
            return Err(refused("Not sent", "The message is empty."));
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
        let last = d
            .view
            .turns
            .iter_mut()
            .rev()
            .find(|t| t.role == TurnRole::Assistant && t.status != TurnStatus::Superseded)
            .ok_or_else(|| refused("Nothing to regenerate", "There is no reply yet."))?;
        last.status = TurnStatus::Superseded;
        let prompt = d
            .view
            .turns
            .iter()
            .rev()
            .find(|t| t.role == TurnRole::User && t.status != TurnStatus::Superseded)
            .map(|t| t.content.clone());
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
            .position(|t| t.id == turn && t.role == TurnRole::User)
            .ok_or_else(|| not_found("message"))?;
        for t in &mut d.view.turns[pos..] {
            t.status = TurnStatus::Superseded;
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
        let turn = last.id;
        let model = last.model.clone().unwrap_or_default();
        let more = format!(" {}", continuation(mode));
        let generation = self.generation();
        self.stream(id, turn, generation, &more, None, tps, &model, fx)?;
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
            &d.view.seed_preview,
            o,
        );
        let thinking = (o.think_deeper || d.view.mode == DialogueMode::Crux)
            .then(|| "Weighing what the claim depends on before answering.".to_owned());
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
        self.stream(id, turn, generation, &reply, thinking, tps, &model, fx)?;
        Ok(turn)
    }

    fn stream(
        &mut self,
        id: DialogueId,
        turn: TurnId,
        generation: u64,
        body: &str,
        thinking: Option<String>,
        tps: f32,
        model: &str,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let words: Vec<&str> = body.split_inclusive(' ').collect();
        let per_tick = if tps.is_finite() && tps > 0.0 {
            // ceil(tps / 30) words per delta (about 30 deltas a second at most).
            let n = (tps / 30.0).ceil();
            if (1.0..1_000.0).contains(&n) {
                n as usize
            } else {
                1
            }
        } else {
            words.len().max(1)
        };
        let chunks: VecDeque<String> = words.chunks(per_tick.max(1)).map(|c| c.concat()).collect();
        let tick = if tps.is_finite() && tps > 0.0 {
            Duration::try_from_secs_f32(per_tick as f32 / tps)
                .map_or(MAX_TICK, |d| d.clamp(MIN_TICK, MAX_TICK))
        } else {
            MIN_TICK
        };
        let d = self.dialogue_mut(id)?;
        d.streaming = Some(Streaming {
            turn,
            generation,
            chunks,
            thinking,
            started: Instant::now(),
            tokens: 0,
        });
        d.updated_at = Timestamp::now();
        fx.emit(CoreEvent::Dialogue(DialogueEvent::TurnStarted {
            dialogue: id,
            turn,
            model: model.to_owned(),
        }));
        schedule_tick(id, generation, tick, fx);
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
        if let Some(chunk) = s.chunks.pop_front() {
            s.tokens += text::word_count(&chunk);
            let thinking = s.thinking.take().unwrap_or_default();
            if let Some(t) = d.view.turns.iter_mut().find(|t| t.id == turn) {
                t.content.push_str(&chunk);
                if !thinking.is_empty() {
                    t.thinking = Some(thinking.clone());
                }
            }
            fx.emit(CoreEvent::Dialogue(DialogueEvent::Delta {
                dialogue: id,
                turn,
                content: chunk,
                thinking,
            }));
            schedule_tick(id, generation, tick, fx);
            return;
        }
        let elapsed = u32::try_from(s.started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let tokens = s.tokens;
        d.streaming = None;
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
            finish_turn(d, s.turn, TurnStatus::Cancelled, None, fx);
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
            DialogueControl::SwitchMode(mode) => {
                if d.streaming.is_some() {
                    return Err(CoreError::busy());
                }
                d.view.mode = mode;
                let st = &d.view.state;
                let mut next = mode_state(mode, st.challenge, st.use_book);
                next.turn = st.turn;
                d.view.state = next;
            }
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
                d.updated_at = Timestamp::now();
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

    pub(super) fn list_dialogues(&self, q: &DialogueQuery) -> Page<DialogueSummary> {
        let want = q.text.as_deref().map(text::terms).unwrap_or_default();
        let mut hits: Vec<&FakeDialogue> = self
            .dialogues
            .values()
            .filter(|d| q.include_archived || !d.archived)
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
            .map(|d| DialogueSummary {
                id: d.view.id,
                mode: d.view.mode,
                title: d.view.title.clone(),
                turns: u32::try_from(
                    d.view
                        .turns
                        .iter()
                        .filter(|t| t.status != TurnStatus::Superseded)
                        .count(),
                )
                .unwrap_or(u32::MAX),
                updated_at: d.updated_at,
            })
            .collect();
        Page {
            items,
            total,
            offset: q.offset,
        }
    }

    /// User turns become insights in the user's own words; questions the assistant asked become open questions.
    pub(super) fn harvest(&self, id: DialogueId) -> Result<HarvestResult, CoreError> {
        let d = self
            .dialogues
            .get(&id)
            .ok_or_else(|| not_found("dialogue"))?;
        let live = || {
            d.view
                .turns
                .iter()
                .filter(|t| t.status != TurnStatus::Superseded && !t.content.trim().is_empty())
        };
        let mut insights: Vec<InsightCandidate> = live()
            .filter(|t| t.role == TurnRole::User)
            .map(|t| {
                let words = t.content.trim().to_owned();
                let kind = if words.ends_with('?') {
                    InsightKind::Question
                } else {
                    InsightKind::Claim
                };
                InsightCandidate {
                    statement: super::enrich::rephrase(&words, cb_types::RefineStyle::Concise),
                    kind,
                    turns: vec![t.n],
                    user_words: Some(words),
                }
            })
            .collect();
        if let Some(t) = live().find(|t| t.role == TurnRole::Assistant) {
            let first = text::sentences(&t.content)
                .first()
                .and_then(|&(s, e)| t.content.get(s..e))
                .unwrap_or("")
                .to_owned();
            if !first.is_empty() {
                insights.push(InsightCandidate {
                    statement: first,
                    kind: InsightKind::Objection,
                    turns: vec![t.n],
                    user_words: None,
                });
            }
        }
        let open_questions: Vec<String> = live()
            .filter(|t| t.role == TurnRole::Assistant)
            .flat_map(|t| {
                text::sentences(&t.content)
                    .into_iter()
                    .filter_map(|(s, e)| t.content.get(s..e).map(str::to_owned))
                    .filter(|q| q.ends_with('?'))
                    .collect::<Vec<_>>()
            })
            .take(3)
            .collect();
        let thesis_suggestion = live()
            .find(|t| t.role == TurnRole::User)
            .map(|t| text::title_from(&t.content));
        Ok(HarvestResult {
            insights,
            thesis_suggestion,
            strongest_unanswered_objection: open_questions.first().cloned(),
            open_questions,
        })
    }

    /// Insight entries: created reviewed (not in the Inbox), with a Distilled refinement when the statement differs
    /// from the user's words, and a `derived_from` link to the dialogue's seed entry.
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
                        prompt_version: 1,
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

fn schedule_tick(id: DialogueId, generation: u64, tick: Duration, fx: &mut Fx) {
    fx.later(tick, move |inner| {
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
    let mut out = Vec::new();
    for (i, (s, e)) in text::sentences(passage).into_iter().enumerate() {
        let Some(quote) = passage.get(s..e) else {
            continue;
        };
        let words = text::word_count(quote);
        let lower = text::casefold(quote);
        let (issue, comment, suggestion) = if i == 0 {
            (
                focus.unwrap_or(CritiqueIssue::Clarity),
                "This opening sentence carries the argument; make its claim explicit.".to_owned(),
                "State the claim in one plain sentence, then qualify it.".to_owned(),
            )
        } else if words > 30 {
            (
                CritiqueIssue::Concision,
                format!("This sentence runs to {words} words."),
                "Split it at the main turn of thought.".to_owned(),
            )
        } else if ["very", "really", "perhaps", "somewhat"]
            .iter()
            .any(|w| text::terms(&lower).iter().any(|t| t == w))
        {
            (
                CritiqueIssue::Style,
                "A hedge or intensifier weakens this sentence.".to_owned(),
                "Cut the qualifier or say what it qualifies.".to_owned(),
            )
        } else {
            continue;
        };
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
            comment,
            suggestion,
        });
        if out.len() >= 5 {
            break;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn critique_ranges_are_offset_and_on_boundaries() {
        let passage = "Écrire, c'est penser. This is really quite a very hedged sentence. Short.";
        let comments = critique(passage, 100, None).expect("critique");
        assert!(comments.len() >= 2);
        for c in &comments {
            let (s, e) = (c.range.0 - 100, c.range.1 - 100);
            assert_eq!(&passage[s..e], c.quote);
        }
        assert_eq!(comments[0].issue, CritiqueIssue::Clarity);
        let focused = critique(passage, 0, Some(CritiqueIssue::Style)).expect("critique");
        assert!(focused.iter().all(|c| c.issue == CritiqueIssue::Style));
        assert!(critique("", 0, None).expect("critique").is_empty());
    }

    #[test]
    fn critique_refuses_an_offset_that_would_overflow() {
        let e = critique("One sentence here. Another one.", usize::MAX - 3, None)
            .expect_err("an overflowing offset is refused");
        assert_eq!(e.title, "Not checked");
        let fits = critique("Short.", usize::MAX - 6, None).expect("the range still fits");
        assert_eq!(fits[0].range, (usize::MAX - 6, usize::MAX));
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
