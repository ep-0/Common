//! Entries of the commonplace book: captures, originals, refinements, analysis, summaries, queries and collections.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::docs::InsertKind;
use crate::faith::FaithReport;
use crate::ids::{CollectionId, DialogueId, DocId, EntryId, RefinementId, Timestamp, TurnId};
use crate::resource::{AttributionStatus, QuoteAttribution, RankedResource, SourceId};
use crate::status::StageView;

/// What kind of note an entry is. Declaration order is the `kind` sort order (`EntrySort::Kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Thought,
    Quote,
    Excerpt,
    Question,
    Observation,
    Reference,
    Insight,
}

impl EntryKind {
    /// Every variant, in the order of the `entries.kind` CHECK list.
    pub const ALL: [EntryKind; 7] = [
        EntryKind::Thought,
        EntryKind::Quote,
        EntryKind::Excerpt,
        EntryKind::Question,
        EntryKind::Observation,
        EntryKind::Reference,
        EntryKind::Insight,
    ];

    /// Quote and Excerpt are verbatim kinds: they are glossed, never rephrased, and inserted from the original.
    #[must_use]
    pub fn is_verbatim(self) -> bool {
        matches!(self, EntryKind::Quote | EntryKind::Excerpt)
    }
}

/// Who set a field. When merging, User > Heuristic > Model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    User,
    Heuristic,
    Model,
}

impl Provenance {
    /// Every variant, in the order of the `*_prov` CHECK lists.
    pub const ALL: [Provenance; 3] = [Provenance::User, Provenance::Heuristic, Provenance::Model];

    /// Merge precedence: a higher value wins (User 2, Heuristic 1, Model 0).
    #[must_use]
    pub fn precedence(self) -> u8 {
        match self {
            Provenance::User => 2,
            Provenance::Heuristic => 1,
            Provenance::Model => 0,
        }
    }

    /// True when a value with this provenance may replace one with provenance `other` (User > Heuristic > Model;
    /// equal provenance may replace).
    #[must_use]
    pub fn may_replace(self, other: Provenance) -> bool {
        self.precedence() >= other.precedence()
    }
}

/// Where a capture came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EntryOrigin {
    QuickCapture,
    GlobalHotkey,
    Clipboard,
    /// A selection captured from an essay; `start..end` is a byte range in the document at capture time.
    EssaySelection {
        doc: DocId,
        start: usize,
        end: usize,
    },
    /// Harvested or kept from a dialogue.
    Dialogue {
        dialogue: DialogueId,
        turns: Vec<TurnId>,
    },
    Import {
        format: String,
    },
    /// Written about a chapter or an idea of the lessons for a book.
    Lesson {
        place: crate::LessonPlace,
    },
}

/// The essay paragraph that was open when a capture was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureContext {
    pub doc: DocId,
    pub paragraph: u32,
    pub doc_title: String,
}

/// A new note as typed by the user (CaptureBar, hotkey, selection, import).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    /// Minted by the caller (CaptureBar); `capture()` and journal replay are idempotent by it, so a retry after an
    /// error never duplicates.
    pub id: EntryId,
    /// Verbatim: becomes original v1.
    pub text: String,
    pub origin: EntryOrigin,
    pub kind_hint: Option<(EntryKind, Provenance)>,
    /// From the capture grammar (user-stated).
    pub author: Option<String>,
    pub work: Option<String>,
    pub locator: Option<String>,
    pub user_source: Option<String>,
    pub tags: Vec<String>,
    pub private: bool,
    pub enrich: bool,
    pub context: Option<CaptureContext>,
}

/// Who wrote an original version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAuthor {
    User,
    Model { model: String },
}

/// One immutable, append-only version of an entry's own text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OriginalText {
    pub version: u32,
    pub text: String,
    pub author: TextAuthor,
    pub created_at: Timestamp,
}

/// Rewrite styles. Clarify runs automatically; the others are on demand. Minimal is used only for the retry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefineStyle {
    Minimal,
    Clarify,
    Concise,
    Formal,
    Aphorism,
    Expand,
}

impl RefineStyle {
    /// Every variant, in the order of the `refinements.style` CHECK list.
    pub const ALL: [RefineStyle; 6] = [
        RefineStyle::Minimal,
        RefineStyle::Clarify,
        RefineStyle::Concise,
        RefineStyle::Formal,
        RefineStyle::Aphorism,
        RefineStyle::Expand,
    ];

    /// Aphorisms never exceed this many words, whatever the ratio allows.
    pub const APHORISM_MAX_WORDS: usize = 25;

