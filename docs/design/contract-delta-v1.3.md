# Contract delta v1.3: core changes for the Studio UI and the WYSIWYG editor

**Status:** v1, 2026-12-16. Not applied.

**Applied by:** wave-B unit `b-contract-delta` (docs/design/ui-plan.md §6.3), after two things have happened:
1. the core build is complete (cb-core implemented, conformance green against FakeCore and cb-core);
2. `b-merge` has moved the UI crates into the root workspace.

**Process.** This document is the change request under the contracts.md process. Each step in §5 updates
`docs/contracts.md` for its items and appends to its change log, and each step leaves `cargo build`, `cargo clippy -D
warnings` and `cargo test --workspace` green.

**Sources:**
- docs/design/studio-api-gaps.md, gaps G1–G28 (the needs and the first proposals);
- docs/design/richtext-editor.md §12.5 (R1 heading map, R2 block-quote text);
- the current code in `crates/` as of 2026-12-16 (read only).

Where this document differs from studio-api-gaps.md, this document wins. The differences:
- G1 is stored in a new column, because the `headline` CHECK constraint forbids `original_version:N`.
- G27 uses the existing `benchmark`.
- G8 has a persistence rule.
- G10 defines what a block is.
- `DialogueQuery` gets a `Default`.

## 1. Rules

1. Every new field on a serialized type has `#[serde(default)]`, so files, journals and wire data written before v1.3
   still deserialize.
2. No enum gets `#[non_exhaustive]`. New variants must fail to compile at every exhaustive match, so each site is
   handled on purpose. (The wave-A UI crates keep their matches on `SearchHitKind`, `InsertTarget`, `HeadlinePref` and
   `ThemeChoice` exhaustive for the same reason.)
3. New `CoreApi` methods have no default bodies. FakeCore and cb-core both implement every one, and conformance covers
   them.
4. No `#[deprecated]` attributes. `-D warnings` would fail on the remaining internal uses. A deprecation is
   documentation plus a CI text check in the UI crates.
5. Nothing here sends network traffic or loads a model that the current contract would not. This is DESIGN §0.3 and
   §0.6. Readiness (G3) and offers (G4) are passive.

## 2. Classes

| Class | Meaning | Who must change code |
|---|---|---|
| **A: additive** | New types, functions, impls or modules. Nothing existing changes. | nobody |
| **B: wire-compatible, source-breaking** | New `CoreApi` methods; new fields with `#[serde(default)]`; new enum variants; new nullable store columns. Old JSON and old databases still load. | every implementor (FakeCore, cb-core), every struct-literal site of the changed type, every exhaustive match |
| **C: semantic** | A changed type, default, output text or meaning. A file or database migration, or test updates, are needed. | the owners listed per item |

## 3. Summary

| Item | Change | Crates | Class | Step |
|---|---|---|---|---|
| R1 | `HeadingStyle`; `DocMeta.heading_map`; `documents.heading_map`; `CoreApi::set_heading_map` | cb-types, cb-store, cb-api, cb-core | A + B | D1, D2, D3, D4 |
| R2 | `format_insert(BlockQuote)` attribution is an em-dash paragraph, not a list item (FakeCore; cb-docs already does it) | cb-api (fake, conformance), DESIGN F4 | C | D7 |
| G1 | `VersionRef`, `VersionKind`, `EntryVersionView`; `HeadlinePref::OriginalVersion(u32)`; `entries.headline_version`; `entry_versions`, `restore_version` | cb-types, cb-store, cb-api, cb-core | A + B | D1, D3, D4 |
| G2 | `EntryDetail.capture_context`; `entries.capture_doc`, `capture_doc_title`, `capture_paragraph` | cb-types, cb-store, cb-core | B | D2, D3, D5 |
| G3 | `ModelReadiness`, `RoleStatus`; `SystemStatus.roles` (passive) | cb-types, cb-api, cb-core | A + B | D1, D2, D5 |
| G4 | `ModelOffer`; `CoreApi::model_offers` (static table) | cb-types, cb-llm, cb-api, cb-core | A + B | D1, D4 |
| G5 | `SessionState.first_run_step` (optional) | cb-types, cb-settings | B | D2 |
| G6 | covered (`query_entries { inbox: true, limit: 1 }.total`) | — | — | — |
| G7 | `DialogueQuery.about_doc` | cb-types, cb-store, cb-api, cb-core | B | D2, D5 |
| G8 | `CoreApi::dialogue_book_notes` | cb-api, cb-dialogue, cb-core | B | D4 |
| G9 | `cb_text::time` module | cb-text | A | D1 |
| G10 | `SearchHitKind::{Dialogue, Resource}`; `SearchHit.detail`, `SearchHit.at`; `DocPosition` | cb-types, cb-store, cb-api, cb-core | A + B | D1, D2, D3, D5 |
| G11 | covered | — | — | — |
| G12 | `DocMeta.status`; `documents.status` | cb-types, cb-store, cb-docs, cb-core | B | D2, D3, D5 |
| G13 | `ModeInfo`; `dialogue_modes`, `recommended_mode` | cb-types, cb-api, cb-core | A + B | D1, D4 |
| G14 | `SystemStatus.entries_in_progress` | cb-types, cb-api, cb-core | B | D2, D5 |
| G15 | `InsertTarget::Source(ResourceId)`; TTL cache; `record_insertion` without an entry | cb-types, cb-api, cb-core | B + C | D3, D5 |
| G16 | `ThemeChoice::StudioDark` (default); `MotionPref` + `motion_pref_compat`; `EditorSettings.zoom`, font default; `SessionState` Studio fields; `TabState.kind` "book"; settings v2 and session v2 migrations | cb-types, cb-settings | A + B + C | D1, D2, D3, D6 |
| G17, G18 | covered | — | — | — |
| G19 | `CoreApi::export_dialogue` | cb-api, cb-docs, cb-core | B | D4 |
| G20 | `DialogueQuery.seed_entry` | cb-types, cb-store, cb-api, cb-core | B | D2, D5 |
| G21 | Archive = `patch_entry { archived }`; trash and restore = `delete_entry(SoftDelete / Restore)`; `DeleteMode::Archive` deprecated (documentation); `EntrySummary.trashed_at` | cb-types, cb-store, cb-api, cb-core | B + C | D2, D7 |
| G22 | `CoreApi::complete_tags` | cb-api, cb-store, cb-core | B | D4 |
| G23 | `CoreApi::edit_text` | cb-api, cb-core | B | D4 |
| G24 | `WaitKind`; `DialogueEvent::Waiting.kind` | cb-types, cb-api, cb-dialogue, cb-core | A + B | D1, D2, D5 |
| G25 | `CoreApi::calibrate_automatic` | cb-api, cb-core | B | D4 |
| G26 | `CoreApi::mark_inbox_reviewed`, `set_reviewed` | cb-api, cb-store, cb-core | B | D4 |
| G27 | covered by the existing `CoreApi::benchmark(model)`; adds `MachineFacts.benchmarks` (results kept per model) | cb-types, cb-llm, cb-api, cb-core | B | D2, D5 |
| G28 | `CoreApi::clear_llm_audit`, `clear_logs`; `NetworkSettings.keep_llm_audit` | cb-types, cb-api, cb-core | B | D2, D4, D5 |

