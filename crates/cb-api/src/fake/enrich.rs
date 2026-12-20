//! A scripted enrichment pipeline: each requested stage goes Pending -> Running -> Done (or Failed at the script's
//! `fail_rate`, or Skipped when it does not apply) on the scheduler thread, with the events cb-core would emit
//! (Stage, RefinementStreaming, RefinementReady, Related, Attribution, Resources, QueryLogged, EntryUpdated). A failed
//! stage raises a Notice with `NoticeAction::Retry(job)` that `retry(job)` re-runs.

use std::time::Duration;

use cb_types::{
    Analysis, AnnotatePolicy, AttributionStatus, AuthorBasis, CoreEvent, Domain, Entity,
    EntityKind, EntryId, EntryStatus, FaithMetrics, FaithReport, HeadlinePref, ModelProvenance,
    NoticeAction, NoticeLevel, QueryLogEntry, QueryTrigger, QuoteAttribution, QuoteParts, RankedResource,
    RefineStyle, Refinement, RefinementId, RefinementKind, RefinementStatus, RelatedEntry,
    Relation, Resource, ResourceId, ResourceKind, ScoreFeatures, SourceHit, SourceId, Stage,
    StageSet, StageState, StageView, SuggestionState, TagView, Timestamp, UserNotice,
    VerifierVerdict, WaitReason,
};

use super::entries::{recount, refresh_headline};
use super::state::{EnrichRun, FakeEntry, Fx, GatedRefine, MAX_JOBS, RetryJob, State, refused};
use super::text;
use crate::CoreError;

/// Time between stage transitions (a stage runs for one step).
const STAGE_STEP: Duration = Duration::from_millis(60);

impl State {
    /// Starts (or restarts) enrichment of `stages` for `id`. While enrichment is paused or Ollama is down the stages
    /// wait instead, and start when that changes.
    pub(super) fn start_enrichment(
        &mut self,
        id: EntryId,
        stages: StageSet,
        style: Option<RefineStyle>,
        fx: &mut Fx,
    ) {
        let mut stages = StageSet(stages.0 & StageSet::ALL.0);
        let mut style = style;
        // A run already in progress is replaced by one that also covers its unfinished stages.
        if let (Some(old), Some(e)) = (self.runs.get(&id), self.entries.get(&id)) {
            let unfinished: StageSet = old
                .stages
                .iter()
                .filter(|s| {
                    !e.detail
                        .stages
                        .iter()
                        .any(|v| v.stage == *s && is_terminal(&v.state))
                })
                .collect();
            stages = stages | unfinished;
            style = style.or(old.style);
        }
        let paused = self.held_back().filter(|why| *why == WaitReason::Paused || style.is_none());
        let up = self.host_up() && self.missing_model().is_none();
        let run = self.generation();
        let Some(e) = self.entries.get_mut(&id).filter(|e| !e.trashed) else {
            return;
        };
        if stages.is_empty() {
            return;
        }
        if paused.is_some() || !up {
            let reason = paused.unwrap_or(WaitReason::ModelUnavailable);
            for s in stages.iter() {
                set_stage(e, s, StageState::Waiting(reason.clone()), fx);
            }
            e.detail.summary.status = EntryStatus::Waiting;
            fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
            self.waiting_runs.retain(|(w, _)| *w != id);
            self.waiting_runs.push((id, stages));
            return;
        }
        for s in stages.iter() {
            set_stage(e, s, StageState::Pending, fx);
        }
        e.detail.summary.status = EntryStatus::Enriching;
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        self.runs.insert(id, EnrichRun { run, stages, style });
        let mut step = 1_u32;
        for stage in stages.iter() {
            fx.later(STAGE_STEP.saturating_mul(step), move |inner| {
                inner.with(|st, fx| st.stage_begin(id, run, stage, fx));
            });
            fx.later(STAGE_STEP.saturating_mul(step + 1), move |inner| {
                let fail_rate = inner.fail_rate;
                inner.with(|st, fx| st.stage_end(id, run, stage, fail_rate, fx));
            });
            step += 2;
        }
        fx.later(STAGE_STEP.saturating_mul(step), move |inner| {
            inner.with(|st, fx| st.enrich_finish(id, run, fx));
        });
    }

    fn run_current(&self, id: EntryId, run: u64) -> bool {
        self.runs.get(&id).is_some_and(|r| r.run == run)
    }

