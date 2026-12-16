# Studio UI: CoreApi gap analysis

Written 2026-12-16 and revised the same day after the UX and gpui-kit reviews (studio-ui.md §14), against `docs/DESIGN.md` §4.16 (`cb-api`, the `CoreApi` trait), the cb-types definitions in DESIGN §4.1 and `crates/cb-types/src/*`, and `docs/contracts.md`. It lists what the Studio screens (docs/design/studio-ui.md) need from the core, and for each need either the existing method that covers it or a proposed signature.

**Nothing here is applied.** cb-api and cb-types are frozen contracts implemented by another workflow; every proposal below is a change request for the orchestrator's contract process (contracts.md). Proposals are additive where possible (new methods, new enum variants, new fields with `#[serde(default)]`), so FakeCore and the conformance suite can follow without breaking callers. UI crates may depend only on cb-ui-kit, cb-api, cb-types and cb-text (DESIGN §4.18), which is why some needs that core already computes (mode blurbs in cb-prompts) still appear as gaps.

## Summary

| # | Need (screen) | Status | Proposal |
|---|---|---|---|
| G1 | List an entry's versions and restore one (Version history); the current text | **Gap** (partly derivable) | `entry_versions`, `restore_version`, `EntryVersionView`, `VersionRef`, `HeadlinePref::OriginalVersion` |
| G2 | "Captured … while writing *On Idleness*" (Version history) | **Gap** | `EntryDetail.capture_context: Option<CaptureContext>` |
| G3 | "qwen3.5:9b · ready" (sidebar footer), Status "Ready" (Settings) | **Gap** (derivable only with guesswork) | `SystemStatus.roles: Vec<RoleStatus>`, derived passively |
| G4 | Speed, GPU share, last measured (Settings); download size and memory need for models not installed (Settings, Welcome) | Speed/GPU/date **covered**; sizes **gap** | `model_offers()` from a static size table (no network) |
| G5 | First-run steps (Welcome) | **Covered** | optional UI-side `SessionState.first_run_step` |
| G6 | Inbox "new items" dot (sidebar) | **Covered** | — |
| G7 | Dialogues about the current essay (Write inspector, Discuss) | **Gap** | `DialogueQuery.about_doc: Option<DocId>` |
| G8 | Notes the model reads (Dialogue, Use my book) | **Gap** | `dialogue_book_notes(id)` |
| G9 | Relative dates and date groups (lists, detail, palette) | **Gap (UI-side, cb-text)** | `cb_text::time::{relative_date, date_group, short_datetime}` |
| G10 | Palette results: sources, dialogues by title, essay sections | **Gap** | new `SearchHitKind` variants + `SearchHit.detail`, `SearchHit.at: Option<DocPosition>` |
| G11 | Insert preview: "Inserts word for word · Sourced on Wikiquote", disputed warning | **Covered** | — |
| G12 | Essay meta line "Draft · Edited 2 minutes ago" | "Edited" **covered**; "Draft" **gap** | `DocMeta.status: Option<String>` |
| G13 | Mode menu with names and one-line descriptions; recommended mode | **Gap** | `dialogue_modes()`, `recommended_mode(..)` |
| G14 | "Researching 1 note" (status bar) | **Gap** (derivable at a cost) | `SystemStatus.entries_in_progress: u32` |
| G15 | Cite a source found for an essay section (Write inspector, Sources) | **Gap** | `InsertTarget::Source(ResourceId)` with a TTL cache; `record_insertion` without an entry |
| G16 | Studio theme, motion preference, fonts, layout state, tab kinds (settings and session) | **Gap (cb-types, not CoreApi)** | `ThemeChoice::StudioDark`, `MotionPref` (reads old booleans), `SessionState` fields, `TabState.kind` "book" |
| G17 | Command palette commands and Recent | **Covered** | — |
| G18 | Everything else on the screens | **Covered** | table below |
| G19 | Export a dialogue (Dialogue ⋯ Export…) | **Gap** | `export_dialogue(id, fmt, dest)` |
| G20 | Dialogues seeded with a note (full page, Dialogues section) | **Gap** | `DialogueQuery.seed_entry: Option<EntryId>` |
| G21 | Archive and trash: one canonical call each; Trash view date | **Gap** (ambiguous today) | archive = `patch_entry { archived }`; trash = `delete_entry(SoftDelete / Restore)`; `EntrySummary.trashed_at` |
| G22 | Tag completion (tag editor) | **Gap** | `complete_tags(prefix, limit)` |
| G23 | Edit a note's text so it becomes current at once (in-place editing) | **Gap** (two calls today, racing Refine) | `edit_text(id, text)` |
| G24 | Why a dialogue is waiting (marker copy, estimate) | **Gap** (free-text reason today) | `DialogueEvent::Waiting { kind: WaitKind, .. }` |
| G25 | Calibration that never asks (after the first download) | **Gap** | `calibrate_automatic()` |
| G26 | Mark the whole Inbox as reviewed (and undo it) | **Gap** | `mark_inbox_reviewed()`, `set_reviewed(ids, bool)` |
| G27 | Benchmark one installed model (model advisor) | **Gap** | `benchmark_model(name)` |
| G28 | Clear recent model requests and logs; keep or stop keeping them (Settings > Privacy) | **Gap** | `clear_llm_audit()`, `clear_logs()`, `NetworkSettings.keep_llm_audit` |