## 4. Changes

Signatures are exact. Doc comments are normative. "FakeCore" means `crates/cb-api/src/fake/**`; "conformance" means
`crates/cb-api/src/conformance/cases.rs`, which runs against FakeCore and cb-core.

### R1. Heading map per document

```rust
// cb-types docs.rs (D1)
/// How an essay's Markdown headings map to paragraph styles (richtext-editor.md D4). TitleFirst: `#` is the Title and
/// `##`–`####` are Heading 1–3. Plain: `#`–`###` are Heading 1–3 and there is no Title.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadingStyle { TitleFirst, Plain }

// cb-types docs.rs DocMeta (D2)
pub struct DocMeta {
    // ... existing fields ...
    /// The heading map the editor stored for this document; None until it is first stored (the editor detects one).
    #[serde(default)]
    pub heading_map: Option<HeadingStyle>,
}

// cb-api CoreApi (D4)
/// Stores the document's heading map (documents.heading_map). The editor calls it after detecting the map on the
/// first open and after "Use a title". Does not touch the file. Emits no event. Unknown doc: Err (retryable: false).
fn set_heading_map(&self, doc: DocId, style: HeadingStyle) -> Pending<()>;
```

**Store (D3).**
```sql
ALTER TABLE documents ADD COLUMN heading_map TEXT CHECK (heading_map IN ('title_first','plain'));
```
Every `DocMeta` that core returns carries this column: `open_doc`, `new_doc`, `recent_docs`, `save_doc` results and
`DocMoved`.

**FakeCore** keeps the value per document.

**Conformance:**
- `set_heading_map` then `open_doc` returns the stored value.
- The value survives a rename (`rename_path`) and a move.
- An unknown DocId fails with `retryable: false`.

### R2. Block-quote insert text

`format_insert(target, InsertFormat::BlockQuote, style)` returns:
1. the quote, each line prefixed `> ` (an empty line becomes a bare `>`);
2. then a line holding only `>`;
3. then one attribution paragraph, `> — {attribution} [@{key}]`, or `> — [@{key}]` when there is no attribution.

The dash is U+2014 followed by one space. For example:

```
> We suffer more often in imagination than in reality.
>
> — Seneca, *Moral Letters* 13 [@seneca-letters-13]
```

The real core already produces this text through `cb_docs::cite::quote_block` (crates/cb-docs/src/cite.rs:83). FakeCore
does not: `crates/cb-api/src/fake/entries.rs` `entry_payload` (about line 1042) writes `"\n> - {a} [@{key}]"`. That is a
bulleted list nested in the quote, and the editor would draw a bullet.

**Changes (D7):**
- FakeCore `entry_payload` builds the attribution as above, through a local copy of the `quote_block` rule (cb-api
  must not depend on cb-docs).
- `crates/cb-api/tests/fake_entries.rs` (about line 477): `last.starts_with("> - ")` becomes
  `last.starts_with("> \u{2014} ")`, and the line before the last is `">"`.
- The conformance case `format_insert_every_format` (cases.rs about line 218) additionally requires:
  - the last line starts with `"> \u{2014} "` and ends with `"[@{key}]"`;
  - the second-to-last line is exactly `">"`;
  - no line starts with `"> - "`.
- DESIGN.md F4, the Enter / Alt+1 row (line 95), becomes: "Block quote with attribution and a Pandoc key: `> ...` then
  `>` and `> — Seneca, *Moral Letters* 13 [@seneca-letters-13]`".

Class C: output text changes. The UI reads either form, because cb-richtext parses the legacy form as a list inside the
quote.

### G1. Versions of an entry

```rust
// cb-types entry.rs (D1)
/// Identifies one version of an entry's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VersionRef {
    Original { version: u32 },
    Refinement { id: RefinementId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VersionKind {
    /// Original v1, as captured.
    AsCaptured,
    /// A later original version (edit_original / edit_text), or a RefinementKind::UserEdit refinement. `author` is
    /// copied from OriginalText.author, so a model-written original is never shown as the user's.
    UserEdit { author: TextAuthor },
    /// A RefinementKind::Rephrase(_) refinement with status Ok. `model` from Refinement.provenance.
    AiRewrite { model: String },
    /// A RefinementKind::Rephrase(_) refinement with status Flagged: never shown automatically, listed as "AI rewrite
    /// (not used)", restorable on purpose.
    AiRewriteNotUsed { model: String },
    /// A harvest statement kept beside the author's own words (RefinementKind::Distilled).
    Distilled { model: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntryVersionView {
    pub version: VersionRef,
    pub kind: VersionKind,
    pub text: String,
    pub created_at: Timestamp,
    /// Exactly one version in a list is current: the text the entry shows everywhere (EntrySummary.display_text).
    pub is_current: bool,
    /// False for versions that cannot become current (a refinement of a superseded original).
    pub restorable: bool,
}

// cb-types entry.rs HeadlinePref (D3): new variant, serde "original_version"
pub enum HeadlinePref {
    #[default] Auto,
    Original,
    Refinement(RefinementId),
    /// A specific older original version. Set only by restore_version; edit_original / edit_text reset the headline to
    /// Original.
    OriginalVersion(u32),
}

// cb-api CoreApi (D4)
/// Every version of the entry's own text, newest first: all originals (OriginalText rows) and the refinements with
/// kind Rephrase(_), UserEdit or Distilled and status Ok or Flagged. Never included: Rejected refinements, glosses
/// (RefinementKind::Gloss), analysis metadata. For verbatim kinds (Quote, Excerpt) only originals are listed.
/// An unknown or purged entry is Err (retryable: false), never an empty list.
fn entry_versions(&self, id: EntryId) -> Pending<Vec<EntryVersionView>>;
/// Makes `v` current by moving the headline pointer. Nothing is appended, deleted or overwritten, and no pipeline
/// stage runs:
/// - latest original -> Original
/// - older original vN -> OriginalVersion(N)
/// - refinement (Ok or Flagged) -> Refinement(id)
/// Also sets reviewed_at. Emits CoreEvent::EntryUpdated. Resolves with the new summary. Err (retryable: false), with
/// nothing changed, when `v` is not restorable, is a gloss or a Rejected refinement, or is a refinement of a Quote or
/// Excerpt.
fn restore_version(&self, id: EntryId, v: VersionRef) -> Pending<EntrySummary>;
```

`VersionRef::Refinement` is a struct variant (`{ id }`), not the tuple variant of studio-api-gaps.md, because serde's
internally tagged enums cannot hold a newtype around a non-map value.

**Store (D3).**
```sql
ALTER TABLE entries ADD COLUMN headline_version INTEGER;   -- NULL unless headline = 'original' names an older version
```
Under the existing `CHECK (headline IN ('auto','original','refinement'))`:
- `OriginalVersion(N)` is stored as `headline = 'original'` with `headline_version = N`;
- `Original` is stored as `headline = 'original'` with `headline_version = NULL`.

No CHECK change is needed, and old rows keep their meaning. The display rule (`display_refinement` and the FTS text)
uses the version's text when `headline_version` is set.

**Match sites:**
- FakeCore `entries.rs`: the headline resolver (about lines 950–966), `set_headline` (about 517) and `entry_payload`
  `OwnWords` (about 1060);
- `crates/cb-types/src/entry.rs`: the round-trip test;
- cb-store `repo/entries.rs`: headline mapping, 7 sites;
- conformance `cases.rs`;
- cb-docs `src/export.rs`, 3 sites;
- cb-core.

A Quote or Excerpt never gets a model-text headline under any `HeadlinePref`.

**Conformance:**
- Restoring each kind round-trips through `entry_versions`: `is_current` moves and the list length is unchanged.
- Restoring a Rejected refinement or a gloss fails with `retryable: false`.
- The text of original v1 is byte-identical after any sequence of restores.
- Restoring an older original queues no job.
- A Quote or Excerpt never shows model text, over every `HeadlinePref` and every refinement kind.

### G2. Capture context

```rust
// cb-types entry.rs EntryDetail (D2)
/// The essay that was open when the entry was captured (Capture.context, stored at capture time). `doc_title` is the
/// title then; the UI shows the current title when the DocId still resolves.
#[serde(default)]
pub capture_context: Option<CaptureContext>,
```

**Store (D3).**
```sql
ALTER TABLE entries ADD COLUMN capture_doc BLOB;
ALTER TABLE entries ADD COLUMN capture_doc_title TEXT;
ALTER TABLE entries ADD COLUMN capture_paragraph TEXT;
```

**Behaviour (D5).** These columns are filled in the capture transaction and by journal replay, from the `Capture` JSON
in the journal. Entries captured earlier have `None`.

**FakeCore** copies `Capture.context`.

### G3. Model readiness per role

```rust
// cb-types status.rs (D1)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ModelReadiness {
    /// Host up and the model installed (loading on demand counts as Ready until a job waits for it).
    Ready,
    /// A job is waiting while the model loads.
    Loading,
    Downloading { completed: u64, total: u64 },
    NotInstalled,
    /// HostState is NotInstalled, Unreachable, Probing, Starting or Stopping.
    HostUnavailable,
    Failed { error: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleStatus { pub role: ModelRole, pub model: String, pub readiness: ModelReadiness }

// cb-types status.rs SystemStatus (D2)
/// One row per configured role: Primary, Fast, then Embedding and Deep when enabled.
#[serde(default)]
pub roles: Vec<RoleStatus>,
```

**Behaviour (D5).** Readiness is derived passively, from four sources only:
- `/api/tags` (installed);
- `/api/ps` (resident);
- pull progress (downloading);
- the cb-llm scheduler's own state (a job waiting for a load).

Core never sends a generate or embed request to find out.

**FakeCore** derives it from its scripted host, its inventory and active pulls.

**Conformance:** polling `system_status()` 100 times never records a model load (FakeCore counter).

### G4. Model offers

```rust
// cb-types status.rs (D1)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelOffer {
    pub name: String,
    pub role: ModelRole,
    pub download_bytes: u64,
    /// Free RAM + VRAM the model needs at its default context.
    pub memory_bytes: u64,
    pub installed: bool,
    /// None until the advisor has an opinion; Some(false) comes with `note` ("Needs 12 GB of free memory").
    pub fits_this_pc: Option<bool>,
    pub note: Option<String>,
}

// cb-api CoreApi (D4)
/// The recommended models for each role, with sizes known before download, from cb-llm's static, versioned profile
/// catalogue. Resolves immediately (Pending::ready) and never touches the network.
fn model_offers(&self) -> Pending<Vec<ModelOffer>>;
```

cb-llm adds `download_bytes` and `memory_bytes` to its profile catalogue entries.

**Conformance:** the call resolves without any HTTP request (FakeOllama counter) and while offline.

### G5. Welcome step (optional)

`SessionState.first_run_step: Option<u8>` with `#[serde(default)]` (D2): the Welcome step the user left, 1 to 3.

### G7, G20. Dialogue filters

```rust
// cb-types dialogue.rs (D1: Default impl; D2: fields)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueQuery {
    pub text: Option<String>,
    pub include_archived: bool,
    pub offset: u32,
    pub limit: u32,
    /// Only dialogues whose seed is a selection of this document (Seed::Selection { doc, .. }) or an entry captured
    /// while writing it (entries.capture_doc).
    #[serde(default)]
    pub about_doc: Option<DocId>,
    /// Only dialogues whose seed is this entry (Seed::Entry) or that kept insights from it.
    #[serde(default)]
    pub seed_entry: Option<EntryId>,
}
impl DialogueQuery { pub const DEFAULT_LIMIT: u32 = 50; }
impl Default for DialogueQuery {   // text None, include_archived false, offset 0, limit DEFAULT_LIMIT, filters None
    fn default() -> Self;
}
```

Both filters combine with AND.

**Behaviour (D5):** cb-store's dialogue query and FakeCore `dialogue.rs` `list_dialogues` (about line 465) apply the
filters.

**Conformance:** each filter on its own, both together, and both with `include_archived`.

### G8. Notes the model reads

```rust
// cb-api CoreApi (D4)
/// The Common Book entries included as background in the most recent turn's prompt, most relevant first; empty when
/// use_book is off or no turn has run. Call after TurnFinished or when DialogueEvent::Context arrives.
fn dialogue_book_notes(&self, id: DialogueId) -> Pending<Vec<EntrySummary>>;
```

**Persistence (D4).** cb-dialogue writes the packed entry ids into the assistant turn's `metrics` JSON as `book_entries`.
This needs no schema change, and the list survives a restart. Entries deleted since then are left out.

**FakeCore** records the entries its scripted prompt packs.

### G9. Dates (cb-text, D1)

```rust
// crates/cb-text/src/time.rs (new; jiff only)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DateGroup { Today, ThisWeek, Earlier }
/// "now" < 1 min, "Nm ago" < 1 h, "Nh ago" today, "Yesterday", weekday ("Sun") within 6 days, "Dec 10" this year,
/// "Dec 10, 2025" before. `now` carries the local time zone.
pub fn relative_date(t: Timestamp, now: &jiff::Zoned) -> String;
/// "Edited 2 minutes ago", "Edited yesterday".
pub fn relative_phrase(t: Timestamp, now: &jiff::Zoned) -> String;
/// "Today, 10:42", "Yesterday, 18:05", "Dec 10, 10:42"; 12- or 24-hour.
pub fn short_datetime(t: Timestamp, now: &jiff::Zoned, hour12: bool) -> String;
/// ISO weeks (Monday first); "This week" = earlier this week, not today.
pub fn date_group(t: Timestamp, now: &jiff::Zoned) -> DateGroup;
```

The test table matches `cb_ui_kit::time` (wave A), which b-shell then replaces with a re-export.

### G10. Search hits

```rust
// cb-types docs.rs (D1)
/// Where a Doc hit is. `heading`: 0-based index of the heading in document order (None before the first heading);
/// `slug` checks it. `block_in_section`: 0-based index of the top-level Markdown block after that heading (a list,
/// a block quote or a table counts as one block). `char_offset`: char offset of the match in that block's plain text
/// (cb_text::md plain-text rules; list items joined by "\n").
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DocPosition { pub heading: Option<u32>, pub slug: Option<String>, pub block_in_section: u32, pub char_offset: u32 }

// cb-types docs.rs SearchHitKind (D3)
pub enum SearchHitKind {
    Entry(EntryId),
    Doc(DocId),
    Turn { dialogue: DialogueId, turn: TurnId },
    /// A dialogue matched by its title.
    Dialogue(DialogueId),
    /// A saved or suggested source attached to an entry.
    Resource { entry: EntryId, resource: ResourceId },
}

// cb-types docs.rs SearchHit (D2)
/// One secondary line: the essay section heading for Doc, "Graver · 2007 · Book" for Resource, the author for quotes.
#[serde(default)]
pub detail: Option<String>,
#[serde(default)]
pub at: Option<DocPosition>,
```

**Behaviour (D5).** `search_everything` returns the new kinds and fills `detail` and `at` (cb-store `repo/search.rs`,
FakeCore `search_everything` at about line 920).

**Conformance:**
- A dialogue title, a resource title and an essay section each produce their kind.
- `at` locates the match. A cb-text test computes the position on the six-essay corpus, and cb-ui-editor's
  `scroll_to_target` test uses the same expectations.

### G12. Essay status

```rust
// cb-types docs.rs DocMeta (D2)
/// Front-matter `status:` value ("draft", "final", ...) when present.
#[serde(default)]
pub status: Option<String>,
```

**Store (D3).**
```sql
ALTER TABLE documents ADD COLUMN status TEXT;
```

**Behaviour (D5).** cb-docs reads the front-matter `status:` on open and on save, and core stores it.

### G13. Dialogue modes

```rust
// cb-types dialogue.rs (D1)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeInfo { pub mode: DialogueMode, pub name: String, pub blurb: String, pub phases: Vec<String> }

// cb-api CoreApi (D4)
/// Static table from cb_prompts::dialogue::spec, in menu order. Resolves immediately (Pending::ready).
fn dialogue_modes(&self) -> Pending<Vec<ModeInfo>>;
/// cb_prompts' recommended_mode for this seed (kind and selection length). Resolves immediately.
fn recommended_mode(&self, seed: Seed) -> Pending<DialogueMode>;
```

**Conformance:** every `DialogueMode` appears exactly once, and `recommended_mode` is deterministic.

### G14. Entries in progress

```rust
// cb-types status.rs SystemStatus (D2)
/// Entries with at least one stage queued or running (refine, analyze, sources, related).
#[serde(default)]
pub entries_in_progress: u32,
```

**Behaviour (D5):** the job queue counts distinct entries.

### G15. Citing a found source

```rust
// cb-types docs.rs InsertTarget (D3)
pub enum InsertTarget {
    Entry(EntryId),
    Resource { entry: EntryId, resource: ResourceId },
    /// A source returned by find_sources_for_text. Core stores it on first use and assigns its cite key. Accepts
    /// CitationKey, Footnote and Link only.
    Source(ResourceId),
}
```

**Behaviour (D5):**
- **Lifetime.** Ids from `find_sources_for_text` live in a TTL cache: 30 minutes after last use, and for the whole life
  of the stream.
- **Errors.** An unknown or expired id gives `Err(CoreError { title: "This source is no longer available. Search
  again.", retryable: false, .. })`. Any other format is an Err.
- **Recording.** `record_insertion(doc, payload)` with a `Source` target records the citation against the document only:
  there is no `entry_insertions` row, and the resource's `cited_in` gains the doc.

**Match sites:** FakeCore `format_insert` (about line 781) and `record_insertion` (about 839), the `docs.rs` round-trip
test, cb-core, and cb-ui-editor (the `b-essay` arm).

**Conformance:**
- Cite a fresh source.
- An expired id returns the error copy.
- `record_insertion` without an entry leaves no `entry_insertions` row.

### G16. Settings and session (cb-types, cb-settings)

```rust
// cb-types settings.rs (D1)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionPref { #[default] System, Reduce, Allow }

/// Accepts the v1 boolean (true -> Reduce, false -> System) and the v2 strings.
pub fn motion_pref_compat<'de, D: serde::Deserializer<'de>>(d: D) -> Result<MotionPref, D::Error>;
// body: #[derive(Deserialize)] #[serde(untagged)] enum Compat { Bool(bool), Pref(MotionPref) } and the mapping above

// ThemeChoice (D3 adds the variant; D6 makes it the default)
pub enum ThemeChoice { #[default] StudioDark, Paper, Ink, Sepia, Contrast, System }

// UiSettings (D6, class C: type change, JSON-compatible)
pub struct UiSettings {
    pub theme: ThemeChoice,
    pub ui_scale: f32,
    #[serde(deserialize_with = "motion_pref_compat")]
    pub reduce_motion: MotionPref,
    pub caret_blink: bool,
}

// EditorSettings (D2 adds zoom; D6 changes the default font)
pub struct EditorSettings {
    /// "Source Serif 4" (bundled by the UI); was "Georgia".
    pub font_family: String,
    // ... existing fields ...
    /// Default page zoom for new windows, 0.8..=2.0; default 1.0.
    pub zoom: f32,
}

// SessionState (D2: fields; D6: session migration)
pub struct SessionState {
    // ... existing fields; library_visible, margin_visible, margin_segment are kept for one version and unused ...
    pub sidebar_collapsed: bool,        // default false
    pub right_panel_visible: bool,      // default true
    /// "related" | "sources" | "discuss"; default "related".
    pub inspector_segment: String,
    pub book_detail_visible: bool,      // default true
    pub first_run_step: Option<u8>,     // G5; default None
}

// TabState: doc comment only (A): kind is `essay` | `book` | `entry` | `dialogue` | `settings`; `book` and
// `settings` are singletons; `book`'s target is the BookViewState JSON (cb-ui-kit), `settings`' the section.
```

`SessionState`, `EditorSettings` and `UiSettings` already have container `#[serde(default)]` and manual `Default`
impls. The impls gain the new fields.

**Validation (cb-settings).**
- `editor.zoom` must be in `0.8..=2.0`.
- `inspector_segment` must be one of the three names; an unknown value falls back to "related" on load.

**Settings v2 (D6).** `SETTINGS_VERSION` becomes 2, and `migrations.rs` gains `step_1_to_2`:
- `ui.theme`: any value → `"studio_dark"`. The other themes are not drawn in the Studio UI, and their variants stay so
  that old files parse.
- `ui.reduce_motion`: `true` → `"reduce"`, `false` → `"system"`.
- `editor.font_family`: `"Georgia"` → `"Source Serif 4"`, only when it equals the v1 default.
- `editor.zoom`: added, 1.0.

**Compatibility.**
- `SettingsOp::Set { pointer: "/ui/reduce_motion", value: true }` keeps working through `motion_pref_compat`. This is
  the cb-settings `edit.rs` test at about line 355.
- A v2 file opened by a v1 build is read-only (the existing newer-version rule).

**Session v2 (D6).** `SESSION_VERSION` becomes 2, and `step_1_to_2` sets:
- `sidebar_collapsed = !library_visible`;
- `right_panel_visible = margin_visible`;
- `inspector_segment = margin_segment` when it names a segment, else `"related"`;
- `book_detail_visible = true`.

**Fixtures:** `crates/cb-settings/tests/fixtures/settings.v0.json` keeps loading and migrating. Add `settings.v1.json`
and `session.v1.json` fixtures.

**Match sites:**
- `ThemeChoice::` in `cb-types settings.rs`, and in cb-settings `edit.rs`, `migrations.rs` and
  `tests/it/settings_file.rs`;
- `reduce_motion` in cb-settings `edit.rs` (4 sites) and `tests/review_adversarial.rs`;
- `SessionState {` in cb-settings `store.rs` (2), `tests/it/session.rs` (2) and cb-types `settings.rs` (4).

### G19. Export a dialogue

```rust
// cb-api CoreApi (D4)
/// Writes the transcript (seed, turns with speaker names, kept insights; never hidden thinking) to `dest` in `fmt`,
/// through the same writers as export_doc. Overwrites `dest` atomically.
fn export_dialogue(&self, id: DialogueId, fmt: ExportFormat, dest: PathBuf) -> Pending<()>;
```

**Conformance:** a Markdown export contains every turn's visible text and no thinking text.

### G21. Archive and trash

**Documentation (D7, class C).**
- **Archive** is `patch_entry { archived: Some(true / false) }` only.
- `DeleteMode::Archive` is deprecated. Its doc comment says "equivalent to `patch_entry { archived: Some(true) }`; the
  UI never sends it". No `#[deprecated]` attribute (§1 rule 4). The UI's `ui_rules` / `check-dag` text check bans the
  string.
- **Trash** is `delete_entry(SoftDelete)`.
- **Restore** is `delete_entry(Restore)`: it clears `deleted_at` only and never changes `archived`. Restoring an entry
  that is not in Trash is Ok and does nothing.

```rust
// cb-types entry.rs EntrySummary (D2)
/// When the entry was moved to Trash (entries.deleted_at); the purge date is trashed_at + 30 days (DESIGN §5).
#[serde(default)]
pub trashed_at: Option<Timestamp>,
```

**Conformance:**
- Archive then Restore leaves the entry archived.
- Trash then Restore leaves `trashed_at` as None.
- An Archived entry that is also trashed shows in the Trash view (`trashed: Only`) and not in the Archived view.

### G22. Tag completion

```rust
// cb-api CoreApi (D4)
/// Existing tags that start with `prefix` or contain a word that starts with it (case-insensitive), most used first,
/// then by name. Names only. `limit` is capped at 50. An empty prefix returns the most used tags.
fn complete_tags(&self, prefix: String, limit: u32) -> Pending<Vec<String>>;
```

### G23. Edit a note's text

```rust
// cb-api CoreApi (D4)
/// Atomically: append original v(n+1) (author User), set headline = Original, set reviewed_at, and skip the Refine
/// stage for this version (Analyze, Sources and Related still run). Emits EntryUpdated. Resolves with the summary.
/// For Quote and Excerpt the text is the new verbatim original (no refinement exists to skip).
fn edit_text(&self, id: EntryId, text: String) -> Pending<EntrySummary>;
```

**Conformance:**
- `display_text` equals the new text at once, and again after the pipeline goes idle (FakeCore stage script).
- `entry_versions` lists it as `UserEdit { author: User }`, current.

### G24. Waiting kinds

```rust
// cb-types dialogue.rs or events.rs, next to DialogueEvent (D1)
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WaitKind {
    LoadingModel { model: String },
    /// Prefill of a long history before the first token (estimate per DESIGN §6.3).
    Thinking { estimate_s: Option<u32> },
    Queued,
    LoadingDeep { estimate_s: u32 },
    /// Another app's model is in the way and the user declined (or allow_evict_foreign is false); nothing was sent.
    ForeignModel { model: String },
}

// cb-types events.rs (D2)
pub enum DialogueEvent {
    /// `reason` stays for logs.
    Waiting { dialogue: DialogueId, reason: String, #[serde(default)] kind: Option<WaitKind> },
    // ...
}
```

**Behaviour (D5):** cb-dialogue and cb-core emit a `kind` for every Waiting event. FakeCore's scripted waits carry kinds.

**Match sites:** `DialogueEvent::Waiting {` in cb-types `events.rs`, FakeCore `dialogue.rs`, cb-dialogue and cb-core.

### G25. Calibration that never asks

```rust
// cb-api CoreApi (D4)
/// Runs calibration only if it needs no question: when measuring would unload another app's model it does nothing
/// and resolves Ok(None). Never raises CoreEvent::Question. Stores the result like calibrate().
fn calibrate_automatic(&self) -> Pending<Option<CalibrationResult>>;
```

**Conformance (FakeOllama):**
- With a foreign model resident: `Ok(None)` and no Question.
- Otherwise: `Some(result)`, stored in `machine_facts()`.

### G26. Mark the Inbox reviewed

```rust
// cb-api CoreApi (D4)
/// Sets reviewed_at on every entry currently in the Inbox, in one transaction; resolves with their ids (for Undo).
/// Emits EntryUpdated for each.
fn mark_inbox_reviewed(&self) -> Pending<Vec<EntryId>>;
/// Sets (true) or clears (false) reviewed_at on these entries in one transaction; resolves with the number changed.
/// Unknown or deleted ids are skipped.
fn set_reviewed(&self, ids: Vec<EntryId>, reviewed: bool) -> Pending<u32>;
```

**Conformance:** mark all, then `set_reviewed(ids, false)`, gives the same Inbox (ids and order).

### G27. Benchmark results per model

`CoreApi::benchmark(&self, model: String) -> Pending<CalibrationResult>` exists (DESIGN §4.16) and covers "Benchmark".
The addition:

```rust
// cb-types status.rs MachineFacts (D2)
/// The newest benchmark result per model (benchmark()), at most 16, newest first. app_meta key machine.benchmarks.
#[serde(default)]
pub benchmarks: Vec<CalibrationResult>,
```

**Behaviour (D5):** `benchmark(model)` replaces that model's entry and persists it. `machine_facts()` returns the list.

**Match sites:** `MachineFacts {` in cb-llm `profiles.rs` (4 sites) and cb-types `status.rs` (2).

### G28. Model requests and logs

```rust
// cb-api CoreApi (D4)
/// Deletes every llm_audit row.
fn clear_llm_audit(&self) -> Pending<()>;
/// Deletes rotated log files and truncates the current one.
fn clear_logs(&self) -> Pending<()>;

// cb-types settings.rs NetworkSettings (D2)
/// Keep the last 500 model requests for troubleshooting (llm_audit). When false nothing new is written. Default true.
pub keep_llm_audit: bool,
```

`NetworkSettings` has container `#[serde(default)]` and a manual `Default`, which gains `keep_llm_audit: true`.

**Behaviour (D5):** the cb-llm audit writer checks the flag.

**Conformance:** after `clear_llm_audit`, the audit is empty. With the flag false, a generate writes no row.

## 5. Application order

Each step lists what it changes. Before a step begins, re-grep every listed site, because cb-core was still being built
when this list was taken. Each step ends green:
1. `cargo build --workspace --all-targets`;
2. `cargo clippy --workspace --all-targets -- -D warnings`;
3. `cargo test --workspace`;
4. `cargo xtask check-contracts`.

| Step | Class | What | Files |
|---|---|---|---|
| D1 | A | New types: `HeadingStyle`, `VersionRef`, `VersionKind`, `EntryVersionView`, `ModelReadiness`, `RoleStatus`, `ModelOffer`, `ModeInfo`, `DocPosition`, `WaitKind`, `MotionPref` + `motion_pref_compat` (not yet used), `DialogueQuery::DEFAULT_LIMIT` + `impl Default` (both new filter fields arrive in D2). Also the `cb_text::time` module with tests, and the `TabState` doc comment | cb-types `src/{docs,entry,status,dialogue,events,settings,lib}.rs`; cb-text `src/{time,lib}.rs`, `tests/time.rs` |
| D2 | B | New fields with `#[serde(default)]`: `DocMeta.{heading_map, status}`, `EntryDetail.capture_context`, `EntrySummary.trashed_at`, `SystemStatus.{roles, entries_in_progress}`, `SearchHit.{detail, at}`, `DialogueQuery.{about_doc, seed_entry}`, `DialogueEvent::Waiting.kind`, `MachineFacts.benchmarks`, `NetworkSettings.keep_llm_audit`, `EditorSettings.zoom`, `SessionState.{sidebar_collapsed, right_panel_visible, inspector_segment, book_detail_visible, first_run_step}`. Every literal site gets the field with its empty or default value; behaviour is unchanged | cb-types; FakeCore `fake/{dialogue,entries,sample,library,system}.rs`; cb-api `tests/common/mod.rs`, `tests/fake_dialogue.rs`; cb-store `repo/{shared,entries,search,docs}.rs`, `src/tests/**`, `tests/dialogues.rs`, `tests/schema.rs`; cb-docs `tests/export.rs`; cb-llm `profiles.rs`; cb-settings `store.rs`, `tests/it/session.rs`; cb-dialogue, cb-core; `ui/**` literal sites |
| D3 | B | Enum variants: `HeadlinePref::OriginalVersion`, `SearchHitKind::{Dialogue, Resource}`, `InsertTarget::Source` (until D5: Err with the G15 copy), `ThemeChoice::StudioDark` (not yet the default). Store migration `000N_studio.sql` (next free number) with the five `ALTER TABLE` statements of R1, G1, G2 and G12; repos read and write the new columns; `HEAD` is bumped; the migration test, including the `heading_map` CHECK, is added. Every exhaustive match gets its arm. The UI arms keep wave-A behaviour (b-essay, b-palette and b-shell give them meaning) | cb-types; cb-store `migrations/000N_studio.sql`, `src/migrate.rs`, `repo/{entries,docs,search}.rs`, `src/tests/{schema,entries,docs,search}.rs`; FakeCore `fake/entries.rs`; conformance `cases.rs`; cb-docs `src/export.rs`; cb-core; `ui/**` match sites |
| D4 | B | `CoreApi` methods, 15 of them: `set_heading_map`, `entry_versions`, `restore_version`, `model_offers`, `dialogue_book_notes`, `dialogue_modes`, `recommended_mode`, `export_dialogue`, `complete_tags`, `edit_text`, `calibrate_automatic`, `mark_inbox_reviewed`, `set_reviewed`, `clear_llm_audit`, `clear_logs`. Each is implemented in FakeCore (`fake/core_impl.rs` plus a module) and cb-core, with its conformance cases (§4). Also cb-llm's catalogue sizes (G4) and cb-dialogue's `book_entries` in turn metrics (G8) | cb-api `src/api.rs`, `src/fake/**`, `src/conformance/**`, `tests/**`; cb-core; cb-llm `profiles.rs` / catalogue; cb-dialogue; cb-store `repo/{entries,tags,llm_audit}.rs` |
| D5 | B/C | Behaviour of existing calls: `search_everything` new kinds + `detail` / `at` (G10); dialogue filters (G7, G20); readiness `roles` (G3); `entries_in_progress` (G14); Waiting `kind` (G24); capture-context persistence (G2); front-matter `status` (G12); `InsertTarget::Source` TTL cache + `record_insertion` without an entry (G15); `benchmarks` persistence (G27); `keep_llm_audit` (G28). Each with its conformance cases | cb-core; cb-store; cb-docs; cb-llm; cb-dialogue; FakeCore; conformance |
| D6 | C | Settings v2 and session v2: `ThemeChoice` default StudioDark, `UiSettings.reduce_motion: MotionPref` with `motion_pref_compat`, `EditorSettings.font_family` default "Source Serif 4", `SETTINGS_VERSION = 2` / `SESSION_VERSION = 2` and the `step_1_to_2` migrations, validation of `zoom` and `inspector_segment`, v1 fixtures | cb-types `settings.rs`; cb-settings `src/{migrations,edit,store,validate}.rs`, `tests/**`; FakeCore `fake/settings_edit.rs`; cb-core; `ui/**` (`reduce_motion` readers: cb-ui-kit `init.rs`, cb-ui-settings General) |
| D7 | C | R2 block-quote text in FakeCore + tests + conformance; the G21 documentation, the `DeleteMode::Archive` doc comment and the Restore semantics, with conformance | FakeCore `fake/entries.rs`; cb-api `tests/fake_entries.rs`; conformance `cases.rs`; cb-types `entry.rs`; cb-store `repo/entries.rs` (if Restore currently touches `archived`) |
| D8 | — | Documentation and verification: `docs/contracts.md` complete for v1.3; DESIGN.md F4 line 95 (R2), §4.1 (types), §4.3 (settings v2 defaults), §4.16 (`CoreApi`), §5 (schema columns); the full conformance suite run against FakeCore and cb-core; the UI crates build and pass their tests unchanged in behaviour | docs; no code |

The UI units that turn this delta into features (b-essay, b-shell, b-palette, b-book, b-dialogue, b-settings) start
after D8.

## 6. Known sites (grep of 2026-12-16; re-grep before each step)

| Changed item | Sites |
|---|---|
| `EntrySummary {` | cb-api `fake/{dialogue,entries,sample}.rs`, `tests/common/mod.rs`; cb-docs `tests/export.rs`; cb-store `repo/shared.rs`, `src/tests/mod.rs`; cb-types `entry.rs` |
| `EntryDetail {` | cb-api `fake/{dialogue,entries}.rs`, `fake/sample.rs` (2); cb-docs `tests/export.rs`; cb-store `repo/entries.rs`; cb-types `entry.rs` |
| `SearchHit {` | cb-api `fake/entries.rs` (3); cb-store `repo/search.rs` (3); cb-types `docs.rs` (2). cb-scholar `parse/wikimedia.rs` has its own unrelated `SearchHit` |
| `DocMeta {` | cb-api `fake/library.rs` (2); cb-store `repo/docs.rs`; cb-types `docs.rs` (2) |
| `SystemStatus {` | cb-api `fake/system.rs` (2); cb-types `status.rs` (2) |
| `MachineFacts {` | cb-llm `profiles.rs` (4); cb-types `status.rs` (2) |
| `DialogueQuery {` | cb-api `tests/fake_dialogue.rs` (3); cb-store `tests/dialogues.rs` (2), `tests/schema.rs`; cb-types `dialogue.rs` (2) |
| `SessionState {` | cb-settings `store.rs` (2), `tests/it/session.rs` (2); cb-types `settings.rs` (4) |
| `NetworkSettings {`, `EditorSettings {`, `UiSettings {` | cb-types `settings.rs` (3, 2, 2) |
| `DialogueEvent::Waiting {` | cb-types `events.rs`; FakeCore `fake/dialogue.rs`; cb-dialogue / cb-core when present |
| `HeadlinePref::`, `SearchHitKind::`, `InsertTarget::`, `ThemeChoice::`, `reduce_motion`, `DeleteMode::Archive` | cb-api `conformance/cases.rs` (14), `conformance/support.rs`, `fake/{dialogue,entries (17),sample,settings_edit (3)}.rs`, `tests/{fake_entries,fake_library,fake_system,review_adversarial}.rs`; cb-docs `src/export.rs` (3), `tests/export.rs`; cb-settings `src/edit.rs` (4), `src/migrations.rs`, `tests/fixtures/settings.v0.json`, `tests/it/settings_file.rs` (4), `tests/review_adversarial.rs`; cb-store `src/repo/{docs,entries (7),search (3)}.rs`, `src/tests/{citations,docs,entries,fts_sync,inbox,misc,schema,sorting}.rs`; cb-types `src/{docs (6),entry (3),events,settings (3)}.rs` |
| `"> - "` block-quote text | cb-api `fake/entries.rs` 1042–1043, `tests/fake_entries.rs` 477; DESIGN.md line 95 |
| UI crates (wave A) | the `b-contract-delta` compile fixes: every `DialogueQuery {`, `SessionState {` and `TabState {` literal and every exhaustive match listed in ui-plan.md §1.4 |

## 7. Not changed

- **G6, G11, G17, G18:** covered by the current contract.
- **G27:** `benchmark(model)` exists. Only per-model persistence is added.
- **G5:** only the optional session field.
- **`facets()`:** stays in the contract. The UI crates never call it (CI text check).