    fn stage_begin(&mut self, id: EntryId, run: u64, stage: Stage, fx: &mut Fx) {
        if !self.run_current(id, run) {
            return;
        }
        let style = self.refine_style(id);
        let Some(e) = self.entries.get_mut(&id) else {
            return;
        };
        set_stage(
            e,
            stage,
            StageState::Running {
                progress: Some(0.0),
                eta_s: Some(1),
            },
            fx,
        );
        if stage == Stage::Refine {
            // Stream the rewrite in three growing prefixes while the stage runs.
            let full = refinement_text(e, style);
            let words: Vec<String> = full.split_whitespace().map(str::to_owned).collect();
            for part in 1..=3_u32 {
                let take = words.len() * usize::try_from(part).unwrap_or(3) / 4;
                let so_far = words
                    .iter()
                    .take(take.max(1))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ");
                fx.later(STAGE_STEP.saturating_mul(part) / 4, move |inner| {
                    inner.with(|st, fx| {
                        if st.run_current(id, run) {
                            fx.emit(CoreEvent::RefinementStreaming {
                                entry: id,
                                text_so_far: so_far,
                            });
                        }
                    });
                });
            }
        }
    }

    fn refine_style(&self, id: EntryId) -> RefineStyle {
        self.runs
            .get(&id)
            .and_then(|r| r.style)
            .unwrap_or(self.settings.enrichment.default_style)
    }

    fn stage_end(&mut self, id: EntryId, run: u64, stage: Stage, fail_rate: f32, fx: &mut Fx) {
        if !self.run_current(id, run) {
            return;
        }
        let offline = self.settings.network.offline;
        let annotate_off = self.settings.enrichment.annotate == AnnotatePolicy::Off;
        let refined_when_ok = self.settings.enrichment.headline_refined_when_ok;
        let style = self.refine_style(id);
        let asked = self.runs.get(&id).is_some_and(|r| r.style.is_some());
        let fast_model = self.settings.models.fast.name.clone();
        let related = if stage == Stage::Link {
            self.related_for(id)
        } else {
            Vec::new()
        };
        let Some(e) = self.entries.get_mut(&id) else {
            return;
        };
        let network_stage = matches!(
            stage,
            Stage::Provenance | Stage::Retrieve | Stage::Rank | Stage::Annotate
        );
        let salt = ((stage as u64) << 32) ^ run;
        // §0.3, §8.1: private entries and Offline mode send nothing (Rank only orders what Retrieve found).
        let state = if offline && network_stage {
            StageState::Skipped("Offline".to_owned())
        } else if e.detail.summary.private && network_stage {
            StageState::Skipped("Private".to_owned())
        } else if stage == Stage::Annotate && annotate_off {
            StageState::Skipped("Annotation is off".to_owned())
        } else if stage == Stage::Provenance && !e.detail.summary.kind.is_verbatim() {
            StageState::Skipped("Not a quotation".to_owned())
        } else if stage == Stage::Refine && !asked && e.detail.headline == HeadlinePref::Original {
            StageState::Skipped("Shown as written".to_owned())
        } else if text::unit(text::seed_of(id.as_uuid(), salt)) < fail_rate {
            StageState::Failed {
                error: format!("{} failed (scripted failure)", stage_name(stage)),
                retryable: true,
            }
        } else {
            match stage {
                Stage::Capture | Stage::Embed | Stage::Verify => {}
                Stage::Link => apply_related(e, related, fx),
                Stage::Analyze => apply_analysis(e, &fast_model),
                Stage::Refine => apply_refinement(e, style, &fast_model, refined_when_ok, fx),
                Stage::Provenance => apply_attribution(e, fx),
                Stage::Retrieve => apply_resources(e, salt, fx),
                Stage::Rank => apply_rank(e, fx),
                Stage::Annotate => {
                    for r in &mut e.detail.resources {
                        if r.why.is_none() {
                            r.why = Some(format!("Background on \"{}\".", e.detail.summary.title));
                        }
                    }
                }
            }
            StageState::Done
        };
        let failed = matches!(state, StageState::Failed { .. });
        let title = e.detail.summary.title.clone();
        set_stage(e, stage, state, fx);
        if failed {
            let job = cb_types::JobId::new();
            self.jobs.push_back(RetryJob {
                job,
                entry: id,
                stages: StageSet::of(stage),
            });
            while self.jobs.len() > MAX_JOBS {
                self.jobs.pop_front();
            }
            fx.emit(CoreEvent::Notice(
                UserNotice::new(
                    NoticeLevel::Warning,
                    "A step didn't finish",
                    format!("{} didn't finish for \"{title}\".", stage_name(stage)),
                )
                .with_action(NoticeAction::Retry(job)),
            ));
        }
    }