    /// Word-ratio bounds (rewrite words / original words) enforced by the faithfulness gate:
    /// Clarify (0.6, 1.6), up to 3.0 when the original has fewer than 8 words; Minimal (0.8, 1.25); Concise (0.4, 1.0);
    /// Formal (0.7, 1.5); Aphorism (0.15, 0.8) capped at 25 words (the upper bound shrinks to 25 / words, and the
    /// lower bound never exceeds the upper); Expand (1.0, 2.5) with the verifier mandatory.
    #[must_use]
    pub fn ratio_bounds(self, original_words: usize) -> (f32, f32) {
        match self {
            RefineStyle::Minimal => (0.8, 1.25),
            RefineStyle::Clarify if original_words < 8 => (0.6, 3.0),
            RefineStyle::Clarify => (0.6, 1.6),
            RefineStyle::Concise => (0.4, 1.0),
            RefineStyle::Formal => (0.7, 1.5),
            RefineStyle::Aphorism => {
                let words = original_words.max(1) as f32;
                let upper = (Self::APHORISM_MAX_WORDS as f32 / words).min(0.8);
                (upper.min(0.15), upper)
            }
            RefineStyle::Expand => (1.0, 2.5),
        }
    }
}

/// What a refinement is. Stored as `refinements.kind` (+ `style` for rephrases).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefinementKind {
    Rephrase(RefineStyle),
    Gloss,
    UserEdit,
    /// Harvest statement kept beside the author's own words (§8.9).
    Distilled,
}

impl RefinementKind {
    /// The `refinements.kind` column value (`rephrase`, `gloss`, `user_edit`, `distilled`).
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            RefinementKind::Rephrase(_) => "rephrase",
            RefinementKind::Gloss => "gloss",
            RefinementKind::UserEdit => "user_edit",
            RefinementKind::Distilled => "distilled",
        }
    }

    /// The `refinements.style` column value: the style of a rephrase, else None.
    #[must_use]
    pub fn style(self) -> Option<RefineStyle> {
        match self {
            RefinementKind::Rephrase(style) => Some(style),
            _ => None,
        }
    }
}

/// Outcome of the faithfulness gate for a refinement.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefinementStatus {
    Ok,
    Flagged,
    Rejected,
}

impl RefinementStatus {
    /// Every variant, in the order of the `refinements.status` CHECK list.
    pub const ALL: [RefinementStatus; 3] = [
        RefinementStatus::Ok,
        RefinementStatus::Flagged,
        RefinementStatus::Rejected,
    ];
}

/// Which model and prompt produced a piece of text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProvenance {
    pub model: String,
    pub digest: Option<String>,
    pub prompt_id: String,
    pub prompt_version: u32,
}

/// An immutable refinement of one original version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refinement {
    pub id: RefinementId,
    pub entry: EntryId,
    pub original_version: u32,
    pub kind: RefinementKind,
    pub text: String,
    pub provenance: Option<ModelProvenance>,
    pub faith: Option<FaithReport>,
    pub status: RefinementStatus,
    pub created_at: Timestamp,
}

/// Kind of a named entity found by analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind {
    Person,
    Work,
    Concept,
    Place,
    Organization,
    Event,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Entity {
    pub name: String,
    pub kind: EntityKind,
}

/// Subject domains used for retrieval routing (§8.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Domain {
    Philosophy,
    Literature,
    History,
    Religion,
    Psychology,
    Science,
    Technology,
    Politics,
    Economics,
    Art,
    Education,
    Personal,
    Other,
}

/// How an author name came to be attached to a quotation. Model guesses are never an AuthorBasis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorBasis {
    /// Fuzzy-matches (>= 0.85) text in the entry.
    InText,
    UserStated,
    WikiquoteVerified,
    WikidataVerified,
}

impl AuthorBasis {
    /// Every variant, in the order of the `quote_attributions.author_basis` CHECK list.
    pub const ALL: [AuthorBasis; 4] = [
        AuthorBasis::InText,
        AuthorBasis::UserStated,
        AuthorBasis::WikiquoteVerified,
        AuthorBasis::WikidataVerified,
    ];
}

/// A quotation found in an entry by analysis.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteParts {
    /// Always an exact substring of the original.
    pub text: String,
    /// Byte span in the original.
    pub span: Option<(usize, usize)>,
    pub author: Option<String>,
    pub work: Option<String>,
    pub locator: Option<String>,
    /// None => author is None.
    pub author_basis: Option<AuthorBasis>,
    /// Model guess: a search hint for provenance only, never shown as attribution.
    pub author_hint: Option<String>,
}