Rules for the UI crates that need no new API: the source hover action **Not relevant** is `set_resource_state(entry, resource, SuggestionState::Dismissed)`; `facets()` is never called by a UI crate (R3; a CI text check in studio-ui.md §13.3 enforces it); **Insert into essay** is not offered on dialogue turns, so no `InsertTarget` for turns is needed.

---

## G1. Versions of an entry and restoring one

**Needed by.** Version history dialog (studio-ui.md §6): a newest-first list with a title and one meta line per version ("Current version — AI rewrite · Today 10:42", "Original — As captured · Today 10:42", "Your edit · Dec 12", "AI rewrite (not used) · Dec 12"), the full text of each, which one is current, and "Restore this version", which never deletes anything. Also the Common Book detail headline and list rows, which must show the same "current" text everywhere (studio-ui.md §4.2).

**What exists.** `entry_detail(id)` returns `originals: Vec<OriginalText { version, text, author: TextAuthor, created_at }>`, `refinements: Vec<Refinement { id, kind: RefinementKind { Rephrase(RefineStyle), Gloss, UserEdit, Distilled }, text, provenance, status, created_at, original_version, .. }>` and `headline: HeadlinePref { Auto, Original, Refinement(RefinementId) }`. `set_headline(id, pref)` switches between the latest original and a refinement. `edit_original(id, text)` appends a user-authored original version.

**Why that is not enough.**
1. Which text is current under `HeadlinePref::Auto` ("refined when its status is ok", plus rules for verbatim kinds, rejected and superseded refinements) is decided in core; the UI would have to re-implement it to mark "Current version", and the two could disagree. `EntrySummary.showing_refinement` says *whether* a refinement shows, not *which*.
2. Restoring an **older** original version (v1 when the user later edited it to v2) has no call: `HeadlinePref::Original` means the latest original.
3. A refinement made from an older original (`original_version` < latest) may no longer be a valid headline; core knows, the UI does not.
4. A **gloss** is a model explanation of a quote or excerpt, not a version of its text. DESIGN §0.1 says quotes are glossed, never rephrased, and an inserted quote uses the original verbatim; so a gloss must never be listed as a version, become the headline, or be restored.

**Proposal (cb-types `entry.rs`, cb-api `CoreApi`).**

```rust
/// Identifies one version of an entry's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VersionRef {
    Original { version: u32 },
    Refinement(RefinementId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionKind {
    /// Original v1, as captured.
    AsCaptured,
    /// A later original version (edit_original / edit_text), or a RefinementKind::UserEdit refinement.
    /// `author` is copied from OriginalText.author, so a model-written original is never shown as the user's.
    UserEdit { author: TextAuthor },
    /// A RefinementKind::Rephrase(_) refinement with status Ok. `model` from Refinement.provenance.
    AiRewrite { model: String },
    /// A RefinementKind::Rephrase(_) refinement with status Flagged: never shown automatically, listed as
    /// "AI rewrite (not used)", restorable on purpose.
    AiRewriteNotUsed { model: String },
    /// A harvest statement kept beside the author's own words (RefinementKind::Distilled, author Model).
    Distilled { model: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntryVersionView {
    pub version: VersionRef,
    pub kind: VersionKind,
    pub text: String,
    pub created_at: Timestamp,
    /// Exactly one version in the list is current (the text the entry shows everywhere).
    pub is_current: bool,
    /// False for versions that cannot become current (a refinement of a superseded original).
    pub restorable: bool,
}

/// New variant (additive; serde "original_version"). The headline is a specific older original. Set only by
/// restore_version; edit_original / edit_text reset the headline to Original.
pub enum HeadlinePref { Auto, Original, Refinement(RefinementId), OriginalVersion(u32) }

pub trait CoreApi {
    // ...
    /// Every version of the entry's own text, newest first:
    /// - all originals (OriginalText rows), and
    /// - refinements with kind Rephrase(_), UserEdit or Distilled and status Ok or Flagged.
    /// Never included: Rejected refinements, glosses (RefinementKind::Gloss), analysis metadata.
    /// For verbatim kinds (Quote, Excerpt) only originals are listed.
    fn entry_versions(&self, id: EntryId) -> Pending<Vec<EntryVersionView>>;
    /// Makes `v` the current text by moving the headline pointer. Nothing is appended, deleted or overwritten, and no
    /// pipeline stage runs (the stage DAG keys on (entry, original_version); restoring adds no original_version):
    /// - latest original           -> headline = Original
    /// - older original vN          -> headline = OriginalVersion(N)
    /// - refinement (Ok or Flagged) -> headline = Refinement(id)
    /// Also sets reviewed_at (the entry leaves the Inbox). Emits CoreEvent::EntryUpdated. Resolves with the new summary.
    /// Err(CoreError { retryable: false, .. }) when `v` is not restorable, is a gloss or a rejected refinement, or is a
    /// refinement of a Quote or Excerpt; nothing changes.
    fn restore_version(&self, id: EntryId, v: VersionRef) -> Pending<EntrySummary>;
}
```

`EntrySummary.display_text` and `entry_detail().summary` follow the same rule, so lists, the detail panel and the Insert popover always agree with `is_current`.

**Match sites that change** with `HeadlinePref::OriginalVersion`: `crates/cb-api/src/fake/entries.rs` (the headline resolver at about lines 950–966 and `set_headline` at about 453), the round-trip test in `crates/cb-types/src/entry.rs` (about 1215), and cb-store's headline column (a new value "original_version:N"; old values unchanged).