    fn enrich_finish(&mut self, id: EntryId, run: u64, fx: &mut Fx) {
        if !self.run_current(id, run) {
            return;
        }
        let Some(EnrichRun { stages, .. }) = self.runs.remove(&id) else {
            return;
        };
        let Some(e) = self.entries.get_mut(&id) else {
            return;
        };
        let states: Vec<&StageState> = e
            .detail
            .stages
            .iter()
            .filter(|v| stages.contains(v.stage))
            .map(|v| &v.state)
            .collect();
        let failed = states
            .iter()
            .any(|s| matches!(s, StageState::Failed { .. }));
        let done = states.iter().any(|s| matches!(s, StageState::Done));
        e.detail.summary.status = match (failed, done) {
            (false, _) => EntryStatus::Ready,
            (true, true) => EntryStatus::Partial,
            (true, false) => EntryStatus::Failed,
        };
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
    }

    /// Stops a run: its pending and running stages become Skipped("Cancelled").
    pub(super) fn cancel_enrich(&mut self, id: EntryId, fx: &mut Fx) -> Result<(), CoreError> {
        self.entry(id)?;
        self.waiting_runs.retain(|(w, _)| *w != id);
        self.gated.retain(|g| g.entry != id);
        let run = self.runs.remove(&id);
        let e = self.entry_mut(id)?;
        let open: Vec<Stage> = e
            .detail
            .stages
            .iter()
            .filter(|v| {
                matches!(
                    v.state,
                    StageState::Pending | StageState::Running { .. } | StageState::Waiting(_)
                )
            })
            .map(|v| v.stage)
            .collect();
        if run.is_none() && open.is_empty() {
            return Ok(());
        }
        for stage in open {
            set_stage(e, stage, StageState::Skipped("Cancelled".to_owned()), fx);
        }
        let any_done = e.detail.stages.iter().any(|v| v.state == StageState::Done);
        e.detail.summary.status = if any_done {
            EntryStatus::Partial
        } else {
            EntryStatus::New
        };
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        Ok(())
    }

    /// `enrich(id, stages, force)`: without `force`, stages already done are not run again.
    pub(super) fn enrich(
        &mut self,
        id: EntryId,
        stages: StageSet,
        force: bool,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let e = self.entry(id)?;
        if e.trashed {
            return Err(refused("Not enriched", "That note is in the trash."));
        }
        let todo: StageSet = if force {
            stages
        } else {
            stages
                .iter()
                .filter(|s| {
                    !e.detail
                        .stages
                        .iter()
                        .any(|v| v.stage == *s && v.state == StageState::Done)
                })
                .collect()
        };
        self.start_enrichment(id, todo, None, fx);
        Ok(())
    }

    /// On-demand rewrite in `style` ("Try again" included). Quotes and excerpts are never rephrased.
    pub(super) fn refine(
        &mut self,
        id: EntryId,
        style: RefineStyle,
        fx: &mut Fx,
    ) -> Result<(), CoreError> {
        let e = self.entry(id)?;
        if e.detail.summary.kind.is_verbatim() {
            return Err(refused(
                "Not rephrased",
                "Quotations and excerpts are kept verbatim; they get a gloss instead.",
            ));
        }
        if e.trashed {
            return Err(refused("Not rephrased", "That note is in the trash."));
        }
        // §7.4: user-initiated model work while the lifecycle gate's question is open waits for its answer, unless
        // a remembered answer (`allow_evict_foreign`) already decides it.
        match (
            self.open_gate_model(),
            self.settings.models.allow_evict_foreign,
        ) {
            (None, _) | (Some(_), Some(true)) => {
                self.start_enrichment(id, StageSet::REFINE, Some(style), fx);
            }
            (Some(model), Some(false)) => self.refuse_foreign(id, &model, fx),
            (Some(model), None) => self.park_refine(id, style, model, fx),
        }
        // Asked for, so it is to be seen.
        self.set_headline(id, HeadlinePref::Auto, fx)
    }

    /// Marks the rewrite of `id` `Waiting(ForeignModel)` until the open gate question is answered.
    fn park_refine(&mut self, id: EntryId, style: RefineStyle, model: String, fx: &mut Fx) {
        let Some(e) = self.entries.get_mut(&id) else {
            return;
        };
        let reason = WaitReason::ForeignModel {
            model: model.clone(),
        };
        for s in StageSet::REFINE.iter() {
            set_stage(e, s, StageState::Waiting(reason.clone()), fx);
        }
        e.detail.summary.status = EntryStatus::Waiting;
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        self.gated.retain(|g| g.entry != id);
        self.gated.push(GatedRefine {
            entry: id,
            style,
            model,
        });
    }