/// The validated result of the analyze stage for one original version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Analysis {
    pub original_version: u32,
    pub language: String,
    pub kind: EntryKind,
    pub title: String,
    pub quote: Option<QuoteParts>,
    pub entities: Vec<Entity>,
    pub tags: Vec<String>,
    pub domains: Vec<Domain>,
    pub keyword_queries: Vec<String>,
    pub semantic_query: String,
    /// True when the deterministic fallback produced it.
    pub degraded: bool,
    pub provenance: ModelProvenance,
}

/// Enrichment status of an entry as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryStatus {
    New,
    Enriching,
    Ready,
    Partial,
    Failed,
    Waiting,
}

impl EntryStatus {
    /// Every variant, in the order of the `entries.status` CHECK list.
    pub const ALL: [EntryStatus; 6] = [
        EntryStatus::New,
        EntryStatus::Enriching,
        EntryStatus::Ready,
        EntryStatus::Partial,
        EntryStatus::Failed,
        EntryStatus::Waiting,
    ];

    /// Position in `EntrySort::Status` ascending order: failed, partial, waiting, enriching, new, ready.
    #[must_use]
    pub fn sort_rank(self) -> u8 {
        match self {
            EntryStatus::Failed => 0,
            EntryStatus::Partial => 1,
            EntryStatus::Waiting => 2,
            EntryStatus::Enriching => 3,
            EntryStatus::New => 4,
            EntryStatus::Ready => 5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TagView {
    pub name: String,
    pub provenance: Provenance,
}

/// One row of the Book list (Cards and Table).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntrySummary {
    pub id: EntryId,
    pub kind: EntryKind,
    pub title: String,
    pub display_text: String,
    pub showing_refinement: bool,
    pub tags: Vec<TagView>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub status: EntryStatus,
    pub pinned: bool,
    pub archived: bool,
    pub private: bool,
    pub placed_in_docs: u32,
    pub saved_resources: u32,
    /// Suggested + saved: the "·N src" figure and `EntrySort::Sources`.
    pub resources: u32,
    pub attribution: Option<AttributionStatus>,
    pub flagged: bool,
    pub starred: bool,
    pub insight_kind: Option<crate::dialogue::InsightKind>,
    pub author: Option<String>,
    pub last_seen_at: Option<Timestamp>,
    /// `entries.cite_key`: assigned at first insert, never changed.
    pub cite_key: String,
    /// `reviewed_at IS NULL`.
    pub in_inbox: bool,
}

/// Every value of `entry_links.kind` (§5.1). `derived_from` = harvested insight -> its seed; supports/contradicts/
/// elaborates/answers = manual typed links (P1); the first five are written by cb-semantic, the user and near-dup handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Semantic,
    Lexical,
    Manual,
    Dialogue,
    Duplicate,
    DerivedFrom,
    Supports,
    Contradicts,
    Elaborates,
    Answers,
}

impl LinkKind {
    /// Every variant, in the order of the `entry_links.kind` CHECK list.
    pub const ALL: [LinkKind; 10] = [
        LinkKind::Semantic,
        LinkKind::Lexical,
        LinkKind::Manual,
        LinkKind::Dialogue,
        LinkKind::Duplicate,
        LinkKind::DerivedFrom,
        LinkKind::Supports,
        LinkKind::Contradicts,
        LinkKind::Elaborates,
        LinkKind::Answers,
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RelatedEntry {
    pub id: EntryId,
    pub title: String,
    pub excerpt: String,
    pub score: f32,
    pub kind: LinkKind,
}

/// A document the entry is used in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub doc: DocId,
    pub doc_title: String,
    pub kind: InsertKind,
}

/// Where a note is from, in the words of the person: who said it, in which work, and the place in it. For a web page the
/// work is its title and the place its address; an address alone stands in `work`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatedSource {
    pub author: Option<String>,
    pub work: Option<String>,
    pub place: Option<String>,
}

impl StatedSource {
    /// Without blank parts and the space around them.
    #[must_use]
    pub fn tidy(self) -> StatedSource {
        let tidy = |part: Option<String>| part.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
        StatedSource { author: tidy(self.author), work: tidy(self.work), place: tidy(self.place) }
    }