**Conformance cases.** Restoring each kind round-trips through `entry_versions` (`is_current` moves; the list length never changes); `restore_version` of a Rejected refinement or a gloss fails with `retryable: false`; the original v1 text is byte-identical after any sequence of restores; restoring an older original queues no job (FakeCore records no stage run); **a Quote or Excerpt never gets a model-text headline** (FakeCore test over every `HeadlinePref` and every refinement kind).

## G2. Capture context of an entry

**Needed by.** Version history context line "Captured Today at 10:42 while writing *On Idleness*".

**What exists.** `Capture.context: Option<CaptureContext { doc, paragraph, doc_title }>` is sent with the capture (`crates/cb-types/src/entry.rs:100`, `:124`), but `EntryDetail` returns only `origin: EntryOrigin` (QuickCapture, GlobalHotkey, Clipboard, EssaySelection { doc, start, end }, Dialogue, Import) with no document title, and no capture context.

**Proposal (cb-types `entry.rs`).**

```rust
pub struct EntryDetail {
    // ... existing fields ...
    /// The essay that was open when the entry was captured (Capture.context, stored at capture time). `doc_title` is the
    /// title at capture time; the UI shows the current title when the DocId still resolves (DocMeta), else this one.
    #[serde(default)]
    pub capture_context: Option<CaptureContext>,
}
```

If cb-store does not persist `Capture.context` yet, this also needs a nullable column (e.g. `entries.capture_doc`, `entries.capture_doc_title`, `entries.capture_paragraph`) in the next migration.

## G3. Model readiness per role

**Needed by.** Sidebar footer "● qwen3.5:9b · ready" on every screen (states ready / loading / downloading / not running / needs attention); Settings > Models "Status: Ready" per card.

**What exists.** `system_status()` and `CoreEvent::System(SystemStatus)` (4 Hz): `host: HostState` (Probing, External, Starting, Owned, NotInstalled, Unreachable, Stopping), `lanes: Vec<LaneStatus { lane, model, running, queued, tokens_per_s }>`; `model_inventory()` gives `installed` and `loaded` per model. "Ready" vs "loading" vs "downloading" for the configured Primary model would have to be guessed by joining three sources (settings for the model name, inventory for installed, lanes and `DialogueEvent::Waiting` for loading, `CoreEvent::Pull` for downloading).