    /// The gate's answer reached the rewrites waiting on it: they run (approved) or fail with a Retry (refused).
    /// One answer decides every waiting rewrite (§7.4: questions are coalesced).
    pub(super) fn release_gated(&mut self, approved: bool, fx: &mut Fx) {
        for g in std::mem::take(&mut self.gated) {
            // Only a rewrite still waiting continues (it may have been cancelled or trashed meanwhile).
            let still_waiting = self.entries.get(&g.entry).is_some_and(|e| {
                !e.trashed
                    && e.detail.stages.iter().any(|v| {
                        v.stage == Stage::Refine
                            && matches!(
                                v.state,
                                StageState::Waiting(WaitReason::ForeignModel { .. })
                            )
                    })
            });
            if !still_waiting {
                continue;
            }
            if approved {
                self.start_enrichment(g.entry, StageSet::REFINE, Some(g.style), fx);
            } else {
                self.refuse_foreign(g.entry, &g.model, fx);
            }
        }
    }

    /// The rewrite of `id` is not sent because another app's model would be displaced: Refine fails (retryable,
    /// with a Retry notice) and Verify is skipped.
    fn refuse_foreign(&mut self, id: EntryId, model: &str, fx: &mut Fx) {
        let Some(e) = self.entries.get_mut(&id) else {
            return;
        };
        let error = format!("Another app is using {model}, so this wasn't sent.");
        set_stage(
            e,
            Stage::Refine,
            StageState::Failed {
                error: error.clone(),
                retryable: true,
            },
            fx,
        );
        set_stage(
            e,
            Stage::Verify,
            StageState::Skipped("Not rewritten".to_owned()),
            fx,
        );
        let any_done = e.detail.stages.iter().any(|v| v.state == StageState::Done);
        e.detail.summary.status = if any_done {
            EntryStatus::Partial
        } else {
            EntryStatus::Failed
        };
        fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
        let title = e.detail.summary.title.clone();
        let job = cb_types::JobId::new();
        self.jobs.push_back(RetryJob {
            job,
            entry: id,
            stages: StageSet::REFINE,
        });
        while self.jobs.len() > MAX_JOBS {
            self.jobs.pop_front();
        }
        fx.emit(CoreEvent::Notice(
            UserNotice::new(
                NoticeLevel::Warning,
                "Not rewritten",
                format!("\"{title}\": {error}"),
            )
            .with_action(NoticeAction::Retry(job)),
        ));
    }

    /// `NoticeAction::Retry(job)`: re-runs the remembered stages.
    pub(super) fn retry_job(&mut self, job: cb_types::JobId, fx: &mut Fx) -> Result<(), CoreError> {
        let pos = self
            .jobs
            .iter()
            .position(|j| j.job == job)
            .ok_or_else(|| refused("Nothing to retry", "That job is no longer remembered."))?;
        let Some(RetryJob { entry, stages, .. }) = self.jobs.remove(pos) else {
            return Err(refused(
                "Nothing to retry",
                "That job is no longer remembered.",
            ));
        };
        self.entry(entry)?;
        self.start_enrichment(entry, stages, None, fx);
        Ok(())
    }

    /// Why notes are not worked on, if they are not.
    fn held_back(&self) -> Option<WaitReason> {
        let s = &self.settings.enrichment;
        if s.paused {
            Some(WaitReason::Paused)
        } else {
            (self.on_battery && s.pause_when_busy).then_some(WaitReason::OnBattery)
        }
    }

    /// Starts the runs that waited for Ollama or for enrichment to be resumed.
    pub(super) fn resume_waiting(&mut self, fx: &mut Fx) {
        if !self.host_up() || self.missing_model().is_some() || self.held_back().is_some() {
            return;
        }
        for (id, stages) in std::mem::take(&mut self.waiting_runs) {
            self.start_enrichment(id, stages, None, fx);
        }
    }

    /// Up to three live entries sharing tags or words with `id`.
    fn related_for(&self, id: EntryId) -> Vec<RelatedEntry> {
        let Some(me) = self.entries.get(&id) else {
            return Vec::new();
        };
        let my_terms = text::content_terms(&me.original());
        let mut out: Vec<RelatedEntry> = self
            .entries
            .values()
            .filter(|o| o.detail.summary.id != id && !o.trashed)
            .filter_map(|o| {
                let shared_tags = me
                    .detail
                    .summary
                    .tags
                    .iter()
                    .filter(|t| o.has_tag(&t.name))
                    .count();
                let theirs = text::content_terms(&o.original());
                let shared_terms = my_terms.iter().filter(|t| theirs.contains(t)).count();
                let weight = shared_tags * 2 + shared_terms;
                (weight > 0).then(|| RelatedEntry {
                    id: o.detail.summary.id,
                    title: o.detail.summary.title.clone(),
                    excerpt: o.detail.summary.display_text.chars().take(120).collect(),
                    score: (weight as f32 / 10.0).min(0.99),
                    kind: cb_types::LinkKind::Semantic,
                })
            })
            .collect();
        out.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.title.cmp(&b.title))
        });
        out.truncate(3);
        out
    }
}