    /// `Seneca, Letters, 13`; `None` when nothing is said.
    #[must_use]
    pub fn in_words(&self) -> Option<String> {
        let parts: Vec<&str> = [&self.author, &self.work, &self.place].into_iter().flatten().map(String::as_str).collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// Everything the entry page shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntryDetail {
    pub summary: EntrySummary,
    pub originals: Vec<OriginalText>,
    pub refinements: Vec<Refinement>,
    pub analysis: Option<Analysis>,
    pub resources: Vec<RankedResource>,
    pub attribution: Option<QuoteAttribution>,
    pub related: Vec<RelatedEntry>,
    pub stages: Vec<StageView>,
    pub origin: EntryOrigin,
    pub user_source: Option<String>,
    /// The same, in its parts, when they are known.
    #[serde(default)]
    pub source: StatedSource,
    pub placements: Vec<Placement>,
    pub headline: HeadlinePref,
    pub near_duplicates: Vec<NearDuplicate>,
    /// "Sent to the internet".
    pub sent_to_internet: Vec<QueryLogEntry>,
}

/// A user edit of entry metadata. Any `Some(_)` field (and `reviewed: Some(true)`) also sets `reviewed_at`, so the
/// entry leaves the Inbox; `reviewed: Some(false)` puts it back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryPatch {
    pub title: Option<String>,
    pub kind: Option<EntryKind>,
    pub tags_add: Vec<String>,
    pub tags_remove: Vec<String>,
    /// `Some(None)` clears the source; `None` leaves it unchanged.
    #[serde(
        deserialize_with = "crate::serde_util::double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub user_source: Option<Option<String>>,
    /// The source in its parts; also writes `user_source`. Blank parts are unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<StatedSource>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
    pub private: Option<bool>,
    pub starred: Option<bool>,
    pub reviewed: Option<bool>,
}

/// `is:homeless` / `is:housed` filter on usage in documents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementFilter {
    #[default]
    Any,
    Homeless,
    Placed,
}

/// One variant per sortable Table column and per `sort:` key (§4.2). Ties always break on `entries.seq DESC`. Entries
/// with no value for the key (no tags, no author) sort LAST in both directions. Kind sorts in declaration order of
/// `EntryKind`; Status sorts failed, partial, waiting, enriching, new, ready (`EntryStatus::sort_rank`); Relevance
/// without query text falls back to Created.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntrySort {
    #[default]
    Created,
    /// "Recently touched".
    Updated,
    /// bm25.
    Relevance,
    /// Casefolded.
    Title,
    Kind,
    /// Alphabetically first tag.
    Tags,
    /// Found, else stated author, casefolded.
    Author,
    /// `EntrySummary::resources`.
    Sources,
    /// `placed_in_docs`.
    Used,
    Status,
    /// `last_seen_at`; never-seen entries count as oldest.
    Stale,
}

impl EntrySort {
    /// Every variant, in declaration order.
    pub const ALL: [EntrySort; 11] = [
        EntrySort::Created,
        EntrySort::Updated,
        EntrySort::Relevance,
        EntrySort::Title,
        EntrySort::Kind,
        EntrySort::Tags,
        EntrySort::Author,
        EntrySort::Sources,
        EntrySort::Used,
        EntrySort::Status,
        EntrySort::Stale,
    ];

    /// Desc for Created, Updated, Relevance, Sources and Used; Asc otherwise.
    #[must_use]
    pub fn default_dir(self) -> SortDir {
        match self {
            EntrySort::Created
            | EntrySort::Updated
            | EntrySort::Relevance
            | EntrySort::Sources
            | EntrySort::Used => SortDir::Desc,
            EntrySort::Title
            | EntrySort::Kind
            | EntrySort::Tags
            | EntrySort::Author
            | EntrySort::Status
            | EntrySort::Stale => SortDir::Asc,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDir {
    Asc,
    #[default]
    Desc,
}

impl SortDir {
    /// The other direction.
    #[must_use]
    pub fn flipped(self) -> SortDir {
        match self {
            SortDir::Asc => SortDir::Desc,
            SortDir::Desc => SortDir::Asc,
        }
    }
}

/// Whether archived or trashed entries are part of a query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    #[default]
    Exclude,
    Include,
    Only,
}

/// `in:<folio>` is parsed as Name (parse_query stays pure); the store resolves it case-insensitively, and an unknown
/// name matches nothing (the chip says "no folio named ...").
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionRef {
    Id(CollectionId),
    Name(String),
}

/// A Book query (built by `cb_text::query::parse_query` or the UI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryQuery {
    /// Raw words; sanitized by `cb_store::fts`.
    pub text: Option<String>,
    pub kinds: Vec<EntryKind>,
    pub tags_all: Vec<String>,
    pub tags_none: Vec<String>,
    pub author: Option<String>,
    pub collection: Option<CollectionRef>,
    pub source: Option<SourceId>,
    pub statuses: Vec<EntryStatus>,
    pub placement: PlacementFilter,
    pub created: Option<(Timestamp, Timestamp)>,
    pub attribution: Option<AttributionStatus>,
    pub flagged_only: bool,
    pub starred: Option<bool>,
    pub private: Option<bool>,
    pub untagged: bool,
    /// Only `reviewed_at IS NULL`.
    pub inbox: bool,
    pub has_sources: Option<bool>,
    /// Any `entry_links` row in either direction, kind != duplicate.
    pub has_links: Option<bool>,
    /// `is:archived` = Only.
    pub archived: Visibility,
    /// `is:trashed` = Only: the Trash view.
    pub trashed: Visibility,
    pub sort: EntrySort,
    pub dir: SortDir,
    pub offset: u32,
    pub limit: u32,
}

impl EntryQuery {
    /// Page size of a default query.
    pub const DEFAULT_LIMIT: u32 = 100;
}

impl Default for EntryQuery {
    /// Everything that is neither archived nor trashed, newest first, first page.
    fn default() -> Self {
        Self {
            text: None,
            kinds: Vec::new(),
            tags_all: Vec::new(),
            tags_none: Vec::new(),
            author: None,
            collection: None,
            source: None,
            statuses: Vec::new(),
            placement: PlacementFilter::Any,
            created: None,
            attribution: None,
            flagged_only: false,
            starred: None,
            private: None,
            untagged: false,
            inbox: false,
            has_sources: None,
            has_links: None,
            archived: Visibility::Exclude,
            trashed: Visibility::Exclude,
            sort: EntrySort::Created,
            dir: SortDir::Desc,
            offset: 0,
            limit: Self::DEFAULT_LIMIT,
        }
    }
}

/// One page of a larger result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: u64,
    pub offset: u32,
}