**Proposal (cb-types `status.rs`).**

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelReadiness {
    /// Host up and the model installed; it answers (loading on demand counts as Ready until a job waits for it).
    Ready,
    /// A job is waiting while the model loads into memory.
    Loading,
    Downloading { completed: u64, total: u64 },
    NotInstalled,
    /// The Ollama host is not reachable (HostState NotInstalled, Unreachable, Probing, Starting or Stopping).
    HostUnavailable,
    Failed { error: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoleStatus { pub role: ModelRole, pub model: String, pub readiness: ModelReadiness }

pub struct SystemStatus {
    // ... existing fields ...
    /// One row per configured role (Primary, Fast, and Embedding / Deep when enabled), in that order.
    #[serde(default)]
    pub roles: Vec<RoleStatus>,
}
```

The footer shows `roles[Primary]`; Settings shows each card's row.

**Readiness is derived passively, never probed.** Core fills `roles` only from `/api/tags` (installed), `/api/ps` (resident), `PullProgress` (downloading) and the cb-llm scheduler's own state (a job waiting for a load = Loading). It never sends a generate or embed request to find out whether a model works, because that would load the model and could unload another app's model without asking (DESIGN §0.6). FakeCore test: polling `system_status()` for a minute never triggers a model load.

## G4. Model facts for Settings and Welcome

**Covered.**
- "Speed: About 33 tokens per second" = `machine_facts().calibration.tokens_per_s`, shown only when `calibration.model` is the configured Primary model (the other roles are not calibrated; their cards show no speed).
- "On the GPU: 84% of the model" = `model_inventory()[..].loaded.vram_ratio` while loaded, else `machine_facts().calibration.vram_ratio` (the baseline at the chosen context).
- "Last measured today" = `calibration.measured_at` (formatted with G9).
- "Recalibrate" = `calibrate()`; "Change model…" = `update_settings` (`/models/primary/model`); "Download" = `pull_model(name)` with `PullProgressView { completed, total, eta_s, bytes_per_s }`; pause = drop the `StreamHandle`, resume = call again.
- "Started by Common Book. It stops when you quit." / "Using the Ollama app already running" = `HostState::Owned` / `External`.

**Gap.** Before a model is downloaded the screens show its download size ("Download 23 GB", Welcome "6.6 GB") and what it needs ("Needs 12 GB of free memory"), plus whether it suits this PC. `ModelStatus.size` is `Option<u64>` and only known once installed; nothing carries the memory need.

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelOffer {
    pub name: String,                 // "qwen3.6:35b-a3b"
    pub role: ModelRole,
    pub download_bytes: u64,
    pub memory_bytes: u64,            // free RAM + VRAM it needs at the default context
    pub installed: bool,
    /// None until the advisor has an opinion; Some(false) with a reason such as "Needs 12 GB of free memory".
    pub fits_this_pc: Option<bool>,
    pub note: Option<String>,
}
pub trait CoreApi {
    /// The recommended models for each role (cb-llm profiles), with sizes known before download.
    /// A pure local call: resolves immediately (Pending::ready) and never touches the network.
    fn model_offers(&self) -> Pending<Vec<ModelOffer>>;
}
```

**Where the sizes come from.** A static, versioned table in cb-llm's profile catalogue (approximate download and resident sizes per tag, filled when the catalogue is updated), not the Ollama registry: fetching manifests from registry.ollama.ai would send traffic that §0.3 does not allow and would fail when Offline. The UI shows them as "about 6.6 GB". Once a download starts, `PullProgressView.total` replaces the estimate.

## G5. First run (Welcome)

**Covered.** Step 1 Essays folder: `settings().library_dir` (filled by `cb_settings::recommended`, DESIGN §4.3) and `update_settings` (`/library_dir`); the folder picker is gpui's `App::prompt_for_paths` (a dialog, not file access). Step 2 Local AI: `system_status().host`, `retry_ollama()`, `pull_model("qwen3.5:9b")` (then the helper models), `calibrate_automatic()` after the download (G25; never `calibrate()`, which may ask). Step 3 Sources: `update_settings` on `/network/...` and the per-source switches. Finishing: `update_settings` `/first_run_done = true`. Resuming after a restart: Ollama resumes partial pulls, so calling `pull_model` again continues.

**Optional, UI-side only** (cb-types `settings.rs`, not CoreApi): `SessionState.first_run_step: Option<u8>` so the Welcome reopens on the step the user left.

## G6. Inbox "new items" dot

**Covered** by `query_entries(EntryQuery { inbox: true, limit: 1, .. }).total > 0`, re-run (debounced 500 ms) on `CoreEvent::EntryCreated` / `EntryUpdated` / `EntryRemoved`. The number itself is never shown (R3).

## G7. Dialogues about the current essay

**Needed by.** Write inspector, Discuss segment: "the 3 most recent dialogues about this essay".

**What exists.** `list_dialogues(DialogueQuery { text, include_archived, offset, limit })` → `DialogueSummary { id, mode, title, turns, updated_at }`; no way to filter by the essay a dialogue was seeded from (`Seed::Selection { doc, .. }` or an entry placed in the doc).

```rust
pub struct DialogueQuery {
    // ... existing fields ...
    /// Only dialogues whose seed is a selection of this document, or an entry captured while writing it.
    #[serde(default)]
    pub about_doc: Option<DocId>,
}
```

## G8. Notes the model reads in a dialogue

**Needed by.** Dialogue context panel: "Use my book — The model reads these notes as background." followed by the notes.

**What exists.** `DialogueView.context: ContextReport { num_ctx, system, seed, record, history, reserved, folded_turns }` (token counts only) and `DialogueEvent::Context { report }`. The entries packed into the prompt are not exposed.

```rust
pub trait CoreApi {
    /// The Common Book entries included as background in the most recent turn's prompt (empty when use_book is off),
    /// most relevant first. Call after TurnFinished or when DialogueEvent::Context arrives.
    fn dialogue_book_notes(&self, id: DialogueId) -> Pending<Vec<EntrySummary>>;
}
```

(Alternative with no new method: `ContextReport.book_entries: Vec<EntryId>` with `#[serde(default)]`, then `entry_detail` per id. The method is preferred: one round trip, summaries ready to render.)

## G9. Relative dates and date groups

**Needed by.** Common Book rows ("2m ago", "3h ago", "Yesterday", "Sun", "Dec 10"), group headers (Today / This week / Earlier), detail header ("Today, 10:42"), Version history ("Today 10:42", "Dec 12"), Settings ("Last measured today"), essay meta ("Edited 2 minutes ago").

**Not a CoreApi concern**: pure formatting, shared by every UI crate, testable without gpui. cb-text has no time module yet.

```rust
// cb-text/src/time.rs (new module; jiff is already the Timestamp type, cb-types ids.rs:10)
pub enum DateGroup { Today, ThisWeek, Earlier }
/// "now" for < 1 min, "Nm ago" < 1 h, "Nh ago" today, "Yesterday", weekday ("Sun") within 6 days, "Dec 10" this year,
/// "Dec 10, 2025" before. `now` carries the local time zone.
pub fn relative_date(t: Timestamp, now: &jiff::Zoned) -> String;
/// "Edited 2 minutes ago", "Edited yesterday"; for prose lines.
pub fn relative_phrase(t: Timestamp, now: &jiff::Zoned) -> String;
/// "Today, 10:42", "Yesterday, 18:05", "Dec 10, 10:42"; 24-hour or 12-hour per the Windows locale passed in.
pub fn short_datetime(t: Timestamp, now: &jiff::Zoned, hour12: bool) -> String;
/// Week starts Monday (ISO); "This week" = earlier this week and not today.
pub fn date_group(t: Timestamp, now: &jiff::Zoned) -> DateGroup;
```

## G10. Command palette results

**Needed by.** Palette groups Notes, Essays (with the matching section, "II. Unscheduled attention"), Dialogues (by title), Sources ("Stoicism and Emotion — Graver · 2007 · Book").

**What exists.** `search_everything(q, limit) -> Vec<SearchHit { kind: Entry(EntryId) | Doc(DocId) | Turn { dialogue, turn }, title, snippet, score }>`. Missing: saved sources, dialogue titles (only turns), and where in an essay the match is.

```rust
#[serde(rename_all = "snake_case")]
pub enum SearchHitKind {
    Entry(EntryId),
    Doc(DocId),
    Turn { dialogue: DialogueId, turn: TurnId },
    /// A dialogue matched by its title.
    Dialogue(DialogueId),
    /// A saved or suggested source attached to an entry (resources table).
    Resource { entry: EntryId, resource: ResourceId },
}
pub struct SearchHit {
    pub kind: SearchHitKind,
    pub title: String,
    pub snippet: String,
    pub score: f32,
    /// One secondary line: the essay section heading for Doc, "Graver · 2007 · Book" for Resource, the author for quotes.
    #[serde(default)]
    pub detail: Option<String>,
    /// Where the match is in a Doc, so opening the hit scrolls there. A Markdown byte offset has no stable mapping into
    /// the WYSIWYG document model (richtext-editor.md), so the position is a block address.
    #[serde(default)]
    pub at: Option<DocPosition>,
}
/// Heading index (0-based, in document order; None before the first heading) and the heading's slug as a check, plus
/// the character offset of the match within the block that contains it, counted in the block's plain text.
pub struct DocPosition { pub heading: Option<u32>, pub slug: Option<String>, pub block_in_section: u32, pub char_offset: u32 }
```

**Match sites that change** with the new `SearchHitKind` variants: `crates/cb-api/src/fake/entries.rs` (`search_everything`, about lines 770–800, which builds hits and must produce the new kinds), the round-trip test in `crates/cb-types/src/docs.rs` (about 417), and every exhaustive `match` on `SearchHitKind` in cb-core and the UI crates when they exist (grep found none in cb-core on 2026-12-16). The enum stays without `#[non_exhaustive]` so missing arms fail to compile.

## G11. Insert preview attribution

**Covered.** "Inserts word for word" is a fixed property of quote formats (DESIGN F4: quotes are inserted from the original verbatim). "Sourced on Wikiquote" = `entry_detail(id).attribution.evidence_url` host (`QuoteAttribution`, cb-types resource.rs:170); the disputed warning = `EntrySummary.attribution: Option<AttributionStatus>` (Misattributed, Disputed, Conflict). The preview text and attribution line come from `format_insert(.., BlockQuote, ..)` only when inserting; the preview uses `entry_detail` (fetched when an option is highlighted, cached).

## G12. Essay status in the meta line

**Needed by.** Write page meta line "Draft · Edited 2 minutes ago". "Edited …" is covered by `DocMeta.updated_at` (+ G9). "Draft" has no source.

```rust
pub struct DocMeta {
    // ... existing fields ...
    /// Front-matter `status:` value ("draft", "final", …) when present; the UI shows "Draft" only when it is set.
    #[serde(default)]
    pub status: Option<String>,
}
```

(If front matter is parsed UI-side instead, the alternative is a `cb_text::md::front_matter(text) -> Option<FrontMatter>` helper; either way the meta line omits the status when none is set rather than inventing one.)

## G13. Dialogue modes for the mode menu

**Needed by.** Dialogue header mode button ("Socratic ▾") listing every mode with its one-line description; the new-dialogue mode picker with the recommended mode highlighted.

**What exists.** `cb_prompts::dialogue::spec(mode) -> &ModeSpec { name, blurb, .. }` and `recommended_mode(kind, selection_words)` (DESIGN §4.8 `cb-prompts`), but UI crates may not depend on cb-prompts (DESIGN §4.18). `ModeStateView` gives the current mode's phases and moves only after a dialogue exists.

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeInfo {
    pub mode: DialogueMode,
    pub name: String,            // "Socratic", "Devil's advocate"
    pub blurb: String,           // one line
    pub phases: Vec<String>,     // empty for modes without phases
}
pub trait CoreApi {
    /// Static table from cb_prompts::dialogue::spec; resolves immediately (Pending::ready).
    fn dialogue_modes(&self) -> Pending<Vec<ModeInfo>>;
    fn recommended_mode(&self, seed: Seed) -> Pending<DialogueMode>;
}
```

## G14. "Researching 1 note"

**Needed by.** Common Book status bar: a spinner and "Researching N note(s)" while any entry is being refined, analysed or searched; nothing otherwise.

**What exists.** `CoreEvent::Stage { entry, stage, state }` per stage; `EntrySummary.status` (New, Enriching, …); `query_entries(EntryQuery { statuses: [New, Enriching], limit: 1 }).total`. The UI could count from Stage events (it never sees entries enriched before it subscribed) or re-query on every Stage event (many queries during bulk imports).

```rust
pub struct SystemStatus {
    // ... existing fields ...
    /// Entries with at least one stage queued or running (refine, analyze, sources, related). Status text only.
    #[serde(default)]
    pub entries_in_progress: u32,
}
```

## G15. Citing a source found for an essay section

**Needed by.** Write inspector, Sources segment: hovering a source offers **Cite**, which inserts a citation at the caret.

**What exists.** `find_sources_for_text(text) -> StreamHandle<Vec<RankedResource>>` (and `CoreEvent::TransientSources`) returns sources that belong to no entry. `format_insert` accepts `InsertTarget::Entry(id)` or `InsertTarget::Resource { entry, resource }`, which requires an entry.

```rust
pub enum InsertTarget {
    Entry(EntryId),
    Resource { entry: EntryId, resource: ResourceId },
    /// A source returned by find_sources_for_text: core stores it (if it is not stored yet) and assigns its cite key on
    /// first citation. Accepts CitationKey, Footnote and Link only, like Resource.
    Source(ResourceId),
}
```

**Lifetime.** `ResourceId`s from `find_sources_for_text` are transient. Core keeps them in a TTL cache (30 minutes after the last use, and for the whole life of a find-sources stream); `format_insert(InsertTarget::Source(id), ..)` stores the resource on first use and assigns the cite key. An unknown or expired id resolves to `Err(CoreError { title: "This source is no longer available. Search again.", retryable: false, .. })`.

**`record_insertion(doc, payload)`** must accept a payload whose target has no entry: it records the citation against the document only (no `entry_insertions` row; the resource's `cited_in` gets the doc).

**Match sites that change:** `crates/cb-api/src/fake/entries.rs` `format_insert` and `record_insertion` (about lines 659–740), the round-trip test in `crates/cb-types/src/docs.rs` (about 381), and cb-core's `format_insert` when it exists. Until G15 lands, the Cite action is hidden (studio-ui.md §4.1).

## G16. Studio settings and session state (cb-types, not CoreApi)

These are type changes in `crates/cb-types/src/settings.rs` that the Studio UI needs; they travel through the existing `settings()` / `update_settings()` / `SettingsChanged` and `session.json`.

| Field today | Studio needs | Proposed change |
|---|---|---|
| `UiSettings.theme: ThemeChoice { Paper (default), Ink, Sepia, Contrast, System }` | The Studio Dark theme, as the default | add `ThemeChoice::StudioDark` and make it `#[default]`; the other values still deserialize and are treated as StudioDark until their themes are redrawn (settings migration rewrites them). Match sites: `crates/cb-types/src/settings.rs` (default, about 511), `crates/cb-settings/src/edit.rs` and `migrations.rs` tests, `crates/cb-settings/tests/it/settings_file.rs`. |
| `UiSettings.reduce_motion: bool` | System / Reduce / Allow (follows Windows by default) | `pub reduce_motion: MotionPref` with `enum MotionPref { System (default), Reduce, Allow }` (maps 1:1 to `gpui_base::ReduceMotionPreference`). **Backward compatible:** `#[serde(deserialize_with = "motion_pref_compat")]` (an untagged helper) accepts the old booleans (`true` → `Reduce`, `false` → `System`) and the new strings, so existing settings.json files keep loading; `SettingsOp::Set { pointer: "/ui/reduce_motion", value: true }` (cb-settings edit.rs test, about 355) keeps working. |
| `EditorSettings.font_family = "Georgia"`, `font_size = 17`, `measure_chars = 72` | Source Serif 4, 17 px, a 640 px measure, page zoom | default `font_family = "Source Serif 4"`; add `zoom: f32` (default 1.0; 0.8–2.0); keep `measure_chars` as the fallback when the font is missing. |
| `SessionState { library_visible, margin_visible, margin_segment, panel_sizes }` | Sidebar collapsed, right panel visible and its segment, per-window page zoom | add `sidebar_collapsed: bool`, `right_panel_visible: bool`, `inspector_segment: String` ("related" / "sources" / "discuss"), `book_detail_visible: bool`; `library_visible`, `margin_visible` and `margin_segment` become unused (keep for migration). |
| `TabState.kind` "essay, entry, dialogue, settings" | A Common Book tab that keeps its view; singletons | add the kind `"book"`: a singleton whose `target` holds the view state as JSON (`{"view":"inbox","filter":"#stoic","sort":"newest","selected":"<EntryId>"}`); `"settings"` is a singleton too (its `target` is the section, "models"). Unknown kinds in an old session file are skipped. |
| `NetworkSettings` (there is no separate privacy group) | Keep or stop keeping recent model requests (Settings > Privacy) | `#[serde(default = "yes")] keep_llm_audit: bool` (default true); G28. |
| `Settings.consent_version` | Welcome stores the version of its consent copy | covered (written when Welcome finishes). |

## G17. Command palette commands and Recent

**Covered.** Commands are the UI's own actions (cb-ui-kit registry, with their bound keys via `Kbd::binding_for_action`). Recent: `recent_docs(5)`, `query_entries(EntryQuery { sort: EntrySort::Stale, dir: SortDir::Desc, limit: 5, .. })` (most recently seen notes), `list_dialogues(DialogueQuery { limit: 5, .. })`. The palette's "Find sources on "q"" = `find_sources_for_text(q)`; "Start a dialogue on "q"" = `start_dialogue(StartDialogue { seed: Seed::Text(q), .. })`; "Filter Common Book by "q"" is UI navigation.

## G18. Needs already covered (for completeness)

| Screen need | Covered by |
|---|---|
| Capture: keep, draft, kind detection, author grammar, context chip, private | `capture(Capture { id, text, origin, kind_hint, context, private, .. })`, `save_draft`/`load_draft`, `cb_text::capture::parse_capture` |
| Common Book views (All notes, Inbox, Quotes, Thoughts, Questions, Folios) | `query_entries(EntryQuery { inbox, kinds, collection, .. })`, `collections()` |
| Filter field grammar | `cb_text::query::parse_query(raw, now)` |
| Sort Newest / Oldest / Recently opened / Title / Best match | `EntrySort::{Created, Created+Asc, Stale+Desc, Title, Relevance}` |
| Detail panel: headline, tags, sources (top 3), "Finding more", related, attribution caution | `entry_detail(id)` (`summary.display_text`, `summary.tags`, `resources`, `stages`, `related`, `attribution`); live updates via `EntryUpdated`, `Resources { is_final }`, `Related`, `Attribution` events |
| Change kind, archive, private, mark reviewed, tags, quote attribution, add to folio, trash, find more sources (Star is not in v1) | `patch_entry { kind, archived, private, reviewed, tags_add, tags_remove, user_source }`, `add_to_collection` / `remove_from_collection`, `delete_entry` (G21), `enrich(id, StageSet, force: true)` |
| Folio management (sidebar context menu, folio picker) | `collections`, `create_collection(Manual)`, `rename_collection`, `remove_collection`, `reorder_collection` |
| Rewrite ▸ Again / Concise / Formal / Aphorism / Expand | `refine(id, style)` (Again = Clarify, forced) |
| Near-duplicate line, Merge / Keep both | `EntryDetail.near_duplicates`, `resolve_duplicate(id, other, merge)`; the other note's date from `query_entries(ids: [other])` |
| Gloss line ("In other words") | `entry_detail(id).refinements` with kind `Gloss` and status Ok (newest) |
| Not relevant (source hover) | `set_resource_state(entry, resource, SuggestionState::Dismissed)` |
| Attention and prewarm | `set_attention(Attention::*)`, `prewarm(ModelRole::Primary)` |
| Recent essays, missing files | `recent_docs(3)` (`RecentDoc.exists`), `forget_recent(doc)` |
| New essay, rename, move, trash, undo trash | `new_doc(dir, title)`, `rename_path`, `move_path`, `trash_path` (emits `DocMoved { trashed: true }`; undo = `move_path` back) |
| Insert in essay / Insert popover formats | `format_insert(InsertTarget, InsertFormat, CiteStyle)` + `record_insertion`, `suggest_for_passage` |
| Write inspector Related ("Related to *section*") | `suggest_for_passage(Some(doc), passage)`; the section title from `cb_text::md::outline` |
| Write inspector Sources | `find_sources_for_text(section_text)` |
| Discuss (selection, note, section) | `start_dialogue(StartDialogue { seed: Seed::Selection / Entry / Text, .. })` |
| Sidebar recent essays and dialogues | `recent_docs(3)`, `list_dialogues(DialogueQuery { limit: 4, .. })` |
| Dialogue transcript, streaming, stop, try again, continue, edit and resend, keep, keep insights | `dialogue`, `send_turn` (`TurnOptions { think_deeper, length, deep_model, move_id, steer }`), `stop_turn`, `regenerate`, `edit_and_resend`, `continue_reply`, `harvest` / `save_insights` (Keep this on an assistant turn = `save_insights` with that turn's text, author Model), `DialogueEvent::*` |
| Phase strip and move chips | `ModeStateView { phases, phase_ix, moves }` via `DialogueEvent::StateChanged` |
| Mode switch, challenge, next phase, rename, archive, use my book | `dialogue_control(id, DialogueControl::*)` |
| Settings rows | `settings`, `update_settings(SettingsEdit { ops: [SettingsOp::Set { pointer, value }] })`, `secrets_status`, `update_secrets` |
| Ollama status line and Start | `system_status().host`, `retry_ollama()` |
| Essay open/save/export/print/snapshots/recovery/external change | `open_doc`, `save_doc`, `save_doc_as`, `export_doc`, `print_doc`, `snapshots`, `snapshot_text`, `recovery_items`, `resolve_recovery`, `check_external_change` |
| Questions from the core, notices, retries | `CoreEvent::Question` + `answer_question`, `CoreEvent::Notice` + `retry(job)`; routing in studio-ui.md §8.1 (`NoticeLevel::Success` is dropped by the UI) |
| Recent messages (Settings > About) | UI-side: the shell keeps the last 20 notices of the session; no API |

## G19. Export a dialogue

**Needed by.** Dialogue ⋯ → Export… (Markdown, Word document, HTML).

**What exists.** `export_doc(doc, text, fmt, dest)` takes a `DocId`; dialogues are not documents.

```rust
pub trait CoreApi {
    /// Writes the transcript (seed, turns with speaker names, kept insights; never the hidden thinking) to `dest`.
    fn export_dialogue(&self, id: DialogueId, fmt: ExportFormat, dest: PathBuf) -> Pending<()>;
}
```

## G20. Dialogues seeded with a note

**Needed by.** A note's full page, collapsed "Dialogues" section (studio-ui.md §4.2).

```rust
pub struct DialogueQuery {
    // ... existing fields, plus G7's about_doc ...
    /// Only dialogues whose seed is this entry (Seed::Entry) or that kept insights from it.
    #[serde(default)]
    pub seed_entry: Option<EntryId>,
}
```

## G21. One canonical archive call and the Trash view

**Needed by.** `A` / ⋯ Archive, the Archived and Trash views, Restore, and the Undo lines (studio-ui.md §4.2, §8.2).

**What exists.** Archiving can be done two ways (`patch_entry { archived: Some(true) }` and `delete_entry(DeleteMode::Archive)`), and nothing says which; `EntrySummary` has no trash date, so "Deleted for good after Jan 15" cannot be shown.

**Proposal.**
- **Archive** is `patch_entry { archived: Some(true / false) }` only. `DeleteMode::Archive` is deprecated (kept for compatibility, documented as equivalent).
- **Trash** is `delete_entry(SoftDelete)`; **restore from Trash** is `delete_entry(Restore)` (it restores only from Trash).
- Add `#[serde(default)] pub trashed_at: Option<Timestamp>` to `EntrySummary`; the purge date is `trashed_at + 30 days` (the purge rule of DESIGN §5). The UI formats it with G9.
- `EntryQuery.archived: Visibility::Only` and `trashed: Visibility::Only` drive the two views (covered).

## G22. Tag completion

**Needed by.** Tag editor (studio-ui.md §4.2).

```rust
pub trait CoreApi {
    /// Existing tags that start with (or contain a word starting with) `prefix`, most used first. Names only, no counts
    /// (the UI never shows them).
    fn complete_tags(&self, prefix: String, limit: u32) -> Pending<Vec<String>>;
}
```

## G23. Edit a note's text

**Needed by.** In-place editing (studio-ui.md §4.2): the text the user typed must become current at once and must not be replaced by an automatic rewrite moments later.

**What exists.** `edit_original(id, text) -> u32` appends a user-authored original; the headline stays `Auto`, so the pipeline's Refine stage for the new original version can replace the user's words with a rewrite, and marking it reviewed is a second call.

```rust
pub trait CoreApi {
    /// Atomically: append original v(n+1) (author User), set headline = Original, set reviewed_at, and skip the Refine
    /// stage for this version (Analyze, Sources and Related still run). Emits EntryUpdated. Resolves with the summary.
    fn edit_text(&self, id: EntryId, text: String) -> Pending<EntrySummary>;
}
```

## G24. Structured waiting reasons

**Needed by.** Dialogue marker rows (studio-ui.md §4.7) and the honest estimate of DESIGN §6.3.

**What exists.** `DialogueEvent::Waiting { dialogue, reason: String }` ("Loading qwen3.5:9b…", "Queued"): free text the UI cannot map to copy, an estimate or the ForeignModel Alert.

```rust
pub enum WaitKind {
    LoadingModel { model: String },
    /// Prefill of a long history before the first token; estimate from DESIGN §6.3.
    Thinking { estimate_s: Option<u32> },
    Queued,
    LoadingDeep { estimate_s: u32 },
    /// Another app's model is in the way and the user declined (or allow_evict_foreign is false); nothing was sent.
    ForeignModel { model: String },
}
pub enum DialogueEvent {
    // `reason` stays for logs; `kind` is new with #[serde(default)] (None from old cores).
    Waiting { dialogue: DialogueId, reason: String, #[serde(default)] kind: Option<WaitKind> },
    // ...
}
```

## G25. Calibration that never asks

**Needed by.** Welcome and the first start after the Primary model is installed (studio-ui.md §4.9): calibration must happen without a dialog, but `calibrate()` goes through the foreign-model gate, which may ask a question (DESIGN §7.4).

```rust
pub trait CoreApi {
    /// Runs calibration only if it needs no question: when measuring would unload another app's model, it does nothing
    /// and resolves with Ok(None). Never raises CoreEvent::Question. Settings then shows "Not measured yet" with
    /// "Measure now", which calls calibrate() (gated, may ask).
    fn calibrate_automatic(&self) -> Pending<Option<CalibrationResult>>;
}
```

## G26. Mark the whole Inbox as reviewed

**Needed by.** The Inbox sub-row's context menu and the palette command "Mark all as reviewed", with an Undo line ("Inbox cleared · Undo").

```rust
pub trait CoreApi {
    /// Sets reviewed_at on every entry currently in the Inbox; resolves with their ids (for Undo).
    fn mark_inbox_reviewed(&self) -> Pending<Vec<EntryId>>;
    /// Sets or clears reviewed_at on these entries in one transaction (Undo of the above, or bulk use later).
    fn set_reviewed(&self, ids: Vec<EntryId>, reviewed: bool) -> Pending<u32>;
}
```

## G27. Benchmark one installed model

**Needed by.** The model advisor behind "Change model…" (studio-ui.md §4.8): "Benchmark" per installed model.

**What exists.** `calibrate()` measures the configured Primary only.

```rust
pub trait CoreApi {
    /// Measures `name` like calibrate() (gated: may ask before unloading another app's model) without making it the
    /// Primary. The result is stored per model in MachineFacts.
    fn benchmark_model(&self, name: String) -> Pending<CalibrationResult>;
}
```

## G28. Clear model requests and logs

**Needed by.** Settings > Privacy: "Recent model requests (for troubleshooting): Keep / Clear" and "Logs: Show / Clear" (DESIGN §11 says `llm_audit` and the logs can be cleared or disabled in Settings, but there is no call).

```rust
pub trait CoreApi {
    /// Deletes every llm_audit row (the 500-row ring).
    fn clear_llm_audit(&self) -> Pending<()>;
    /// Deletes rotated log files and truncates the current one.
    fn clear_logs(&self) -> Pending<()>;
}
// cb-types settings.rs (Settings has no privacy group; the Privacy page edits network fields)
pub struct NetworkSettings { /* ... */ #[serde(default = "yes")] pub keep_llm_audit: bool }
```

"Show" logs is `NoticeAction::RevealPath` / the existing reveal of the log folder (covered).