/// Done, Skipped, Degraded or Failed: the stage will not change again in this run.
pub(super) fn is_terminal(state: &StageState) -> bool {
    matches!(
        state,
        StageState::Done
            | StageState::Skipped(_)
            | StageState::Degraded(_)
            | StageState::Failed { .. }
    )
}

/// Updates (or adds) the entry's view of `stage` and emits the Stage event.
fn set_stage(e: &mut FakeEntry, stage: Stage, state: StageState, fx: &mut Fx) {
    let id = e.detail.summary.id;
    let view = StageView {
        stage,
        state: state.clone(),
        updated_at: Timestamp::now(),
    };
    match e.detail.stages.iter_mut().find(|v| v.stage == stage) {
        Some(v) => *v = view,
        None => {
            e.detail.stages.push(view);
            e.detail.stages.sort_by_key(|v| v.stage);
        }
    }
    fx.emit(CoreEvent::Stage {
        entry: id,
        stage,
        state,
    });
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Capture => "Saving",
        Stage::Embed => "Embedding",
        Stage::Link => "Linking",
        Stage::Analyze => "Analysis",
        Stage::Refine => "Rewriting",
        Stage::Verify => "Checking the rewrite",
        Stage::Provenance => "Checking the attribution",
        Stage::Retrieve => "Finding sources",
        Stage::Rank => "Ranking sources",
        Stage::Annotate => "Annotating sources",
    }
}

fn apply_related(e: &mut FakeEntry, related: Vec<RelatedEntry>, fx: &mut Fx) {
    for r in &related {
        if !e.links.contains(&(r.id, r.kind)) {
            e.links.push((r.id, r.kind));
        }
    }
    e.detail.related.clone_from(&related);
    fx.emit(CoreEvent::Related {
        entry: e.detail.summary.id,
        related,
    });
}

fn apply_analysis(e: &mut FakeEntry, model: &str) {
    let original = e.original();
    let s = &e.detail.summary;
    let quote = s.kind.is_verbatim().then(|| {
        let trimmed = original.trim();
        let start = original.len() - original.trim_start().len();
        QuoteParts {
            text: trimmed.to_owned(),
            span: Some((start, start + trimmed.len())),
            author: s.author.clone(),
            work: e.work.clone(),
            locator: e.locator.clone(),
            author_basis: s.author.as_ref().map(|_| AuthorBasis::UserStated),
            author_hint: None,
        }
    });
    let mut entities: Vec<Entity> = Vec::new();
    if let Some(a) = &s.author {
        entities.push(Entity {
            name: a.clone(),
            kind: EntityKind::Person,
        });
    }
    if let Some(w) = &e.work {
        entities.push(Entity {
            name: w.clone(),
            kind: EntityKind::Work,
        });
    }
    let mut candidates = text::content_terms(&original);
    candidates.sort_by(|a, b| {
        b.chars()
            .count()
            .cmp(&a.chars().count())
            .then_with(|| a.cmp(b))
    });
    let mut new_tags: Vec<String> = Vec::new();
    for c in candidates {
        if s.tags.len() + new_tags.len() >= 3 || new_tags.len() >= 2 {
            break;
        }
        if !e.blocked_tags.contains(&c) && !e.has_tag(&c) {
            new_tags.push(c);
        }
    }
    let domains = if s.kind.is_verbatim() {
        vec![Domain::Philosophy]
    } else {
        vec![Domain::Personal]
    };
    let title = s.title.clone();
    let analysis = Analysis {
        original_version: e.original_version(),
        language: guess_language(&original).to_owned(),
        kind: s.kind,
        title: title.clone(),
        quote,
        entities,
        tags: new_tags.clone(),
        domains,
        keyword_queries: vec![title.clone()],
        semantic_query: title,
        degraded: false,
        provenance: provenance(model, "analyze"),
    };
    e.detail.analysis = Some(analysis);
    for name in new_tags {
        e.detail.summary.tags.push(TagView {
            name,
            provenance: cb_types::Provenance::Model,
        });
    }
}