impl<T> Page<T> {
    /// A page with no items and a total of 0.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            total: 0,
            offset: 0,
        }
    }
}

/// Facet counts for the current query.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facets {
    pub kinds: Vec<(EntryKind, u32)>,
    pub tags: Vec<(String, u32)>,
    pub authors: Vec<(String, u32)>,
    pub statuses: Vec<(EntryStatus, u32)>,
    pub homeless: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode {
    Archive,
    SoftDelete,
    Restore,
}

/// Which text leads on the entry page; sticky per entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadlinePref {
    /// Refined when its status is ok.
    #[default]
    Auto,
    Original,
    Refinement(RefinementId),
}

/// The CaptureBar draft (`capture\draft.json`). `pending_id` is set after a failed keep and kept while the text is
/// unchanged, so a retry (even after a restart) reuses it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCapture {
    pub text: String,
    pub kind: Option<EntryKind>,
    pub private: bool,
    pub context: Option<CaptureContext>,
    pub pending_id: Option<EntryId>,
    /// The reading it is about.
    #[serde(default)]
    pub source: Option<crate::NoteSource>,
    /// What came into it from another program.
    #[serde(default)]
    pub passage: Option<crate::Passage>,
    /// The chapter or idea it is about.
    #[serde(default)]
    pub lesson: Option<crate::LessonPlace>,
    pub updated_at: Timestamp,
}

/// Why a query left the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryTrigger {
    Enrichment,
    UserSearch,
    InstantWikipedia,
    Provenance,
}

impl QueryTrigger {
    /// Every variant, in the order of the `query_log.trigger` CHECK list.
    pub const ALL: [QueryTrigger; 4] = [
        QueryTrigger::Enrichment,
        QueryTrigger::UserSearch,
        QueryTrigger::InstantWikipedia,
        QueryTrigger::Provenance,
    ];
}

/// One outgoing query ("Sent to the internet").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryLogEntry {
    pub source: SourceId,
    pub query: String,
    pub trigger: QueryTrigger,
    pub sent_at: Timestamp,
    pub results: Option<u32>,
    pub from_cache: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NearDuplicate {
    pub other: EntryId,
    pub score: f32,
    pub exact_text: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionView {
    pub id: CollectionId,
    pub name: String,
    pub kind: CollectionKind,
    pub count: u32,
}

/// A note set aside for an essay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AsideNote {
    pub entry: EntrySummary,
    /// It is in the text of the essay already.
    pub in_text: bool,
}

/// The notes set aside for an essay, in the order of the person.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Folio {
    /// `None` until the first note is set aside.
    pub id: Option<CollectionId>,
    pub notes: Vec<AsideNote>,
}

/// A collection: hand-ordered, a saved query, or the implicit folio of an essay. Serialized with a `"type"` tag whose
/// value is the `collections.kind` column value.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CollectionKind {
    Manual,
    Smart { query: String },
    Folio { doc: DocId },
}

impl CollectionKind {
    /// One value per variant, in the order of the `collections.kind` CHECK list. The payloads are placeholders (an
    /// empty query, the nil DocId); only the variant (`tag()`) is meaningful.
    pub const ALL: [CollectionKind; 3] = [
        CollectionKind::Manual,
        CollectionKind::Smart {
            query: String::new(),
        },
        CollectionKind::Folio {
            doc: DocId(Uuid::nil()),
        },
    ];