fn apply_refinement(
    e: &mut FakeEntry,
    style: RefineStyle,
    model: &str,
    refined_when_ok: bool,
    fx: &mut Fx,
) {
    let verbatim = e.detail.summary.kind.is_verbatim();
    let text_out = refinement_text(e, style);
    let original_words = text::word_count(&e.original()).max(1);
    let ratio = text::word_count(&text_out) as f32 / original_words as f32;
    let refinement = Refinement {
        id: RefinementId::new(),
        entry: e.detail.summary.id,
        original_version: e.original_version(),
        kind: if verbatim {
            RefinementKind::Gloss
        } else {
            RefinementKind::Rephrase(style)
        },
        text: text_out,
        provenance: Some(provenance(
            model,
            if verbatim { "gloss" } else { "rephrase" },
        )),
        faith: Some(FaithReport {
            passed: true,
            hard_fail: false,
            violations: Vec::new(),
            metrics: FaithMetrics {
                word_ratio: ratio,
                retention: 0.92,
                novelty: 0.08,
                change_ratio: 0.2,
                cosine: Some(0.95),
            },
            verifier: Some(VerifierVerdict::Same),
        }),
        status: RefinementStatus::Ok,
        created_at: Timestamp::now(),
    };
    e.detail.refinements.push(refinement.clone());
    refresh_headline(e, refined_when_ok);
    fx.emit(CoreEvent::RefinementReady {
        entry: e.detail.summary.id,
        refinement,
    });
    fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
}

fn apply_attribution(e: &mut FakeEntry, fx: &mut Fx) {
    let author = e
        .detail
        .summary
        .author
        .clone()
        .filter(|a| !a.trim().is_empty());
    let status = if author.is_some() {
        AttributionStatus::Verified
    } else {
        AttributionStatus::NotFound
    };
    let attribution = QuoteAttribution {
        claimed_author: author.clone(),
        found_author: author.clone(),
        author_basis: author.as_ref().map(|_| AuthorBasis::WikiquoteVerified),
        work: e.work.clone(),
        status,
        similarity: if author.is_some() { 0.96 } else { 0.0 },
        evidence_url: author
            .as_ref()
            .map(|a| format!("https://en.wikiquote.org/wiki/{}", a.replace(' ', "_"))),
        citation_text: author.as_ref().map(|a| {
            e.work
                .as_ref()
                .map_or_else(|| a.clone(), |w| format!("{a}, {w}"))
        }),
        wikidata_qid: None,
        checked_at: Timestamp::now(),
    };
    e.detail.summary.attribution = Some(status);
    e.detail.attribution = Some(attribution.clone());
    let id = e.detail.summary.id;
    let query = author.unwrap_or_else(|| e.detail.summary.title.clone());
    log_query(e, SourceId::Wikiquote, query, 1, fx);
    fx.emit(CoreEvent::Attribution {
        entry: id,
        attribution,
    });
}

fn apply_resources(e: &mut FakeEntry, salt: u64, fx: &mut Fx) {
    let mut seeds: Vec<String> = e
        .detail
        .summary
        .tags
        .iter()
        .map(|t| t.name.clone())
        .collect();
    seeds.extend(text::content_terms(&e.original()));
    let found = fake_resources(
        &seeds,
        text::seed_of(e.detail.summary.id.as_uuid(), salt),
        e.detail.summary.kind.is_verbatim(),
    );
    let query = e.detail.summary.title.clone();
    for source in [SourceId::Wikipedia, SourceId::OpenAlex, SourceId::Sep] {
        let n = found
            .iter()
            .filter(|r| r.resource.hits.iter().any(|h| h.source == source))
            .count();
        if n > 0 {
            log_query(e, source, query.clone(), n, fx);
        }
    }
    for r in found {
        if !e
            .detail
            .resources
            .iter()
            .any(|x| x.resource.url == r.resource.url)
        {
            e.detail.resources.push(r);
        }
    }
    recount(e);
    fx.emit(CoreEvent::Resources {
        entry: e.detail.summary.id,
        resources: e.detail.resources.clone(),
        is_final: false,
    });
}

fn apply_rank(e: &mut FakeEntry, fx: &mut Fx) {
    e.detail
        .resources
        .sort_by(|a, b| b.score.total_cmp(&a.score));
    recount(e);
    fx.emit(CoreEvent::Resources {
        entry: e.detail.summary.id,
        resources: e.detail.resources.clone(),
        is_final: true,
    });
    fx.emit(CoreEvent::EntryUpdated(e.detail.summary.clone()));
}

fn log_query(e: &mut FakeEntry, source: SourceId, query: String, results: usize, fx: &mut Fx) {
    let rec = QueryLogEntry {
        source,
        query,
        trigger: QueryTrigger::Enrichment,
        sent_at: Timestamp::now(),
        results: Some(u32::try_from(results).unwrap_or(u32::MAX)),
        from_cache: false,
    };
    e.detail.sent_to_internet.push(rec.clone());
    fx.emit(CoreEvent::QueryLogged {
        entry: e.detail.summary.id,
        rec,
    });
}

fn provenance(model: &str, prompt_id: &str) -> ModelProvenance {
    ModelProvenance {
        model: model.to_owned(),
        digest: None,
        prompt_id: prompt_id.to_owned(),
        prompt_version: 1,
    }
}

/// "en", unless a few very common German or French words say otherwise.
fn guess_language(s: &str) -> &'static str {
    let words = text::terms(s);
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(&w.as_str())).count();
    let de = count(&["ich", "und", "nicht", "der", "die", "das", "ist"]);
    let fr = count(&["je", "et", "est", "les", "que", "pas", "une"]);
    if de >= 2 && de >= fr {
        "de"
    } else if fr >= 2 {
        "fr"
    } else {
        "en"
    }
}

/// The deterministic fake rewrite of the current original in `style` (a gloss for verbatim kinds).
fn refinement_text(e: &FakeEntry, style: RefineStyle) -> String {
    let original = e.original();
    if e.detail.summary.kind.is_verbatim() {
        let who = e.detail.summary.author.as_deref().unwrap_or("The writer");
        let gist: Vec<&str> = original.split_whitespace().take(14).collect();
        return format!(
            "{who} suggests, in plain terms: {}",
            gist.join(" ").trim_matches(['"', '“', '”'])
        );
    }
    rephrase(&original, style)
}

/// A small, meaning-preserving rewrite: contractions expanded, filler dropped, capital and full stop added.
pub(super) fn rephrase(original: &str, style: RefineStyle) -> String {
    const EXPANSIONS: [(&str, &str); 8] = [
        ("don't", "do not"),
        ("can't", "cannot"),
        ("isn't", "is not"),
        ("it's", "it is"),
        ("I'm", "I am"),
        ("won't", "will not"),
        ("doesn't", "does not"),
        ("I've", "I have"),
    ];
    const FILLER: [&str; 5] = ["really", "very", "just", "actually", "basically"];
    let mut words: Vec<String> = Vec::new();
    for w in original.split_whitespace() {
        let bare = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'');
        if matches!(style, RefineStyle::Concise | RefineStyle::Aphorism)
            && FILLER.contains(&bare.to_lowercase().as_str())
        {
            continue;
        }
        match EXPANSIONS
            .iter()
            .find(|(from, _)| from.eq_ignore_ascii_case(bare))
        {
            Some((_, to)) => words.push(w.replacen(bare, to, 1)),
            None => words.push(w.to_owned()),
        }
    }
    if style == RefineStyle::Aphorism {
        words.truncate(12);
    }
    let mut out = words.join(" ");
    if let Some(first) = out.chars().next() {
        let upper: String = first.to_uppercase().collect();
        out.replace_range(..first.len_utf8(), &upper);
    }
    let out = out.trim_end_matches([',', ';', ':']).to_owned();
    let mut out = if out.ends_with(['.', '!', '?', '…']) {
        out
    } else {
        format!("{out}.")
    };
    if style == RefineStyle::Expand {
        out.push_str(" Put differently, the point deserves a sentence of its own.");
    }
    out
}