    /// The `collections.kind` column value (`manual`, `smart`, `folio`).
    #[must_use]
    pub fn tag(&self) -> &'static str {
        match self {
            CollectionKind::Manual => "manual",
            CollectionKind::Smart { .. } => "smart",
            CollectionKind::Folio { .. } => "folio",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{assert_db_strings, round_trip, ts};

    #[test]
    fn entry_kind_all_matches_db() {
        for k in EntryKind::ALL {
            // No wildcard: adding a variant breaks this test until ALL and the expected list are updated.
            match k {
                EntryKind::Thought
                | EntryKind::Quote
                | EntryKind::Excerpt
                | EntryKind::Question
                | EntryKind::Observation
                | EntryKind::Reference
                | EntryKind::Insight => {}
            }
        }
        assert_db_strings(
            &EntryKind::ALL,
            &[
                "thought",
                "quote",
                "excerpt",
                "question",
                "observation",
                "reference",
                "insight",
            ],
        );
        // Kind sorts in declaration order.
        let mut sorted = EntryKind::ALL;
        sorted.sort();
        assert_eq!(sorted, EntryKind::ALL);
    }

    #[test]
    fn verbatim_kinds() {
        let verbatim: Vec<EntryKind> = EntryKind::ALL
            .into_iter()
            .filter(|k| k.is_verbatim())
            .collect();
        assert_eq!(verbatim, [EntryKind::Quote, EntryKind::Excerpt]);
    }

    #[test]
    fn provenance_all_and_precedence() {
        for p in Provenance::ALL {
            match p {
                Provenance::User | Provenance::Heuristic | Provenance::Model => {}
            }
        }
        assert_db_strings(&Provenance::ALL, &["user", "heuristic", "model"]);
        assert!(Provenance::User.may_replace(Provenance::Heuristic));
        assert!(Provenance::Heuristic.may_replace(Provenance::Model));
        assert!(Provenance::Model.may_replace(Provenance::Model));
        assert!(!Provenance::Model.may_replace(Provenance::Heuristic));
        assert!(!Provenance::Heuristic.may_replace(Provenance::User));
    }

    #[test]
    fn refine_style_all_matches_db() {
        for s in RefineStyle::ALL {
            match s {
                RefineStyle::Minimal
                | RefineStyle::Clarify
                | RefineStyle::Concise
                | RefineStyle::Formal
                | RefineStyle::Aphorism
                | RefineStyle::Expand => {}
            }
        }
        assert_db_strings(
            &RefineStyle::ALL,
            &[
                "minimal", "clarify", "concise", "formal", "aphorism", "expand",
            ],
        );
    }

    #[test]
    fn ratio_bounds_table() {
        assert_eq!(RefineStyle::Clarify.ratio_bounds(20), (0.6, 1.6));
        assert_eq!(RefineStyle::Clarify.ratio_bounds(8), (0.6, 1.6));
        assert_eq!(RefineStyle::Clarify.ratio_bounds(7), (0.6, 3.0));
        assert_eq!(RefineStyle::Clarify.ratio_bounds(0), (0.6, 3.0));
        assert_eq!(RefineStyle::Minimal.ratio_bounds(20), (0.8, 1.25));
        assert_eq!(RefineStyle::Concise.ratio_bounds(20), (0.4, 1.0));
        assert_eq!(RefineStyle::Formal.ratio_bounds(20), (0.7, 1.5));
        assert_eq!(RefineStyle::Expand.ratio_bounds(20), (1.0, 2.5));
        // Aphorism: (0.15, 0.8) while 0.8 * words <= 25 ...
        assert_eq!(RefineStyle::Aphorism.ratio_bounds(20), (0.15, 0.8));
        // ... then the 25-word cap takes over, and the lower bound never exceeds the upper.
        let (lo, hi) = RefineStyle::Aphorism.ratio_bounds(100);
        assert!((hi - 0.25).abs() < 1e-6 && (lo - 0.15).abs() < 1e-6);
        let (lo, hi) = RefineStyle::Aphorism.ratio_bounds(500);
        assert!((hi - 0.05).abs() < 1e-6 && lo <= hi);
        assert!(RefineStyle::Aphorism.ratio_bounds(0).1 <= 0.8);
        for style in RefineStyle::ALL {
            for words in [0, 1, 7, 8, 31, 100, 1000] {
                let (lo, hi) = style.ratio_bounds(words);
                assert!(
                    lo > 0.0 && lo <= hi,
                    "{style:?} at {words} words: ({lo}, {hi})"
                );
            }
        }
    }

    #[test]
    fn refinement_kind_tags_and_serde() {
        assert_eq!(
            RefinementKind::Rephrase(RefineStyle::Clarify).tag(),
            "rephrase"
        );
        assert_eq!(
            RefinementKind::Rephrase(RefineStyle::Clarify).style(),
            Some(RefineStyle::Clarify)
        );
        assert_eq!(RefinementKind::Gloss.tag(), "gloss");
        assert_eq!(RefinementKind::UserEdit.tag(), "user_edit");
        assert_eq!(RefinementKind::Distilled.tag(), "distilled");
        assert_eq!(RefinementKind::Distilled.style(), None);
        let json = round_trip(&RefinementKind::Rephrase(RefineStyle::Aphorism));
        assert_eq!(json, serde_json::json!({"rephrase": "aphorism"}));
        assert_eq!(
            round_trip(&RefinementKind::UserEdit),
            serde_json::json!("user_edit")
        );
    }

    #[test]
    fn refinement_status_all_matches_db() {
        for s in RefinementStatus::ALL {
            match s {
                RefinementStatus::Ok | RefinementStatus::Flagged | RefinementStatus::Rejected => {}
            }
        }
        assert_db_strings(&RefinementStatus::ALL, &["ok", "flagged", "rejected"]);
    }

    #[test]
    fn author_basis_all_matches_db() {
        for b in AuthorBasis::ALL {
            match b {
                AuthorBasis::InText
                | AuthorBasis::UserStated
                | AuthorBasis::WikiquoteVerified
                | AuthorBasis::WikidataVerified => {}
            }
        }
        assert_db_strings(
            &AuthorBasis::ALL,
            &[
                "in_text",
                "user_stated",
                "wikiquote_verified",
                "wikidata_verified",
            ],
        );
    }

    #[test]
    fn entry_status_all_matches_db_and_sort_rank() {
        for s in EntryStatus::ALL {
            match s {
                EntryStatus::New
                | EntryStatus::Enriching
                | EntryStatus::Ready
                | EntryStatus::Partial
                | EntryStatus::Failed
                | EntryStatus::Waiting => {}
            }
        }
        assert_db_strings(
            &EntryStatus::ALL,
            &["new", "enriching", "ready", "partial", "failed", "waiting"],
        );
        let mut by_rank = EntryStatus::ALL;
        by_rank.sort_by_key(|s| s.sort_rank());
        assert_eq!(
            by_rank,
            [
                EntryStatus::Failed,
                EntryStatus::Partial,
                EntryStatus::Waiting,
                EntryStatus::Enriching,
                EntryStatus::New,
                EntryStatus::Ready
            ]
        );
    }

    #[test]
    fn link_kind_all_matches_db() {
        for k in LinkKind::ALL {
            match k {
                LinkKind::Semantic
                | LinkKind::Lexical
                | LinkKind::Manual
                | LinkKind::Dialogue
                | LinkKind::Duplicate
                | LinkKind::DerivedFrom
                | LinkKind::Supports
                | LinkKind::Contradicts
                | LinkKind::Elaborates
                | LinkKind::Answers => {}
            }
        }
        assert_db_strings(
            &LinkKind::ALL,
            &[
                "semantic",
                "lexical",
                "manual",
                "dialogue",
                "duplicate",
                "derived_from",
                "supports",
                "contradicts",
                "elaborates",
                "answers",
            ],
        );
    }

    #[test]
    fn query_trigger_all_matches_db() {
        for t in QueryTrigger::ALL {
            match t {
                QueryTrigger::Enrichment
                | QueryTrigger::UserSearch
                | QueryTrigger::InstantWikipedia
                | QueryTrigger::Provenance => {}
            }
        }
        assert_db_strings(
            &QueryTrigger::ALL,
            &[
                "enrichment",
                "user_search",
                "instant_wikipedia",
                "provenance",
            ],
        );
    }

    #[test]
    fn collection_kind_all_matches_db() {
        for k in &CollectionKind::ALL {
            match k {
                CollectionKind::Manual
                | CollectionKind::Smart { .. }
                | CollectionKind::Folio { .. } => {}
            }
        }
        let tags: Vec<&str> = CollectionKind::ALL
            .iter()
            .map(CollectionKind::tag)
            .collect();
        assert_eq!(tags, ["manual", "smart", "folio"]);
        for k in &CollectionKind::ALL {
            let json = round_trip(k);
            assert_eq!(json["type"], k.tag());
        }
        let folio = CollectionKind::Folio { doc: DocId::new() };
        assert_eq!(round_trip(&folio)["type"], "folio");
    }

    #[test]
    fn entry_sort_default_dir_table() {
        let expected = [
            (EntrySort::Created, SortDir::Desc),
            (EntrySort::Updated, SortDir::Desc),
            (EntrySort::Relevance, SortDir::Desc),
            (EntrySort::Title, SortDir::Asc),
            (EntrySort::Kind, SortDir::Asc),
            (EntrySort::Tags, SortDir::Asc),
            (EntrySort::Author, SortDir::Asc),
            (EntrySort::Sources, SortDir::Desc),
            (EntrySort::Used, SortDir::Desc),
            (EntrySort::Status, SortDir::Asc),
            (EntrySort::Stale, SortDir::Asc),
        ];
        assert_eq!(expected.len(), EntrySort::ALL.len());
        for ((sort, dir), listed) in expected.into_iter().zip(EntrySort::ALL) {
            assert_eq!(sort, listed);
            assert_eq!(sort.default_dir(), dir, "{sort:?}");
        }
        assert_eq!(SortDir::Asc.flipped(), SortDir::Desc);
        assert_eq!(SortDir::Desc.flipped(), SortDir::Asc);
    }

    #[test]
    fn entry_origin_uses_type_tag() {
        let doc = DocId::new();
        let json = round_trip(&EntryOrigin::EssaySelection {
            doc,
            start: 3,
            end: 9,
        });
        assert_eq!(
            json,
            serde_json::json!({"type": "essay_selection", "doc": doc.to_string(), "start": 3, "end": 9})
        );
        assert_eq!(
            round_trip(&EntryOrigin::QuickCapture),
            serde_json::json!({"type": "quick_capture"})
        );
        round_trip(&EntryOrigin::Dialogue {
            dialogue: DialogueId::new(),
            turns: vec![TurnId::new()],
        });
        round_trip(&EntryOrigin::Import {
            format: "kindle".into(),
        });
    }

    #[test]
    fn entry_patch_distinguishes_absent_null_and_value() {
        let absent: EntryPatch = serde_json::from_str("{}").expect("parse");
        assert_eq!(absent, EntryPatch::default());
        let cleared: EntryPatch = serde_json::from_str(r#"{"user_source": null}"#).expect("parse");
        assert_eq!(cleared.user_source, Some(None));
        let set: EntryPatch =
            serde_json::from_str(r#"{"user_source": "Meditations"}"#).expect("parse");
        assert_eq!(set.user_source, Some(Some("Meditations".into())));
        for p in [absent, cleared, set] {
            round_trip(&p);
        }
    }

    #[test]
    fn entry_query_default_and_partial_json() {
        let q = EntryQuery::default();
        assert_eq!(q.sort, EntrySort::Created);
        assert_eq!(q.dir, SortDir::Desc);
        assert_eq!(q.archived, Visibility::Exclude);
        assert_eq!(q.trashed, Visibility::Exclude);
        assert_eq!(q.limit, EntryQuery::DEFAULT_LIMIT);
        round_trip(&q);
        let partial: EntryQuery =
            serde_json::from_str(r#"{"text": "virtue", "sort": "stale"}"#).expect("parse");
        assert_eq!(partial.text.as_deref(), Some("virtue"));
        assert_eq!(partial.sort, EntrySort::Stale);
        assert_eq!(partial.limit, EntryQuery::DEFAULT_LIMIT);
        let full = EntryQuery {
            text: Some("x".into()),
            kinds: vec![EntryKind::Quote],
            collection: Some(CollectionRef::Name("Essay one".into())),
            source: Some(SourceId::Sep),
            statuses: vec![EntryStatus::Failed],
            placement: PlacementFilter::Homeless,
            created: Some((ts("2026-01-01T00:00:00Z"), ts("2026-02-01T00:00:00Z"))),
            attribution: Some(AttributionStatus::Misattributed),
            has_links: Some(true),
            trashed: Visibility::Only,
            ..EntryQuery::default()
        };
        round_trip(&full);
        round_trip(&CollectionRef::Id(CollectionId::new()));
    }

    #[test]
    fn headline_pref_serde() {
        assert_eq!(round_trip(&HeadlinePref::Auto), serde_json::json!("auto"));
        assert_eq!(
            round_trip(&HeadlinePref::Original),
            serde_json::json!("original")
        );
        let id = RefinementId::new();
        assert_eq!(
            round_trip(&HeadlinePref::Refinement(id)),
            serde_json::json!({"refinement": id.to_string()})
        );
    }

    #[test]
    fn page_empty() {
        let p: Page<EntryId> = Page::empty();
        assert!(p.items.is_empty());
        assert_eq!(p.total, 0);
        round_trip(&p);
    }
}