/// Fake sources for `seeds`: a Wikipedia article, an OpenAlex paper and, for quotations, an SEP entry.
pub(super) fn fake_resources(seeds: &[String], seed: u64, with_sep: bool) -> Vec<RankedResource> {
    const AUTHORS: [&str; 6] = [
        "Ada Lindqvist",
        "Tomas Reyes",
        "Mira Okafor",
        "Jonas Weber",
        "Lena Hart",
        "Paul Ito",
    ];
    const VENUES: [&str; 3] = [
        "Journal of Ideas",
        "Philosophy and Practice",
        "Studies in Reading",
    ];
    let topic = seeds
        .iter()
        .map(|s| s.trim())
        .find(|s| s.chars().count() >= 3)
        .unwrap_or("reading")
        .to_owned();
    let title_case: String = topic
        .chars()
        .enumerate()
        .flat_map(|(i, c)| {
            if i == 0 {
                c.to_uppercase().collect::<Vec<_>>()
            } else {
                vec![c]
            }
        })
        .collect();
    let pick = |n: u64, len: usize| {
        usize::try_from(text::mix(seed ^ n) % u64::try_from(len).unwrap_or(1)).unwrap_or(0)
    };
    let year = 1990 + i32::try_from(text::mix(seed) % 35).unwrap_or(0);
    let citations = u32::try_from(text::mix(seed ^ 7) % 400).unwrap_or(0);
    let mut out = vec![
        ranked(
            Resource {
                id: ResourceId::new(),
                kind: ResourceKind::Encyclopedia,
                title: title_case.clone(),
                authors: Vec::new(),
                year: None,
                venue: Some("Wikipedia".to_owned()),
                doi: None,
                url: format!(
                    "https://en.wikipedia.org/wiki/{}",
                    title_case.replace(' ', "_")
                ),
                oa_url: None,
                snippet: Some(format!(
                    "{title_case} is a topic with a long history of commentary."
                )),
                citations: None,
                hits: vec![hit(SourceId::Wikipedia, &title_case, &topic)],
            },
            0.82,
            Relation::Context,
        ),
        ranked(
            Resource {
                id: ResourceId::new(),
                kind: ResourceKind::Paper,
                title: format!("On {topic}: a reading"),
                authors: vec![
                    AUTHORS[pick(1, AUTHORS.len())].to_owned(),
                    AUTHORS[pick(2, AUTHORS.len())].to_owned(),
                ],
                year: Some(year),
                venue: Some(VENUES[pick(3, VENUES.len())].to_owned()),
                doi: Some(format!("10.5555/fake.{}", seed % 100_000)),
                url: format!("https://openalex.org/W{}", seed % 10_000_000),
                oa_url: None,
                snippet: Some(format!("We read {topic} closely and trace its uses.")),
                citations: Some(citations),
                hits: vec![hit(
                    SourceId::OpenAlex,
                    &format!("W{}", seed % 10_000_000),
                    &topic,
                )],
            },
            0.74,
            Relation::Supports,
        ),
    ];
    if with_sep {
        let slug = text::terms(&topic).join("-");
        out.push(ranked(
            Resource {
                id: ResourceId::new(),
                kind: ResourceKind::Encyclopedia,
                title: format!("{title_case} (Stanford Encyclopedia of Philosophy)"),
                authors: vec![AUTHORS[pick(4, AUTHORS.len())].to_owned()],
                year: Some(2015),
                venue: Some("Stanford Encyclopedia of Philosophy".to_owned()),
                doi: None,
                url: format!("https://plato.stanford.edu/entries/{slug}/"),
                oa_url: None,
                snippet: Some(format!("An overview of {topic} and its critics.")),
                citations: None,
                hits: vec![hit(SourceId::Sep, &slug, &topic)],
            },
            0.78,
            Relation::Context,
        ));
    }
    out
}

fn hit(source: SourceId, native_id: &str, query: &str) -> SourceHit {
    SourceHit {
        source,
        native_id: native_id.to_owned(),
        rank: 1,
        query: query.to_owned(),
    }
}

fn ranked(resource: Resource, score: f32, relation: Relation) -> RankedResource {
    RankedResource {
        links: cb_types::links::resolve_links(&resource),
        resource,
        score,
        features: ScoreFeatures {
            semantic: Some(score),
            lexical: score * 0.8,
            rrf: score * 0.5,
            llm: None,
            authority: 0.7,
            impact: 0.4,
            access: 1.0,
        },
        relation: Some(relation),
        why: None,
        state: SuggestionState::Suggested,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rephrase_preserves_meaning_markers() {
        assert_eq!(
            rephrase("i don't really know why it's hard", RefineStyle::Clarify),
            "I do not really know why it is hard."
        );
        assert_eq!(
            rephrase("i don't really know why", RefineStyle::Concise),
            "I do not know why."
        );
        assert_eq!(rephrase("Is it?", RefineStyle::Minimal), "Is it?");
        assert!(rephrase("a b", RefineStyle::Expand).starts_with("A b. Put differently"));
    }

    #[test]
    fn fake_resources_are_deterministic_in_shape() {
        let r = fake_resources(&["stoicism".to_owned()], 42, true);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].resource.url, "https://en.wikipedia.org/wiki/Stoicism");
        assert!(r.iter().all(|x| x.state == SuggestionState::Suggested));
        assert_eq!(fake_resources(&[], 1, false).len(), 2);
        assert_eq!(
            guess_language("Ich weiß, dass ich nicht weiß, und das ist gut"),
            "de"
        );
        assert_eq!(guess_language("Je pense, donc je suis et que"), "fr");
        assert_eq!(guess_language("Plain English"), "en");
    }
}
