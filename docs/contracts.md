# Common Book: frozen public contracts

This file lists the **frozen public API** of every non-UI crate in the workspace: the signatures of DESIGN.md §4 as
they actually exist in code. Parallel work units build against these signatures, so they do not change silently.

- **Who writes it.** The `scaffold` unit owns this file. The skeleton stage created the header and the cb-types notes
  below; the stub stage fills in one section per crate (every public item, with the `todo!()` stubs it froze). Later,
  `cargo xtask contracts --write` regenerates the listings from the code, and `cargo xtask check-contracts` fails the
  build when a crate's public API (`cb-types`, `cb-api` and every crate's `lib.rs` exports) differs from this file.
- **Changing a contract.** A unit that needs a different signature does not edit the code or this file. It records a
  *contract-change request* in its result; the orchestrator decides, and `scaffold` applies the change here and in the
  code. A change to `cb-api` also needs a FakeCore update by `api-fake` (§13).
- **Additive vs breaking.** Adding a public item that no frozen signature depends on is additive and only needs a note
  in the crate's section. Renaming, removing, or changing a parameter, field, variant, serde string or trait bound is
  breaking and always goes through a contract-change request.
- **Scope of this build.** Only the non-UI crates (`crates/*`, `tools/cb-eval`, `xtask`). The `ui/*` crates and
  `app/common-book` are being redesigned ("Studio" UI with a custom WYSIWYG editor) and get their sections when they
  are created. No crate listed here depends on gpui.
- **Test features.** `cb-api` (`fake`, `conformance`), `cb-llm` (`testing`), `cb-store` (`test-util`) and
  `cb-ollama-host` (`test-util`) each have a self dev-dependency that switches those features on, so
  `cargo test -p <crate>` and `cargo clippy -p <crate> --all-targets` build, lint and run that code (integration tests
  in `tests/` included) without `--features`. Dependents still name the features in their own `[dev-dependencies]`.
  These entries are in `Cargo.lock`; `check-dag` allows a crate in its own `[dev-dependencies]`.

---

## cb-types (complete since the skeleton stage)

`crates/cb-types` implements DESIGN.md §4.1 in full: plain data, no I/O, no `todo!()`. Modules `ids`, `entry`,
`resource`, `faith`, `llm`, `validate`, `status`, `dialogue`, `docs`, `events`, `settings` are public and also glob
re-exported at the crate root (`cb_types::EntryId` = `cb_types::ids::EntryId`). Its dependencies are `serde`,
`serde_json`, `uuid`, `jiff` (the §3.2 DAG also lists `thiserror`, but cb-types defines no error type, so it is not a
dependency).

Listing (written by the integrate stage from the code, so `check-contracts` has a cb-types block like every other
crate): every public item with its derives and serde attributes, bodies and doc comments removed, long constant
values elided. `// T: impl ..` lines name the hand-written trait impls. The private `serde_util::double_option`
helper is what makes the `Option<Option<String>>` fields tell an absent field from `null`.

```rust
// ---- ids.rs (pub mod ids; glob re-exported at the crate root)
pub type Timestamp = jiff::Timestamp;
id!(EntryId, RefinementId, ResourceId, DialogueId, TurnId, DocId, JobId, RunId, CollectionId, QuestionId);
// each: #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
// #[serde(transparent)] pub struct $n(pub Uuid); impl $n { pub fn new() -> Self;
// pub const fn from_uuid(u: Uuid) -> Self; pub const fn as_uuid(self) -> Uuid; }
// impl Display, FromStr<Err = uuid::Error>, From<Uuid> for $n

// ---- entry.rs (pub mod entry; glob re-exported at the crate root)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind { Thought, Quote, Excerpt, Question, Observation, Reference, Insight }
impl EntryKind {
    pub const ALL: [EntryKind; 7];
    pub fn is_verbatim(self) -> bool;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance { User, Heuristic, Model }
impl Provenance {
    pub const ALL: [Provenance; 3];
    pub fn precedence(self) -> u8;
    pub fn may_replace(self, other: Provenance) -> bool;
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EntryOrigin { QuickCapture, GlobalHotkey, Clipboard, EssaySelection { doc: DocId, start: usize,
    end: usize }, Dialogue { dialogue: DialogueId, turns: Vec<TurnId> }, Import { format: String } }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureContext { pub doc: DocId, pub paragraph: u32, pub doc_title: String }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture { pub id: EntryId, pub text: String, pub origin: EntryOrigin,
    pub kind_hint: Option<(EntryKind, Provenance)>, pub author: Option<String>, pub work: Option<String>,
    pub locator: Option<String>, pub user_source: Option<String>, pub tags: Vec<String>, pub private: bool,
    pub enrich: bool, pub context: Option<CaptureContext> }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAuthor { User, Model { model: String } }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OriginalText { pub version: u32, pub text: String, pub author: TextAuthor, pub created_at: Timestamp }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefineStyle { Minimal, Clarify, Concise, Formal, Aphorism, Expand }
impl RefineStyle {
    pub const ALL: [RefineStyle; 6];
    pub const APHORISM_MAX_WORDS: usize = 25;
    pub fn ratio_bounds(self, original_words: usize) -> (f32, f32);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefinementKind { Rephrase(RefineStyle), Gloss, UserEdit, Distilled }
impl RefinementKind {
    pub fn tag(self) -> &'static str;
    pub fn style(self) -> Option<RefineStyle>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefinementStatus { Ok, Flagged, Rejected }
impl RefinementStatus {
    pub const ALL: [RefinementStatus; 3];
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelProvenance { pub model: String, pub digest: Option<String>, pub prompt_id: String,
    pub prompt_version: u32 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refinement { pub id: RefinementId, pub entry: EntryId, pub original_version: u32,
    pub kind: RefinementKind, pub text: String, pub provenance: Option<ModelProvenance>,
    pub faith: Option<FaithReport>, pub status: RefinementStatus, pub created_at: Timestamp }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityKind { Person, Work, Concept, Place, Organization, Event }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Entity { pub name: String, pub kind: EntityKind }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Domain { Philosophy, Literature, History, Religion, Psychology, Science, Technology, Politics, Economics,
    Art, Education, Personal, Other }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorBasis { InText, UserStated, WikiquoteVerified, WikidataVerified }
impl AuthorBasis {
    pub const ALL: [AuthorBasis; 4];
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteParts { pub text: String, pub span: Option<(usize, usize)>, pub author: Option<String>,
    pub work: Option<String>, pub locator: Option<String>, pub author_basis: Option<AuthorBasis>,
    pub author_hint: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Analysis { pub original_version: u32, pub language: String, pub kind: EntryKind, pub title: String,
    pub quote: Option<QuoteParts>, pub entities: Vec<Entity>, pub tags: Vec<String>, pub domains: Vec<Domain>,
    pub keyword_queries: Vec<String>, pub semantic_query: String, pub degraded: bool,
    pub provenance: ModelProvenance }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryStatus { New, Enriching, Ready, Partial, Failed, Waiting }
impl EntryStatus {
    pub const ALL: [EntryStatus; 6];
    pub fn sort_rank(self) -> u8;
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TagView { pub name: String, pub provenance: Provenance }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntrySummary { pub id: EntryId, pub kind: EntryKind, pub title: String, pub display_text: String,
    pub showing_refinement: bool, pub tags: Vec<TagView>, pub created_at: Timestamp, pub updated_at: Timestamp,
    pub status: EntryStatus, pub pinned: bool, pub archived: bool, pub private: bool, pub placed_in_docs: u32,
    pub saved_resources: u32, pub resources: u32, pub attribution: Option<AttributionStatus>, pub flagged: bool,
    pub starred: bool, pub insight_kind: Option<crate::dialogue::InsightKind>, pub author: Option<String>,
    pub last_seen_at: Option<Timestamp>, pub cite_key: String, pub in_inbox: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind { Semantic, Lexical, Manual, Dialogue, Duplicate, DerivedFrom, Supports, Contradicts, Elaborates,
    Answers }
impl LinkKind {
    pub const ALL: [LinkKind; 10];
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RelatedEntry { pub id: EntryId, pub title: String, pub excerpt: String, pub score: f32,
    pub kind: LinkKind }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement { pub doc: DocId, pub doc_title: String, pub kind: InsertKind }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntryDetail { pub summary: EntrySummary, pub originals: Vec<OriginalText>,
    pub refinements: Vec<Refinement>, pub analysis: Option<Analysis>, pub resources: Vec<RankedResource>,
    pub attribution: Option<QuoteAttribution>, pub related: Vec<RelatedEntry>, pub stages: Vec<StageView>,
    pub origin: EntryOrigin, pub user_source: Option<String>, pub placements: Vec<Placement>,
    pub headline: HeadlinePref, pub near_duplicates: Vec<NearDuplicate>, pub sent_to_internet: Vec<QueryLogEntry> }
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryPatch { pub title: Option<String>, pub kind: Option<EntryKind>, pub tags_add: Vec<String>,
    pub tags_remove: Vec<String>,
    #[serde(deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    pub user_source: Option<Option<String>>, pub pinned: Option<bool>, pub archived: Option<bool>,
    pub private: Option<bool>, pub starred: Option<bool>, pub reviewed: Option<bool> }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementFilter { Any, Homeless, Placed }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntrySort { Created, Updated, Relevance, Title, Kind, Tags, Author, Sources, Used, Status, Stale }
impl EntrySort {
    pub const ALL: [EntrySort; 11];
    pub fn default_dir(self) -> SortDir;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDir { Asc, Desc }
impl SortDir {
    pub fn flipped(self) -> SortDir;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility { Exclude, Include, Only }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionRef { Id(CollectionId), Name(String) }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryQuery { pub text: Option<String>, pub kinds: Vec<EntryKind>, pub tags_all: Vec<String>,
    pub tags_none: Vec<String>, pub author: Option<String>, pub collection: Option<CollectionRef>,
    pub source: Option<SourceId>, pub statuses: Vec<EntryStatus>, pub placement: PlacementFilter,
    pub created: Option<(Timestamp, Timestamp)>, pub attribution: Option<AttributionStatus>, pub flagged_only: bool,
    pub starred: Option<bool>, pub private: Option<bool>, pub untagged: bool, pub inbox: bool,
    pub has_sources: Option<bool>, pub has_links: Option<bool>, pub archived: Visibility, pub trashed: Visibility,
    pub sort: EntrySort, pub dir: SortDir, pub offset: u32, pub limit: u32 }
impl EntryQuery {
    pub const DEFAULT_LIMIT: u32 = 100;
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> { pub items: Vec<T>, pub total: u64, pub offset: u32 }
impl<T> Page<T> {
    pub fn empty() -> Self;
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facets { pub kinds: Vec<(EntryKind, u32)>, pub tags: Vec<(String, u32)>, pub authors: Vec<(String, u32)>,
    pub statuses: Vec<(EntryStatus, u32)>, pub homeless: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteMode { Archive, SoftDelete, Restore }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadlinePref { Auto, Original, Refinement(RefinementId) }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftCapture { pub text: String, pub kind: Option<EntryKind>, pub private: bool,
    pub context: Option<CaptureContext>, pub pending_id: Option<EntryId>, pub updated_at: Timestamp }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryTrigger { Enrichment, UserSearch, InstantWikipedia, Provenance }
impl QueryTrigger {
    pub const ALL: [QueryTrigger; 4];
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryLogEntry { pub source: SourceId, pub query: String, pub trigger: QueryTrigger,
    pub sent_at: Timestamp, pub results: Option<u32>, pub from_cache: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NearDuplicate { pub other: EntryId, pub score: f32, pub exact_text: bool }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionView { pub id: CollectionId, pub name: String, pub kind: CollectionKind, pub count: u32 }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CollectionKind { Manual, Smart { query: String }, Folio { doc: DocId } }
impl CollectionKind {
    pub const ALL: [CollectionKind; 3];
    pub fn tag(&self) -> &'static str;
}
// EntryQuery: impl Default

// ---- resource.rs (pub mod resource; glob re-exported at the crate root)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceId { OpenAlex, OpenAlexSemantic, Wikipedia, Sep, Iep, Wikiquote, Wikidata, OpenLibrary, Gutenberg,
    Crossref, SemanticScholar, Core, Doaj, Arxiv, EuropePmc }
impl SourceId {
    pub const ALL: [SourceId; 15];
    pub fn is_opt_in(self) -> bool;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind { Encyclopedia, Paper, Book, PrimaryText, Reference, QuoteSource }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceHit { pub source: SourceId, pub native_id: String, pub rank: u32, pub query: String }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resource { pub id: ResourceId, pub kind: ResourceKind, pub title: String, pub authors: Vec<String>,
    pub year: Option<i32>, pub venue: Option<String>, pub doi: Option<String>, pub url: String,
    pub oa_url: Option<String>, pub snippet: Option<String>, pub citations: Option<u32>, pub hits: Vec<SourceHit> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScoreFeatures { pub semantic: Option<f32>, pub lexical: f32, pub rrf: f32, pub llm: Option<f32>,
    pub authority: f32, pub impact: f32, pub access: f32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation { Supports, Challenges, Context, Source, None }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionState { Suggested, Saved, Dismissed }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RankedResource { pub resource: Resource, pub score: f32, pub features: ScoreFeatures,
    pub relation: Option<Relation>, pub why: Option<String>, pub state: SuggestionState }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttributionStatus { Verified, AttributedOnly, Misattributed, Disputed, Conflict, NotFound }
impl AttributionStatus {
    pub const ALL: [AttributionStatus; 6];
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuoteAttribution { pub claimed_author: Option<String>, pub found_author: Option<String>,
    pub author_basis: Option<AuthorBasis>, pub work: Option<String>, pub status: AttributionStatus,
    pub similarity: f32, pub evidence_url: Option<String>, pub citation_text: Option<String>,
    pub wikidata_qid: Option<String>, pub checked_at: Timestamp }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GutenbergRow { pub id: u32, pub title: String, pub authors: String, pub subjects: String,
    pub language: String, pub issued: String }

// ---- faith.rs (pub mod faith; glob re-exported at the crate root)
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Violation { MissingProtected { term: String }, NegationChanged { before: u32, after: u32 },
    HedgeRemoved { hedges: Vec<String> }, QuestionLost, LengthRatio { ratio: f32, bounds: (f32, f32) },
    LowRetention { retained: f32 }, HighNovelty { novel: f32 }, LowSimilarity { cosine: f32 },
    Dropped { items: Vec<String> }, Added { items: Vec<String> }, CertaintyChanged }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FaithMetrics { pub word_ratio: f32, pub retention: f32, pub novelty: f32, pub change_ratio: f32,
    pub cosine: Option<f32> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifierVerdict { Same, Minor, Changed }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FaithReport { pub passed: bool, pub hard_fail: bool, pub violations: Vec<Violation>,
    pub metrics: FaithMetrics, pub verifier: Option<VerifierVerdict> }

// ---- llm.rs (pub mod llm; glob re-exported at the crate root)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole { System, User, Assistant }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChatMessage { pub role: ChatRole, pub content: String }
impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self;
    pub fn user(content: impl Into<String>) -> Self;
    pub fn assistant(content: impl Into<String>) -> Self;
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sampling { pub temperature: f32, pub top_p: f32, pub top_k: u32, pub min_p: f32,
    pub presence_penalty: f32, pub repeat_penalty: f32, pub repeat_last_n: i32, pub num_predict: i32,
    pub seed: Option<i64>, pub stop: Vec<String> }
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole { Primary, Fast, Embedding, Deep }
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane { Gpu, Cpu, Embed }
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority { Interactive = 0, UserVisible = 1, Background = 2, Idle = 3 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind { Analyze, AnalyzeKind, AnalyzeTags, AnalyzeQueries, Rephrase, Gloss, Verify, Annotate, Harvest,
    Ledger, Critic, SeedBrief, ClusterLabel, DialogueTurn, DialoguePrefill, Prewarm, Embed, Calibrate }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOwner { Entry(EntryId), Dialogue(DialogueId), Doc(DocId), Transient(JobId), System }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GenMetrics { pub prompt_tokens: u32, pub cached_tokens: u32, pub output_tokens: u32, pub load_ms: u32,
    pub total_ms: u32, pub tokens_per_s: f32 }
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PromptRequest { pub prompt_id: &'static str, pub version: u32, pub family: &'static str,
    pub task: TaskKind, pub messages: Vec<ChatMessage>, pub sampling: Sampling, pub think: bool,
    pub ctx: ValidationCtx }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LlmAuditRecord { pub at: Timestamp, pub task: TaskKind, pub prompt_id: Option<String>,
    pub prompt_version: Option<u32>, pub model: String, pub lane: Lane, pub attempt: u8, pub outcome: String,
    pub issues: Vec<String>, pub raw: String, pub metrics: Option<GenMetrics>, pub owner: Option<JobOwner> }

// ---- validate.rs (pub mod validate; glob re-exported at the crate root)
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ValidationCtx { pub original: Option<String>, pub allowed_ids: Vec<String>,
    pub user_turns: Vec<(u32, String)>, pub blocked_tags: Vec<String>, pub passage: Option<String> }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ValidationIssue { pub path: String, pub message: String, pub fatal: bool }
impl ValidationIssue {
    pub fn fatal(path: impl Into<String>, message: impl Into<String>) -> Self;
    pub fn non_fatal(path: impl Into<String>, message: impl Into<String>) -> Self;
}
pub trait Validate {
    fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue>;
}
pub trait StructuredOutput: serde::de::DeserializeOwned + Validate + Send + 'static {
    fn schema(ctx: &ValidationCtx) -> serde_json::Value;
    fn fallback(_ctx: &ValidationCtx) -> Option<Self> { .. }
}

// ---- status.rs (pub mod status; glob re-exported at the crate root)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage { Capture = 0, Embed = 1, Link = 2, Analyze = 3, Refine = 4, Verify = 5, Provenance = 6, Retrieve = 7,
    Rank = 8, Annotate = 9 }
impl Stage {
    pub const ALL: [Stage; 10];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StageSet(pub u16);
impl StageSet {
    pub const ALL: Self = Self(0x03FF);
    pub const ANALYZE: Self = Self(1 << 3);
    pub const REFINE: Self = Self((1 << 4) | (1 << 5));
    pub const SOURCES: Self;
    pub const fn of(s: Stage) -> Self;
    pub const fn union(self, o: Self) -> Self;
    pub fn contains(self, s: Stage) -> bool;
    pub fn is_empty(self) -> bool;
    pub fn iter(self) -> impl Iterator<Item = Stage>;
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason { ModelUnavailable, Offline, Queued { position: u32 }, Paused, ForeignModel { model: String } }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageState { Pending, Waiting(WaitReason), Running { progress: Option<f32>, eta_s: Option<u32> }, Done,
    Skipped(String), Degraded(String), Failed { error: String, retryable: bool } }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StageView { pub stage: Stage, pub state: StageState, pub updated_at: Timestamp }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostState { Probing, External { version: String }, Starting { message: String }, Owned { version: String,
    pid: u32 }, NotInstalled, Unreachable { error: String }, Stopping }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoadedInfo { pub size: u64, pub size_vram: u64, pub vram_ratio: f32, pub context_length: u32,
    pub ours: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelStatus { pub name: String, pub role: Option<ModelRole>, pub installed: bool, pub size: Option<u64>,
    pub capabilities: Vec<String>, pub loaded: Option<LoadedInfo> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LaneStatus { pub lane: Lane, pub model: Option<String>, pub running: Option<TaskKind>, pub queued: u32,
    pub tokens_per_s: Option<f32> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceHealth { pub source: SourceId, pub enabled: bool, pub circuit_open: bool,
    pub budget_left_usd: Option<f64>, pub last_error: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SystemStatus { pub host: HostState, pub lanes: Vec<LaneStatus>, pub network_enabled: bool,
    pub sources: Vec<SourceHealth>, pub dialogue_active: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PullProgressView { pub status: String, pub completed: u64, pub total: u64, pub bytes_per_s: f64,
    pub eta_s: Option<u64>, pub done: bool, pub error: Option<String> }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CtxMeasurement { pub num_ctx: u32, pub size: u64, pub size_vram: u64, pub vram_ratio: f32,
    pub decode_tok_s: f32, pub prefill_tok_s: f32, pub load_ms: u32 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalibrationResult { pub model: String, pub host_mode: String, pub kv_cache: String,
    pub measurements: Vec<CtxMeasurement>, pub chosen_num_ctx: u32, pub vram_ratio: f32, pub tokens_per_s: f32,
    pub prefill_tok_s: f32, pub load_ms: u32, pub decode_with_cpu_lanes_busy: Option<f32>,
    pub co_resident: Option<bool>, pub measured_at: Timestamp }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoResidencyReport { pub primary_ratio_before: f32, pub primary_ratio_after: f32, pub fast_loaded: bool,
    pub embed_loaded: bool, pub primary_decode_alone: f32, pub primary_decode_cpu_busy: f32, pub ok: bool,
    pub pause_cpu_lane_during_dialogue: bool, pub measured_at: Timestamp }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MachineFacts { pub calibration: Option<CalibrationResult>, pub co_residency: Option<CoResidencyReport> }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UserNotice { pub level: NoticeLevel, pub title: String, pub body: String,
    pub action: Option<NoticeAction> }
impl UserNotice {
    pub fn new(level: NoticeLevel, title: impl Into<String>, body: impl Into<String>) -> Self;
    pub fn with_action(mut self, action: NoticeAction) -> Self;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeLevel { Info, Success, Warning, Error }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeAction { Retry(JobId), OpenSettings(String), OpenUrl(String), StartOllama, Recalibrate,
    UseFourBForDialogue, RevealPath(PathBuf) }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UserQuestion { pub id: QuestionId, pub title: String, pub body: String,
    pub choices: Vec<(String, String)>, pub default_choice: String, pub offer_remember: bool }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShutdownReport { pub mode: String, pub unloaded: Vec<String>, pub killed: bool, pub elapsed_ms: u64 }
// StageSet: impl BitOr, From<Stage>, FromIterator<Stage>

// ---- dialogue.rs (pub mod dialogue; glob re-exported at the crate root)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueMode { Open, Clarify, Socratic, DevilsAdvocate, Steelman, Dialectic, FiveWhys, Feynman, PreMortem,
    Analogy, EssayCritic, Toulmin, Crux, Quaestio, Interlocutor }
impl DialogueMode {
    pub const ALL: [DialogueMode; 15];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnRole { User, Assistant, Note }
impl TurnRole {
    pub const ALL: [TurnRole; 3];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnStatus { Streaming, Complete, Partial, Cancelled, Failed, Superseded }
impl TurnStatus {
    pub const ALL: [TurnStatus; 6];
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Turn { pub id: TurnId, pub n: u32, pub role: TurnRole, pub content: String, pub sent_content: String,
    pub thinking: Option<String>, pub mode: DialogueMode, pub move_id: Option<String>, pub status: TurnStatus,
    pub model: Option<String>, pub metrics: Option<GenMetrics>, pub created_at: Timestamp }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seed { None, Entry(EntryId), Selection { doc: DocId, text: String, start: usize }, Text(String) }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartDialogue { pub mode: DialogueMode, pub seed: Seed, pub title: Option<String>,
    pub first_message: Option<String>, pub challenge: Challenge, pub use_book: bool, pub think_deeper: bool }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthHint { Shorter, Normal, Longer }
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnOptions { pub think_deeper: bool, pub length: LengthHint, pub deep_model: bool,
    pub move_id: Option<String>, pub steer: Option<String> }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueControl { SwitchMode(DialogueMode), SetChallenge(Challenge), NextPhase, Rename(String),
    Archive(bool), SetUseBook(bool) }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModeStateView { pub phase: Option<String>, pub phases: Vec<String>, pub phase_ix: usize,
    pub moves: Vec<(String, String)>, pub card: Vec<(String, String)>, pub moves_used: Vec<String>, pub turn: u32,
    pub challenge: Challenge, pub use_book: bool }
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ContextReport { pub num_ctx: u32, pub system: u32, pub seed: u32, pub record: u32, pub history: u32,
    pub reserved: u32, pub folded_turns: u32 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DialogueView { pub id: DialogueId, pub mode: DialogueMode, pub title: String, pub seed: Seed,
    pub seed_text: String, pub turns: Vec<Turn>, pub state: ModeStateView, pub context: ContextReport }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueSummary { pub id: DialogueId, pub mode: DialogueMode, pub title: String, pub turns: u32,
    pub updated_at: Timestamp }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueQuery { pub text: Option<String>, pub include_archived: bool, pub offset: u32, pub limit: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsightKind { Claim, Definition, Distinction, Objection, Question, Analogy, Example, ReadingLead }
impl InsightKind {
    pub const ALL: [InsightKind; 8];
    pub fn entry_kind(self) -> EntryKind;
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsightCandidate { pub statement: String, pub kind: InsightKind, pub turns: Vec<u32>,
    pub user_words: Option<String> }
impl InsightCandidate {
    pub fn author(&self) -> TextAuthor;
    pub fn author_with(&self, model: &str) -> TextAuthor;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CritiqueIssue { Thesis, Evidence, Logic, Structure, Counterargument, Clarity, Concision, Style }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CritiqueComment { pub range: (usize, usize), pub quote: String, pub issue: CritiqueIssue,
    pub comment: String, pub suggestion: String }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Challenge { Gentle, Firm, Relentless }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention { Idle, Writing, Composing { dialogue: DialogueId }, AwaitingReply { dialogue: DialogueId } }
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarvestResult { pub insights: Vec<InsightCandidate>, pub thesis_suggestion: Option<String>,
    pub open_questions: Vec<String>, pub strongest_unanswered_objection: Option<String> }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsightCapture { pub dialogue: DialogueId, pub turns: Vec<TurnId>, pub kind: InsightKind,
    pub original: String, pub author: TextAuthor, pub distilled: Option<(String, ModelProvenance)>,
    pub tags: Vec<String>, pub seed: Option<EntryId>, pub private: bool }

// ---- docs.rs (pub mod docs; glob re-exported at the crate root)
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DocMeta { pub id: DocId, pub path: PathBuf, pub title: String, pub word_count: u32,
    pub updated_at: Timestamp }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenedDoc { pub meta: DocMeta, pub text: String, pub recovery: Option<RecoveryItem>,
    pub read_only: Option<String>, pub markdown: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SaveReason { Explicit, Autosave, BeforeClose }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDoc { pub meta: DocMeta, pub snapshot: bool }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryItem { pub doc: DocId, pub path: PathBuf, pub journal_text: String, pub journal_time: Timestamp,
    pub file_time: Option<Timestamp> }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SnapshotMeta { pub id: i64, pub created_at: Timestamp, pub reason: String, pub words: u32 }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryChoice { Restore, Discard }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentDoc { pub meta: DocMeta, pub last_opened_at: Timestamp, pub exists: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat { Markdown, Html, Docx }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertKind { Quote, Citation, Link, NoteText }
impl InsertKind {
    pub const ALL: [InsertKind; 4];
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertFormat { BlockQuote, InlineQuote, CitationKey, Link, Footnote, OwnWords { force_original: bool } }
impl InsertFormat {
    pub const ALL: [InsertFormat; 7];
    pub fn kind(self) -> InsertKind;
    pub fn allowed_for_resource(self) -> bool;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiteStyle { AuthorYear, Chicago, Apa, Mla, Pandoc }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InsertTarget { Entry(EntryId), Resource { entry: EntryId, resource: ResourceId } }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiteTargetView { Entry(EntrySummary), Resource { resource: Resource, entry: EntryId } }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InsertPayload { pub target: InsertTarget, pub format: InsertFormat, pub text: String,
    pub cite_key: Option<String>, pub footnote_definition: Option<String>, pub warning: Option<String> }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpellConfig { pub language: String, pub dictionary: Option<(PathBuf, PathBuf)>, pub user_dict: PathBuf }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Suggestion { pub entry: EntrySummary, pub score: f32, pub why: SuggestionWhy }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuggestionWhy { Semantic, Keyword(Vec<String>), Both }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchHitKind { Entry(EntryId), Doc(DocId), Turn { dialogue: DialogueId, turn: TurnId } }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit { pub kind: SearchHitKind, pub title: String, pub snippet: String, pub score: f32 }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LibraryNodeView { pub path: PathBuf, pub name: String, pub is_dir: bool, pub words: Option<u32>,
    pub cloud_only: bool, pub children: Vec<LibraryNodeView> }

// ---- events.rs (pub mod events; glob re-exported at the crate root)
#[derive(Clone, Debug, PartialEq)]
pub enum CoreEvent { System(SystemStatus), EntryCreated(EntrySummary), EntryUpdated(EntrySummary),
    EntryRemoved(EntryId), Stage { entry: EntryId, stage: Stage, state: StageState },
    RefinementStreaming { entry: EntryId, text_so_far: String }, RefinementReady { entry: EntryId,
    refinement: Refinement }, Resources { entry: EntryId, resources: Vec<RankedResource>, is_final: bool },
    Attribution { entry: EntryId, attribution: QuoteAttribution }, Related { entry: EntryId,
    related: Vec<RelatedEntry> }, TransientSources { job: JobId, resources: Vec<RankedResource>, is_final: bool },
    NearDuplicate { entry: EntryId, dup: NearDuplicate }, QueryLogged { entry: EntryId, rec: QueryLogEntry },
    Dialogue(DialogueEvent), Pull { job: JobId, model: String, progress: PullProgressView }, Notice(UserNotice),
    Question(UserQuestion), RecoveryAvailable(Vec<RecoveryItem>), SettingsChanged(Arc<Settings>),
    DocMoved { doc: DocId, from: PathBuf, to: PathBuf, trashed: bool } }
pub trait EventSink: Send + Sync {
    fn emit(&self, e: CoreEvent);
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogueEvent { Waiting { dialogue: DialogueId, reason: String }, TurnStarted { dialogue: DialogueId,
    turn: TurnId, model: String }, Restarted { dialogue: DialogueId, turn: TurnId }, Delta { dialogue: DialogueId,
    turn: TurnId, content: String, thinking: String }, TurnFinished { dialogue: DialogueId, turn: TurnId,
    status: TurnStatus, metrics: Option<GenMetrics> }, StateChanged { dialogue: DialogueId, state: ModeStateView },
    Context { dialogue: DialogueId, report: ContextReport } }

// ---- settings.rs (pub mod settings; glob re-exported at the crate root)
pub const SETTINGS_VERSION: u32 = 1;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelFamily { Qwen35, Qwen36, Qwen4, Other }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelProfile { pub name: String, pub lane: Lane, pub num_ctx: u32, pub num_gpu: Option<i32>,
    pub num_thread: Option<u32>, pub draft_num_predict: Option<i32>, pub keep_alive: String, pub family: ModelFamily }
impl ModelProfile {
    pub fn recommended_primary() -> Self;
    pub fn recommended_fast() -> Self;
    pub fn recommended_deep() -> Self;
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmbedProfile { pub name: String, pub dims: u32, pub num_ctx: u32, pub num_thread: Option<u32>,
    pub keep_alive: String }
impl EmbedProfile {
    pub fn recommended() -> Self;
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuBackgroundPolicy { Auto, Always, Never }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalyzeStrategy { Auto, Combined, Split }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelSettings { pub ollama_url: Option<String>, pub ollama_exe: Option<PathBuf>, pub allow_spawn: bool,
    pub primary: ModelProfile, pub fast: ModelProfile, pub embedding: Option<EmbedProfile>,
    pub deep: Option<ModelProfile>, pub gpu_for_background: GpuBackgroundPolicy, pub gpu_reservation_secs: u32,
    pub allow_evict_foreign: Option<bool>, pub analyze_strategy: AnalyzeStrategy, pub force_single_gpu_lane: bool,
    pub primary_min_decode_tok_s: f32, pub dialogue_on_fast: bool, pub owned_kv_cache_q8: bool }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticQueryPolicy { GeneratedOnly, OriginalIfShort, Never }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceToggle { pub enabled: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings { pub offline: bool, pub sources: BTreeMap<SourceId, SourceToggle>,
    pub semantic_query_policy: SemanticQueryPolicy, pub max_requests_per_entry: u32, pub openalex_reserve_frac: f64,
    pub instant_wikipedia: bool, pub polite_email: Option<String> }
impl NetworkSettings {
    pub fn default_sources() -> BTreeMap<SourceId, SourceToggle>;
    pub fn is_enabled(&self, source: SourceId) -> bool;
}
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Secrets { pub openalex_key: Option<String>, pub semantic_scholar_key: Option<String>,
    pub core_key: Option<String> }
impl Secrets {
    pub fn status(&self) -> SecretsStatus;
    pub fn apply(&mut self, patch: SecretsPatch);
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsStatus { pub openalex: bool, pub semantic_scholar: bool, pub core: bool }
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SecretsPatch { #[serde(deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    pub openalex: Option<Option<String>>,
    #[serde(deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    pub semantic_scholar: Option<Option<String>>,
    #[serde(deserialize_with = "double_option", skip_serializing_if = "Option::is_none")]
    pub core: Option<Option<String>> }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyPolicy { Never, Borderline, Always }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotatePolicy { Off, GpuOnly, Always }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnrichSettings { pub auto_enrich: bool, pub verify: VerifyPolicy, pub annotate: AnnotatePolicy,
    pub default_style: RefineStyle, pub headline_refined_when_ok: bool, pub suggestions_while_writing: bool,
    pub max_llm_calls_per_entry: u32, pub paused: bool }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice { Paper, Ink, Sepia, Contrast, System }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings { pub font_family: String, pub font_size: f32, pub measure_chars: u32, pub autosave: bool,
    pub autosave_idle_ms: u32, pub autosave_max_ms: u32, pub spellcheck: bool, pub language: String,
    pub cite_style: CiteStyle, pub smart_punctuation: bool, pub typewriter: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DialogueSettings { pub default_mode: DialogueMode, pub default_challenge: Challenge,
    pub use_book_default: bool, pub show_thinking: bool, pub presence_penalty: f32 }
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings { pub global_hotkey: Option<String>, pub restore_focus: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiSettings { pub theme: ThemeChoice, pub ui_scale: f32, pub reduce_motion: bool, pub caret_blink: bool }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings { pub version: u32, pub library_dir: PathBuf, pub models: ModelSettings,
    pub network: NetworkSettings, pub enrichment: EnrichSettings, pub editor: EditorSettings,
    pub dialogue: DialogueSettings, pub capture: CaptureSettings, pub ui: UiSettings, pub first_run_done: bool,
    pub consent_version: u32 }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState { pub tabs: Vec<TabState>, pub active: usize, pub closed_stack: Vec<TabState>,
    pub panel_sizes: Vec<f32>, pub library_visible: bool, pub margin_visible: bool, pub margin_segment: String }
impl SessionState {
    pub const MAX_CLOSED: usize = 20;
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TabState { pub kind: String, pub target: String, pub caret: usize, pub scroll_y: f32 }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsEdit { pub ops: Vec<SettingsOp> }
impl SettingsEdit {
    pub fn set(pointer: impl Into<String>, value: serde_json::Value) -> Self;
    pub fn reset(pointer: impl Into<String>) -> Self;
    pub fn then(mut self, op: SettingsOp) -> Self;
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SettingsOp { Set { pointer: String, value: serde_json::Value }, Reset { pointer: String } }
// ModelSettings: impl Default
// NetworkSettings: impl Default
// Secrets: impl fmt::Debug
// SecretsPatch: impl fmt::Debug
// EnrichSettings: impl Default
// EditorSettings: impl Default
// DialogueSettings: impl Default
// CaptureSettings: impl Default
// UiSettings: impl Default
// Settings: impl Default
// SessionState: impl Default
```

### Serialization rules (database values; never change them)

- Every enum serializes with `rename_all = "snake_case"`. Unit variants are plain strings (`"derived_from"`,
  `"open_alex"`, `"europe_pmc"`); data variants are externally tagged (`{"rephrase": "clarify"}`,
  `{"refinement": "<uuid>"}`), except:
  - `EntryOrigin` and `CollectionKind` are internally tagged with `"type"` (`{"type": "essay_selection", ...}`,
    `{"type": "folio", "doc": ...}`); the `"type"` value of `CollectionKind` is the `collections.kind` column value.
  - `SettingsOp` is internally tagged with `"op"` (`{"op": "set", "pointer": .., "value": ..}`).
- Ids are `#[serde(transparent)]` lowercase hyphenated UUID strings; `Timestamp` (= `jiff::Timestamp`) is RFC 3339.
- `StageSet` is a transparent `u16` (bit i = `1 << (Stage as u16)`; `ALL` = 0x03FF).
- `EntryPatch::user_source` and the three `SecretsPatch` fields are `Option<Option<String>>`: an absent field is
  `None` (unchanged), JSON `null` is `Some(None)` (clear), a value is `Some(Some(v))` (set).
- Every settings struct (`Settings`, `ModelSettings`, `NetworkSettings`, `EnrichSettings`, `EditorSettings`,
  `DialogueSettings`, `CaptureSettings`, `UiSettings`, `SessionState`, `Secrets`, `SecretsStatus`), plus `EntryQuery`,
  `EntryPatch` and `ValidationCtx`, is `#[serde(default)]`: missing fields take the struct's `Default`, unknown
  fields are ignored. `ModelProfile` and `EmbedProfile` are not (a profile is all-or-nothing; its `Option` fields may
  be omitted).
- Not serde: `CoreEvent` (it carries `Arc<Settings>`; serde's `rc` feature is not enabled) and `PromptRequest`
  (Serialize only: `prompt_id` and `family` are `&'static str`).
- `Secrets` and `SecretsPatch` implement `Debug` by hand and never print key values.

### CHECK-list enums (`pub const ALL`, in CHECK-list order)

`EntryKind` (7), `Provenance` (3), `EntryStatus` (6), `RefinementStatus` (3), `RefineStyle` (6), `AttributionStatus`
(6), `AuthorBasis` (4), `LinkKind` (10), `InsightKind` (8), `TurnRole` (3), `TurnStatus` (6), `QueryTrigger` (4),
`InsertKind` (4), and `CollectionKind` (3; payloads are placeholders, use `CollectionKind::tag()` for the column
value). `RefinementKind::tag()` / `style()` give the `refinements.kind` / `style` column values.

### Additions beyond §4.1 (additive)

| Item | Why |
|---|---|
| `<Id>::from_uuid`, `<Id>::as_uuid`, `Display`, `FromStr`, `From<Uuid>` on every id | DB rows and `cb://entry/<uuid>` links |
| `EntryKind::ALL`, `Provenance::{ALL, precedence, may_replace}` | CHECK lists; the User > Heuristic > Model merge rule in one place |
| `RefineStyle::APHORISM_MAX_WORDS` (25) | `ratio_bounds(Aphorism)` folds the 25-word cap into the upper bound (`min(0.8, 25 / words)`; the lower bound never exceeds it) |
| `RefinementKind::{tag, style}` | `refinements.kind` / `style` columns |
| `EntryStatus::sort_rank` | `EntrySort::Status` order (failed, partial, waiting, enriching, new, ready) |
| `EntrySort::ALL`, `SortDir::flipped`, `EntryQuery::DEFAULT_LIMIT` (100), `impl Default for EntryQuery`, `Page::empty` | FakeCore and store sort tests; header-click toggling |
| `Default` on `PlacementFilter` (Any), `EntrySort` (Created), `SortDir` (Desc), `Visibility` (Exclude), `HeadlinePref` (Auto), `LengthHint` (Normal), `Attention` (Idle), `TurnOptions`, `Facets`, `ContextReport`, `HarvestResult`, `GenMetrics`, `FaithMetrics`, `MachineFacts`, `EntryPatch`, `SettingsEdit` | natural empty values |
| `SourceId::{ALL, is_opt_in}` | registry order; default source toggles (opt-in: Gutenberg, Crossref, SemanticScholar, Core, Doaj, Arxiv, EuropePmc) |
| `ChatMessage::{system, user, assistant}` | prompt builders |
| `ValidationIssue::{fatal, non_fatal}` | validators |
| `Stage::ALL`; `StageSet::is_empty`, `BitOr`, `From<Stage>`, `FromIterator<Stage>` | stage iteration and set building |
| `UserNotice::{new, with_action}` | notice construction |
| `DialogueMode::ALL` | one `ModeSpec` per mode |
| `InsightCandidate::author_with(&self, model)` | see the open question below |
| `InsertFormat::{ALL, allowed_for_resource}` | Resource targets accept CitationKey, Footnote, Link only |
| `SETTINGS_VERSION` (= 1) in `cb_types::settings` | `Settings::default().version`; cb-settings re-exports it rather than redefining it |
| `ModelProfile::{recommended_primary, recommended_fast, recommended_deep}`, `EmbedProfile::recommended` | §4.3 recommended profiles; `Default` impls use them |
| `NetworkSettings::{default_sources, is_enabled}` | a source missing from the map falls back to its default |
| `Secrets::{status, apply}` | `SecretsPatch` apply (an inherent impl must live in the defining crate); blank values clear a key |
| `SessionState::MAX_CLOSED` (20) | reopen-closed-tab stack |
| `SettingsEdit::{set, reset, then}` | building field-level edits |

### Settings defaults (`Default` = §4.3 recommended values; `cb_settings::recommended(dirs)` only adds `library_dir`)

Values the design states: profiles (Primary qwen3.5:9b Gpu 16384 / 8 threads / 15m; Fast qwen3.5:4b Cpu 8192 /
num_gpu 0 / 8 threads / 10m; Embed qwen3-embedding:0.6b 512 dims / 2048 / 4 threads / 30m; Deep None), R2 window
120 s, `allow_evict_foreign` None, `AnalyzeStrategy::Auto`, `force_single_gpu_lane` false, floor 25 tok/s,
`owned_kv_cache_q8` false, `SemanticQueryPolicy::GeneratedOnly`, 8 requests per entry, 20% OpenAlex reserve, instant
Wikipedia off, `VerifyPolicy::Borderline`, `AnnotatePolicy::Off`, Clarify, headline refined when ok, 6 LLM calls per
entry, Georgia 17 px, 72-character measure, autosave 1500/10000 ms, dialogue presence penalty 1.0, hotkey
"win-shift-j".

Values chosen by scaffold where §4.3 is silent (a settings unit may propose different ones through a contract-change
request): `allow_spawn` true, `suggestions_while_writing` true, `auto_enrich` true, spellcheck on with language
"en_US", `cite_style` Chicago, smart punctuation and typewriter off, dialogue `default_mode` Open,
`default_challenge` Firm, `use_book_default` true, `show_thinking` true, `restore_focus` true, theme Paper, `ui_scale`
1.0, caret blink on, reduce motion off, `first_run_done` false, `consent_version` 0; Deep recommended profile
(qwen3.6:35b-a3b, 8192, `draft_num_predict` 0, no `num_gpu`, Ollama's default thread count, keep_alive "10m");
`SessionState::default()` has both side panels visible and an empty `margin_segment`.

### Open question (recorded, signature unchanged)

- `InsightCandidate::author(&self) -> TextAuthor` (§4.1) must return `Model { model }` when there are no
  `user_words`, but the candidate carries no model name. It returns `Model { model: "" }`; callers that know the model
  (cb-dialogue's `save_insights`) should use the additive `author_with(model)`. Proposed contract change: make
  `author(&self, model: &str)` the only form, or add `model: String` to `InsightCandidate`.

---

<!-- One section per crate follows (stub stage): cb-prompts, cb-docs, cb-spell, cb-text, cb-settings, cb-faithful,
cb-api, cb-testkit, cb-llm, cb-ollama, cb-ollama-host, cb-semantic, cb-enrich, cb-dialogue, cb-scholar, cb-rank,
cb-store, cb-core, cb-eval, xtask. Together with cb-types above, every workspace member has a section and a rust
listing block (checked by the integrate stage). -->

---

## cb-prompts (stubs frozen by scaffold; implemented by `prompts`)

`crates/cb-prompts` implements DESIGN.md §4.8. Dependencies: `cb-types`, `cb-text`, `cb-faithful`, `serde`,
`serde_json` (dev: `proptest`). Pure: no I/O, no model calls. Stub bodies are `todo!("prompts")` except the pure data
below, which already has its final shape: `PROMPT_SET_VERSION`, `catalog::CATALOG_SYSTEM` (the §8.4 analyze SYSTEM
text), `dialogue::COMMON_RULES` (§8.9, ends with `\n` so the mode text starts on its own line),
`dialogue::OPENER_USER_TEXT` (`"Please begin."`), `dialogue::challenge_line` (the three §8.9 stance lines) and
`ledger::Ledger::item_count` (sum of the six array lengths; `current_focus` is not an item). The prompt texts are
values, not signatures: `prompts` may refine them (golden renders pin them).

Module files: `src/lib.rs`, `src/presets.rs` (private; `sampling`), `src/catalog.rs`, `src/out.rs`,
`src/analyze.rs`, `src/rephrase.rs`, `src/gloss.rs`, `src/verify.rs`, `src/annotate.rs`, `src/harvest.rs`,
`src/ledger.rs`, `src/critic.rs`, `src/seed_brief.rs`, `src/dialogue/mod.rs`, `src/dialogue/modes.rs` (private; the
15 static `ModeSpec`s).

```rust
pub const PROMPT_SET_VERSION: u32 = 1;
pub fn sampling(task: TaskKind, family: ModelFamily, think: bool) -> Sampling;   // re-exported from private presets
pub use out::{QuoteOut, EntityOut, InsightOut, CommentOut};

pub mod catalog {
    pub const CATALOG_SYSTEM: &str;
    pub fn prefix(note: &str, tag_vocab: &[String]) -> Vec<ChatMessage>;
}
pub mod out {   // all: #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct QuoteOut { pub text: String, pub author: String, pub work: String, pub locator: String }
    pub struct EntityOut { pub name: String, #[serde(rename = "type")] pub kind: String }
    pub struct InsightOut { pub statement: String, pub kind: String, pub turns: Vec<u32>, pub user_words: String }
    pub struct CommentOut { pub quote: String, pub issue: String, pub comment: String, pub suggestion: String }
}
pub mod analyze {
    #[derive(Clone, Copy, Debug)]
    pub struct Input<'a> { pub note: &'a str, pub kind_hint: Option<(EntryKind, Provenance)>, pub tag_vocab: &'a [String],
        pub user_source: Option<&'a str> }
    pub fn build(i: &Input<'_>, blocked_tags: Vec<String>) -> PromptRequest;              // Combined
    pub fn build_split(i: &Input<'_>, blocked_tags: Vec<String>) -> [PromptRequest; 3];   // [KindPart, TagsPart, QueriesPart]
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Out { pub language: String, pub kind: String, pub quote: QuoteOut, pub title: String,
        pub entities: Vec<EntityOut>, pub tags: Vec<String>, pub domains: Vec<String>, pub keyword_queries: Vec<String>,
        pub semantic_query: String }
    impl Validate for Out;  impl StructuredOutput for Out;   // schema(ctx); fallback(ctx) overridden (degraded)
    impl Out {
        pub fn from_parts(kind: KindPart, tags: TagsPart, queries: QueriesPart) -> Out;            // additive
        pub fn into_analysis(self, version: u32, prov: ModelProvenance, user_source: Option<&str>) -> Analysis;
    }
    // additive (Split wire types; each: same derives as Out, impl Validate + StructuredOutput, default fallback None)
    pub struct KindPart { pub language: String, pub kind: String, pub quote: QuoteOut, pub title: String, pub entities: Vec<EntityOut> }
    pub struct TagsPart { pub tags: Vec<String>, pub domains: Vec<String> }
    pub struct QueriesPart { pub keyword_queries: Vec<String>, pub semantic_query: String }
}
pub mod rephrase {
    #[derive(Clone, Debug)]
    pub struct Input<'a> { pub note: &'a str, pub kind: EntryKind, pub must_keep: Vec<String>, pub style: RefineStyle,
        pub retry_issues: Option<Vec<String>> }
    pub fn build(i: &Input<'_>) -> PromptRequest;
    pub struct Out { pub rewrite: String }                       // impl Validate + StructuredOutput
}
pub mod gloss {
    pub fn build(quote: &str, stated_author: Option<&str>) -> PromptRequest;
    pub struct Out { pub gloss: String }                         // impl Validate + StructuredOutput
}
pub mod verify {
    pub fn build(original: &str, rewrite: &str) -> PromptRequest;
    pub struct Out { pub dropped: Vec<String>, pub added: Vec<String>, pub certainty_changed: bool, pub verdict: String }
}                                                                // impl Validate + StructuredOutput
pub mod annotate {
    #[derive(Clone, Debug)]
    pub struct Item<'a> { pub id: String, pub title: &'a str, pub byline: String, pub snippet: &'a str }
    pub fn build(note: &str, items: &[Item<'_>]) -> PromptRequest;   // ctx.allowed_ids = r1..rN
    pub struct Out { pub judgments: Vec<Judgment> }              // impl Validate + StructuredOutput
    pub struct Judgment { pub id: String, pub relevance: u8, pub relation: String, pub reason: String }
}
pub mod harvest {
    pub fn build(turns: &[(u32, TurnRole, &str)], record: &str) -> PromptRequest;
    pub struct Out { pub insights: Vec<InsightOut>, pub thesis_suggestion: String, pub open_questions: Vec<String>,
        pub strongest_unanswered_objection: String }             // impl Validate + StructuredOutput
    impl Out { pub fn into_result(self, ctx: &ValidationCtx, model: &str) -> HarvestResult; }
}
pub mod ledger {
    pub fn build(previous: &Ledger, folded: &[(u32, TurnRole, &str)]) -> PromptRequest;
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Ledger { pub user_positions: Vec<String>, pub challenges_raised: Vec<String>, pub concessions: Vec<String>,
        pub agreed_definitions: Vec<String>, pub open_questions: Vec<String>, pub key_examples: Vec<String>,
        pub current_focus: String }                              // impl Validate + StructuredOutput
    impl Ledger { pub fn render(&self) -> String; pub fn item_count(&self) -> usize;
        pub fn extractive(folded: &[(u32, TurnRole, &str)]) -> Ledger; }
}
pub mod critic {
    pub fn build(passage: &str, focus: Option<CritiqueIssue>) -> PromptRequest;
    pub struct Out { pub comments: Vec<CommentOut>, pub overall: String }   // impl Validate + StructuredOutput
}
pub mod seed_brief { pub fn build(long_text: &str) -> PromptRequest; }     // plain-text reply, no wire type
pub mod dialogue {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct MoveSpec { pub id: &'static str, pub label: &'static str, pub guide: &'static str }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct PhaseSpec { pub id: &'static str, pub label: &'static str,
        pub rule: &'static str, pub advance: Advance, pub moves: &'static [MoveSpec] }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Advance { UserTurns(u32), OnMove(&'static str), Never }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct ModeSpec { pub mode: DialogueMode, pub name: &'static str,
        pub blurb: &'static str, pub system: &'static str, pub opener: Opener, pub phases: &'static [PhaseSpec],
        pub max_words: u32, pub max_questions: u32, pub label_lines: &'static [&'static str],
        pub recommended_for: &'static [EntryKind] }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Opener { Model, User }
    pub const COMMON_RULES: &str;
    pub const OPENER_USER_TEXT: &str;                            // "Please begin."
    pub fn spec(mode: DialogueMode) -> &'static ModeSpec;
    pub fn challenge_line(c: Challenge) -> &'static str;
    pub fn system_message(spec: &ModeSpec, seed_kind: &str, seed: &str, context_block: Option<&str>) -> String;
    pub fn render_guide(g: &GuideParts<'_>) -> String;
    #[derive(Clone, Copy, Debug)]
    pub struct GuideParts<'a> { pub mode_switch: Option<&'a ModeSpec>, pub phase: &'a PhaseSpec,
        pub move_spec: Option<&'a MoveSpec>, pub challenge: Challenge, pub steer: Option<&'a str>, pub max_words: u32,
        pub lints: &'a [String], pub turn: u32, pub record_note: Option<&'a str>, pub book_change: Option<&'a str> }
    pub fn recommended_mode(kind: EntryKind, selection_words: Option<usize>) -> DialogueMode;
}
```

### Additions beyond §4.8 (additive)

| Item | Why |
|---|---|
| `impl Validate + StructuredOutput` for `rephrase::Out`, `gloss::Out`, `verify::Out`, `annotate::Out`, `harvest::Out`, `ledger::Ledger`, `critic::Out` (§4.8 spells it out only for `analyze::Out`) | `Scheduler::structured<T: StructuredOutput>` takes the schema from `T::schema(&p.ctx)`, so every structured output needs the traits |
| `analyze::{KindPart, TagsPart, QueriesPart}` + `Out::from_parts` | Split needs a different sub-schema per call, but `StructuredOutput::schema(ctx)` sees only the `ValidationCtx` (which cannot say which part), so each Split call needs its own wire type; `language` rides with the kind part |
| `Clone, Debug, Default, PartialEq, Eq, Serialize` on every wire type (§4.8 lists only `Deserialize`); `Debug, PartialEq, Eq` on `Ledger`; `Clone, Copy, Debug, PartialEq, Eq` on the dialogue spec types; `Clone, (Copy,) Debug` on the input structs | few-shot rendering, golden and schema-to-struct tests, static specs |

### Open questions (recorded, signatures unchanged)

- `catalog::prefix(note, tag_vocab)` has no hint parameter, but §8.4 puts `<hint>looks like: {heuristic kind}</hint>`
  in the shared first user message (§4.8 says `<known_tags>` + `<entry>` only). Either the hint moves into the final
  per-call user message (keeps `prefix`'s signature; the prefix stays byte-identical across Combined and Split), or
  `prefix` gains a `kind_hint: Option<EntryKind>` parameter (breaking). `prompts` decides; the first needs no change.
- `rephrase::Input` carries `retry_issues` but not the first attempt's rewrite, while §8.4 appends the RETRY message
  "after the first assistant reply". Without the earlier reply the retry is rendered as a fresh request whose final
  user message lists the issues. If the reply must be re-sent, add `previous: Option<&'a str>` to `Input`
  (breaking; contract-change request).

---

## cb-docs (stubbed; implemented by unit `docs`)

Private modules `library`, `encoding`, `journal`, `external`, `error`, all re-exported at the crate root; public
modules `cite` and `export`. Bodies are `todo!("docs")` except the accessors, `content_hash`, the error `From` impl and
the derives. Each stub module carries `#![expect(unused_variables, ..)]`; the `docs` unit removes it when it fills the
bodies (the expectation then fails clippy, as a reminder).

```rust
pub const TRASH_DIR: &str = ".trash";
pub const DOC_EXTENSIONS: [&str; 3] = ["md", "markdown", "txt"];
#[derive(Clone, Debug, PartialEq, Eq)] pub struct Library { /* root: PathBuf */ }
impl Library {
    pub fn open(root: PathBuf) -> io::Result<Self>;
    pub fn root(&self) -> &Path;
    pub fn list(&self) -> io::Result<Vec<LibraryNode>>;
    pub fn read(&self, p: &Path) -> io::Result<ReadText>;
    pub fn write_atomic(&self, p: &Path, text: &str) -> io::Result<()>;
    pub fn create(&self, dir: &Path, title: &str) -> io::Result<PathBuf>;
    pub fn create_dir(&self, parent: &Path, name: &str) -> io::Result<PathBuf>;
    pub fn rename(&self, from: &Path, to_name: &str) -> io::Result<PathBuf>;
    pub fn move_to(&self, from: &Path, to_dir: &Path) -> io::Result<PathBuf>;
    pub fn trash(&self, p: &Path) -> io::Result<PathBuf>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryNode { pub path: PathBuf, pub name: String, pub is_dir: bool, pub cloud_only: bool, pub children: Vec<LibraryNode> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadText { pub text: String, pub format: TextFormat, pub lossy: bool }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextFormat { pub bom: bool, pub crlf: bool }
pub fn detect_format(bytes: &[u8]) -> TextFormat;
pub fn encode(text: &str, f: TextFormat) -> Vec<u8>;

#[derive(Clone, Debug, PartialEq, Eq)] pub struct RecoveryJournal { /* dir: PathBuf */ }
impl RecoveryJournal {
    pub fn open(dir: PathBuf) -> io::Result<Self>;
    pub fn dir(&self) -> &Path;
    pub fn write(&self, doc: DocId, path: &Path, text: &str) -> io::Result<()>;
    pub fn pending(&self) -> io::Result<Vec<RecoveryItem>>;
    pub fn read(&self, doc: DocId) -> io::Result<Option<String>>;
    pub fn clear(&self, doc: DocId) -> io::Result<()>;
    pub fn moved(&self, doc: DocId, to: &Path) -> io::Result<()>;
}

pub fn content_hash(bytes: &[u8]) -> u64;                                   // xxh3_64; implemented
pub fn external_change(path: &Path, last_saved_hash: u64) -> io::Result<Option<String>>;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExportError { Io(String), Docx(String), Render(String) }
impl From<io::Error> for ExportError;                                       // -> Io(e.to_string())

pub mod cite {
    #[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
    pub struct BibItem { pub key: String, pub authors: Vec<String>, pub year: Option<i32>, pub title: String,
        pub venue: Option<String>, pub url: Option<String>, pub doi: Option<String> }
    pub fn inline(item: &BibItem, style: CiteStyle, locator: Option<&str>) -> String;
    pub fn bibliography(items: &[BibItem], style: CiteStyle) -> String;
    pub fn quote_block(quote: &str, attribution: Option<&str>) -> String;
}
pub mod export {
    pub fn html(md: &str, bib: &[cite::BibItem], style: CiteStyle) -> String;
    pub fn docx(md: &str, bib: &[cite::BibItem], style: CiteStyle) -> Result<Vec<u8>, ExportError>;
    pub fn markdown_with_bib(md: &str, bib: &[cite::BibItem], style: CiteStyle) -> String;
    pub fn entry_markdown(d: &EntryDetail) -> String;
    pub fn print_html(md: &str, bib: &[cite::BibItem], style: CiteStyle, title: &str) -> String;
}
```

### Additions beyond §4.15 (additive)

| Item | Why |
|---|---|
| `RecoveryJournal::open(dir)` | §4.15 gives the journal no constructor; cb-core opens it on `AppDirs::recovery` |
| `Library::root`, `RecoveryJournal::dir` | accessors (cb-core checks that `move_to` targets are inside the library) |
| `content_hash(bytes) -> u64` | fixes what `last_saved_hash` means: xxh3-64 of the bytes written (`encode(text, format)`), not of the decoded text |
| `TRASH_DIR`, `DOC_EXTENSIONS` | one definition of the hidden trash folder and the listed/openable extensions |
| `From<io::Error> for ExportError`; derives on every type | convenience; `TextFormat: Copy + Default` (UTF-8, no BOM, LF) |

### Open questions (recorded, signatures unchanged)

- `Library::write_atomic(p, text)` has no `TextFormat` parameter, yet saves must preserve BOM and CRLF (§2.1, §13).
  Unless decided otherwise, the `docs` unit re-detects the format from the existing file at `p` (already local: it is
  open in the editor) and uses `TextFormat::default()` for a new file (Save As loses the source format). Proposed
  additive alternative: `Library::write_atomic_as(&self, p, text, format: TextFormat)`, with cb-core keeping the
  `ReadText::format` of each open document.
- `TextFormat` cannot say "UTF-16", so a UTF-16 (BOM) file that is edited is saved as UTF-8 (with a UTF-8 BOM, since
  `bom` is true). Acceptable for Markdown; noted so nobody expects byte-exact UTF-16 round-trips.
- `external_change(path, last_saved_hash)` mentions "mtime + size" but receives neither, so it must read and hash the
  file on every call (every 5 s while focused, §9.3). Fine for local files; a cheaper form would take the saved
  `(mtime, size)` too.

---

## cb-spell (stubbed; implemented by unit `spell`)

Private modules `speller`, `error`, `words` (segmentation and skip rules) and `user_dict` (empty placeholders for the
`spell` unit); items re-exported at the crate root. Bodies are `todo!("spell")`. No internal dependencies, no gpui.
`speller.rs` carries `#![expect(unused_variables, ..)]` until the bodies are written.

```rust
pub const MAX_SUGGESTIONS: usize = 6;
pub const BUNDLED_LANGUAGE: &str = "en_US";
pub struct Speller { /* private; Send + Sync is asserted at compile time */ }
impl Speller {
    pub fn load(aff: &str, dic: &str, user_dict: PathBuf) -> Result<Self, SpellError>;
    pub fn load_paths(aff: &Path, dic: &Path, user_dict: PathBuf) -> Result<Self, SpellError>;
    pub fn load_bundled(user_dict: PathBuf) -> Result<Self, SpellError>;
    pub fn check_paragraph(&self, paragraph: &str) -> Arc<[Range<usize>]>;    // byte ranges within `paragraph`
    pub fn suggest(&self, word: &str) -> Vec<String>;                         // at most MAX_SUGGESTIONS
    pub fn learn(&self, word: &str) -> io::Result<()>;
}
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpellError { Io(String), Dictionary(String) }
impl From<io::Error> for SpellError;                                        // -> Io(e.to_string())
```

### Additions beyond §4.15 (additive)

| Item | Why |
|---|---|
| `MAX_SUGGESTIONS` (6) | the "at most 6" of `suggest` as a constant (the editor menu shows up to five) |
| `BUNDLED_LANGUAGE` ("en_US") | the language `SpellConfig { dictionary: None, .. }` means |
| compile-time `Speller: Send + Sync` assertion | the editor shares one `Speller` (in an `Arc`) across background tasks; `learn` uses interior mutability |
| `From<io::Error> for SpellError`, `PartialEq, Eq` on `SpellError` | convenience and test assertions |

---

## cb-text (stubs frozen by scaffold; implemented by `text`)

`crates/cb-text` implements DESIGN.md §4.2. Dependencies: `cb-types`, `jiff`, `uuid`, `regex`, `pulldown-cmark`,
`unicode-segmentation`, `unicode-normalization` (dev: `proptest`). Pure: no I/O, no async, no logging. Every
`Range<usize>` is a byte range into the `&str` argument, on `char` boundaries. All bodies are `todo!("text")`.

Module files: `src/lib.rs` (declares the five public modules only), `src/capture.rs`, `src/query.rs`, `src/cite.rs`,
`src/md.rs`, `src/tokens.rs`.

```rust
pub mod capture {
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct ParsedCapture { pub text: String, pub kind: Option<EntryKind>, pub quote_span: Option<Range<usize>>,
        pub author: Option<String>, pub work: Option<String>, pub locator: Option<String>, pub tags: Vec<String>,
        pub private: bool, pub chips: Vec<CaptureChip> }
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct CaptureChip { pub label: String, pub span: Range<usize>, pub kind: ChipKind }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum ChipKind { Kind, Author, Work, Locator, Tag, Private }
    pub fn parse_capture(raw: &str) -> ParsedCapture;
    pub fn heuristic_kind(text: &str) -> EntryKind;
    pub fn normalize_for_dupe(text: &str) -> String;
}
pub mod query {
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct FilterChip { pub label: String, pub span: Range<usize>, pub negated: bool }
    pub fn parse_query(raw: &str, now: Timestamp) -> (EntryQuery, Vec<FilterChip>);
    pub fn render_query(q: &EntryQuery) -> String;
}
pub mod cite {
    pub fn base_key(author: Option<&str>, work: Option<&str>, locator: Option<&str>, year: Option<i32>, title: &str) -> String;
}
pub mod md {
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub struct Heading { pub level: u8, pub text: String, pub offset: usize }
    pub fn outline(text: &str) -> Vec<Heading>;
    pub fn paragraph_at(text: &str, offset: usize) -> Range<usize>;
    pub fn paragraphs(text: &str) -> Vec<Range<usize>>;
    pub fn cite_keys(text: &str) -> Vec<(String, Range<usize>)>;
    pub fn entry_links(text: &str) -> Vec<(EntryId, Range<usize>)>;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Counts { pub words: u32, pub chars: u32, pub paragraphs: u32, pub reading_minutes: u32 }
    pub fn counts(text: &str) -> Counts;
    pub fn strip_markup(text: &str) -> String;
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum ListContinuation { Continue(String), EndList { marker: Range<usize> } }
    pub fn list_continuation(line: &str) -> Option<ListContinuation>;
}
pub mod tokens {
    pub fn words(text: &str) -> Vec<&str>;
    pub fn content_words(text: &str, lang: &str) -> Vec<String>;
    pub fn expand_contractions(text: &str, lang: &str) -> String;
    pub fn stopwords(lang: &str) -> &'static [&'static str];
}
```

Notes:
- Every pure function is `#[must_use]`. Nothing beyond §4.2 was added.
- Each stub module carries `#![expect(unused_variables, reason = "scaffold stub ...")]`, because rustc warns about
  the parameters of a `todo!()` body. Once every body in the module uses its parameters, the expectation is
  unfulfilled and `-D warnings` fails, so the implementing unit must delete the attribute (the same convention is
  used in cb-settings and cb-faithful).
- Open note (no signature change): DESIGN.md §4.1 (`InsertPayload` docs) says the editor picks the footnote number
  `n` "from cb_text::md footnote labels", but §4.2 has no footnote helper. Footnote inserts come from the insert
  picker (P0, `InsertFormat::Footnote`) and from editor-p1's `Ctrl+Shift+N` ("numbering by scan"). If the UI
  redesign wants a shared helper, the additive `md::footnote_labels(text: &str) -> Vec<(String, Range<usize>)>`
  is the natural shape; until then the editor scans itself.

---

## cb-settings (stubs frozen by scaffold; implemented by `settings`)

`crates/cb-settings` implements DESIGN.md §4.3. Dependencies: `cb-types`, `serde`, `serde_json`, `thiserror`,
`tracing`, `directories`, `windows-sys` (dev: `tempfile`). The settings data model is defined in `cb_types::settings`
and glob re-exported here (`pub use cb_types::settings::*;`), so `cb_settings::Settings`, `ModelProfile`, `Secrets`,
`SecretsPatch`, `SessionState`, `TabState`, `SettingsEdit`, `SettingsOp`, `SETTINGS_VERSION` (= 1, not redefined)
and the rest are the cb-types items. Stub bodies are `todo!("settings")` except the trivial ones listed below.

Module files: `src/lib.rs` (re-exports, `PROJECT_URL`, `recommended`, `user_agent`), `src/fsx.rs` (public),
`src/dirs.rs`, `src/error.rs`, `src/store.rs`, `src/edit.rs`, and two private placeholders holding only module docs:
`src/migrations.rs` (`step_{N}_to_{N+1}` Value -> Value steps) and `src/dpapi.rs` (`CryptProtectData` /
`CryptUnprotectData`; with `fsx`, the only modules allowed `#[allow(unsafe_code)]`).

```rust
pub use cb_types::settings::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AppDirs { pub config: PathBuf, pub data: PathBuf, pub logs: PathBuf, pub recovery: PathBuf,
    pub capture: PathBuf, pub backups: PathBuf, pub cache: PathBuf, pub default_library: PathBuf }
impl AppDirs {
    pub fn resolve() -> Result<Self, SettingsError>;
    pub fn ensure(&self) -> Result<(), SettingsError>;
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError { Dirs(String), Io(String), Parse(String), Dpapi(String),
    NewerVersion { found: u32, supported: u32 }, Migration { from: u32, msg: String } }

pub fn recommended(dirs: &AppDirs) -> Settings;                 // implemented: Settings::default() + library_dir
pub const PROJECT_URL: &str = env!("CB_PROJECT_URL");

#[derive(Clone, Debug)]
pub struct SettingsStore { /* private: config dir */ }
impl SettingsStore {
    pub fn new(dirs: &AppDirs) -> Self;                         // implemented (no I/O)
    pub fn load_or_default(&self) -> Result<Settings, SettingsError>;
    pub fn save(&self, s: &Settings) -> Result<(), SettingsError>;
    pub fn load_secrets(&self) -> Result<Secrets, SettingsError>;
    pub fn save_secrets(&self, s: &Secrets) -> Result<(), SettingsError>;
    pub fn load_session(&self) -> Result<SessionState, SettingsError>;
    pub fn save_session(&self, s: &SessionState) -> Result<(), SettingsError>;
}

pub fn apply_edit(current: &Settings, edit: &SettingsEdit, dirs: &AppDirs) -> Result<Settings, SettingsError>;
pub fn user_agent() -> String;   // implemented: "CommonBook/<CARGO_PKG_VERSION> (+<PROJECT_URL>; desktop app) reqwest/0.13"

pub mod fsx {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Retry { Standard, None }
    pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()>;   // implemented: atomic_write_with(.., Retry::Standard)
    pub fn atomic_write_with(path: &Path, bytes: &[u8], retry: Retry) -> io::Result<()>;
    pub fn replace_with_retry(tmp: &Path, dst: &Path, retry: Retry) -> io::Result<()>;
}
```

Notes:
- `SettingsError` derives `PartialEq, Eq` beyond the frozen `Debug, Clone, thiserror::Error` (all fields are
  `String`/`u32`), so tests can `assert_eq!` on it. Additive.
- `SettingsStore`'s private field carries `#[expect(dead_code, ..)]` until the store reads it; the `settings` unit
  removes that attribute along with the `unused_variables` expectations of `store.rs`, `edit.rs` and `fsx.rs`.
- `src/lib.rs` has two tests: `recommended` only adds `library_dir`, and the User-Agent format (no `@`).
- No dedicated `SettingsError` variant exists for "unknown pointer" or "value fails validation" in `apply_edit`;
  `Parse(String)` is the intended carrier (§12 only requires "unchanged and errors").

---

## cb-faithful (stubs frozen by scaffold; implemented by `faithful`)

`crates/cb-faithful` implements DESIGN.md §4.9 / §8.5. Dependencies: `cb-types`, `cb-text`, `regex`, `similar`,
`strsim`, `unicode-segmentation`, `unicode-normalization` (dev: `serde`, `serde_json` for the labelled pairs in
`eval/faithful/`). Pure: no I/O. Every item is defined in a private module and re-exported at the crate root
(`cb_faithful::check` etc.). Stub bodies are `todo!("faithful")` except `FaithOptions`' constructors.

Module files: `src/lib.rs` (re-exports only), `src/gate.rs` (`FaithOptions`, `check`, `is_borderline`,
`merge_verifier`, `status_of`), `src/lexicon.rs` (`Lexicon`, `lexicon`, `negations`, `hedges`), `src/terms.rs`
(`protected_terms`), `src/align.rs` (`align_verbatim`, `fuzzy_contains`), `src/diff.rs` (`DiffSpan`,
`unified_diff`, `word_diff`, `change_ratio`).

```rust
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaithOptions { pub min_retention: f32, pub max_novelty: f32, pub min_cosine: f32, pub borderline_margin: f32 }
impl Default for FaithOptions;                       // implemented: 0.5, 0.5, 0.80, 0.10
impl FaithOptions { pub fn for_style(style: RefineStyle) -> Self; }   // additive, implemented: max_novelty 0.6 for Expand
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lexicon { pub negations: &'static [&'static str], pub hedges: &'static [&'static str],
    pub contractions: &'static [(&'static str, &'static str)] }
pub fn lexicon(lang: &str) -> &'static Lexicon;
pub fn protected_terms(original: &str, entities: &[Entity], lang: &str) -> Vec<String>;
pub fn negations(text: &str, lang: &str) -> u32;
pub fn hedges(text: &str, lang: &str) -> Vec<String>;
pub fn check(original: &str, rewrite: &str, protected: &[String], style: RefineStyle, lang: &str, opts: &FaithOptions,
    cosine: Option<f32>) -> FaithReport;
pub fn is_borderline(r: &FaithReport, opts: &FaithOptions) -> bool;
pub fn merge_verifier(report: &mut FaithReport, dropped: Vec<String>, added: Vec<String>, certainty_changed: bool,
    verdict: VerifierVerdict);
pub fn status_of(report: &FaithReport) -> RefinementStatus;
pub fn align_verbatim(haystack: &str, needle: &str) -> Option<(Range<usize>, f32)>;
pub fn unified_diff(original: &str, rewrite: &str) -> String;
pub fn word_diff(original: &str, rewrite: &str) -> Vec<DiffSpan>;
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiffSpan { Same(String), Removed(String), Added(String) }
pub fn change_ratio(original: &str, rewrite: &str) -> f32;
pub fn fuzzy_contains(haystack: &str, name: &str, min: f32) -> bool;
```

Notes:
- Additive: `impl Default for FaithOptions` (the §4.9 values) and `FaithOptions::for_style(RefineStyle)`, so
  cb-enrich, cb-dialogue and cb-eval do not each re-encode "0.6 for Expand". `src/gate.rs` tests both.
- `check` reads the length bounds from `cb_types::RefineStyle::ratio_bounds` (Aphorism's 25-word cap included) and
  expands contractions through the crate's own `Lexicon` (cb-text's `tokens::expand_contractions` may share the
  tables; that is the `faithful` unit's choice and does not affect any signature).

---

## cb-api (complete by scaffold, except `fake` and `conformance`: stubs implemented by `api-fake`)

`crates/cb-api` implements DESIGN.md §4.16. Dependencies: `cb-types`, `cb-text`, `futures`, `async-channel`,
`arc-swap` (+ `serde`, `serde_json`, `uuid`, `jiff`, declared for FakeCore). No tokio, no gpui. Features: `fake`
(`cb_api::fake`, FakeCore) and `conformance` (`cb_api::conformance`); neither pulls in a dependency.

Module files: `src/lib.rs` (`CoreError`, re-exports), `src/pending.rs`, `src/stream.rs`, `src/api.rs`,
`src/recovery.rs`, `src/guard.rs` (all private except `guard`; complete, with unit tests on `futures::executor`),
`src/fake/mod.rs` and `src/conformance/mod.rs` (owned by `api-fake`; bodies `todo!("api-fake")`). `tests/**` belongs
to `api-fake`.

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreError { pub title: String, pub detail: String, pub retryable: bool }
impl CoreError {                                                       // additive
    pub const CORE_STOPPED_TITLE: &'static str = "Core stopped";
    pub const INTERNAL_TITLE: &'static str = "Internal error";
    pub const BUSY_TITLE: &'static str = "Busy";
    pub fn new(title: impl Into<String>, detail: impl Into<String>, retryable: bool) -> Self;
    pub fn core_stopped() -> Self;                                     // non-retryable; what a dropped Resolver yields
    pub fn internal(detail: impl Into<String>) -> Self;                // non-retryable; caught panic (message, no note text)
    pub fn busy() -> Self;                                             // non-retryable; DialogueError::Busy
    pub fn is_busy(&self) -> bool;                                     // title == BUSY_TITLE
}
impl Display for CoreError;   // "title: detail" ("title" when detail is empty)
impl std::error::Error for CoreError;

pub struct Pending<T> { /* oneshot::Receiver<Result<T, CoreError>> */ }
impl<T> Future for Pending<T> { type Output = Result<T, CoreError>; }   // Resolver dropped -> Err(CoreError::core_stopped())
impl<T> FusedFuture for Pending<T>;  impl<T> Debug for Pending<T>;      // additive
impl<T> Pending<T> { pub fn channel() -> (Resolver<T>, Pending<T>); pub fn ready(r: Result<T, CoreError>) -> Self; }
pub struct Resolver<T> { /* oneshot::Sender */ }
impl<T> Resolver<T> {
    pub fn resolve(self, r: Result<T, CoreError>);                     // no-op if the Pending was dropped
    pub fn is_canceled(&self) -> bool;                                 // additive: the Pending was dropped
}
impl<T> Debug for Resolver<T>;                                         // additive

pub struct StreamHandle<T> { /* async_channel::Receiver<T>, Arc<dyn Fn() + Send + Sync>, AtomicBool */ }
impl<T> StreamHandle<T> {
    pub fn new(rx: async_channel::Receiver<T>, cancel: Arc<dyn Fn() + Send + Sync>) -> Self;
    pub async fn next(&self) -> Option<T>;                             // buffered items survive cancel, then None
    pub fn try_next(&self) -> Option<T>;                               // additive: non-waiting (event-pump coalescing)
    pub fn cancel(&self);                                              // runs the closure at most once, closes the channel
}
impl<T> Drop for StreamHandle<T>;                                      // = cancel()
impl<T> Debug for StreamHandle<T>;                                     // additive

pub trait RecoveryRegistry: Send + Sync {
    fn update(&self, doc: DocId, path: PathBuf, text: Arc<str>, revision: u64);
    fn saved(&self, doc: DocId, revision: u64);
    fn moved(&self, doc: DocId, to: PathBuf);
    fn flush_all_sync(&self) -> usize;
}

pub mod guard {
    pub const CAUGHT_UPSTREAM: &[&str] = &["markdown-1."];
    pub fn register_main_thread();                                     // first call wins; later calls (any thread) ignored
    pub fn is_main_thread() -> bool;
    pub fn in_guarded_scope() -> bool;
    pub fn guarded_call<R>(f: impl FnOnce() -> R) -> Result<R, String>;
    pub async fn guarded<F: Future>(f: F) -> Result<F::Output, String>; // = §4.16's `fn .. -> impl Future<..>` (clippy
                                                                        //   manual_async_fn); Send whenever F is
    pub fn report_nonfatal(summary: String);                           // lock-free ring of 32 (ArcSwapOption slots)
    pub fn drain_nonfatal() -> Vec<String>;                            // oldest first
    pub fn is_fatal(location_file: &str) -> bool;                      // main && !guarded && no path component starts
}                                                                      //   with a CAUGHT_UPSTREAM prefix (`/` or `\`)

pub trait CoreApi: Send + Sync + 'static {
    fn subscribe(&self) -> StreamHandle<CoreEvent>;
    fn recovery(&self) -> Arc<dyn RecoveryRegistry>;
    fn capture(&self, c: Capture) -> Pending<EntrySummary>;
    fn save_draft(&self, d: Option<DraftCapture>) -> Pending<()>;
    fn load_draft(&self) -> Pending<Option<DraftCapture>>;
    fn query_entries(&self, q: EntryQuery) -> Pending<Page<EntrySummary>>;
    fn facets(&self, q: EntryQuery) -> Pending<Facets>;
    fn entry_detail(&self, id: EntryId) -> Pending<Option<EntryDetail>>;
    fn mark_seen(&self, id: EntryId);
    fn edit_original(&self, id: EntryId, text: String) -> Pending<u32>;
    fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Pending<()>;
    fn refine(&self, id: EntryId, style: RefineStyle) -> Pending<()>;
    fn patch_entry(&self, id: EntryId, p: EntryPatch) -> Pending<EntrySummary>;
    fn set_resource_state(&self, entry: EntryId, res: ResourceId, s: SuggestionState) -> Pending<()>;
    fn delete_entry(&self, id: EntryId, mode: DeleteMode) -> Pending<()>;
    fn resolve_duplicate(&self, id: EntryId, other: EntryId, merge: bool) -> Pending<()>;
    fn enrich(&self, id: EntryId, stages: StageSet, force: bool) -> Pending<()>;
    fn cancel_enrich(&self, id: EntryId) -> Pending<()>;
    fn suggest_for_passage(&self, doc: Option<DocId>, passage: String) -> Pending<Vec<Suggestion>>;
    fn find_sources_for_text(&self, text: String) -> StreamHandle<Vec<RankedResource>>;
    fn format_insert(&self, target: InsertTarget, format: InsertFormat, style: CiteStyle) -> Pending<InsertPayload>;
    fn complete_titles(&self, prefix: String, limit: u32) -> Pending<Vec<(EntryId, String)>>;
    fn resolve_cite_key(&self, key: String) -> Pending<Option<CiteTargetView>>;
    fn search_everything(&self, q: String, limit: u32) -> Pending<Vec<SearchHit>>;
    fn collections(&self) -> Pending<Vec<CollectionView>>;
    fn create_collection(&self, name: String, kind: CollectionKind) -> Pending<CollectionView>;
    fn rename_collection(&self, c: CollectionId, name: String) -> Pending<()>;
    fn remove_collection(&self, c: CollectionId) -> Pending<()>;
    fn add_to_collection(&self, c: CollectionId, e: EntryId) -> Pending<()>;
    fn remove_from_collection(&self, c: CollectionId, e: EntryId) -> Pending<()>;
    fn reorder_collection(&self, c: CollectionId, e: EntryId, after: Option<EntryId>) -> Pending<()>;
    fn library_tree(&self) -> Pending<Vec<LibraryNodeView>>;
    fn open_doc(&self, path: PathBuf) -> Pending<OpenedDoc>;
    fn new_doc(&self, dir: Option<PathBuf>, title: String) -> Pending<OpenedDoc>;
    fn create_folder(&self, parent: PathBuf, name: String) -> Pending<PathBuf>;
    fn rename_path(&self, from: PathBuf, to_name: String) -> Pending<PathBuf>;
    fn move_path(&self, from: PathBuf, to_dir: PathBuf) -> Pending<PathBuf>;
    fn trash_path(&self, path: PathBuf) -> Pending<PathBuf>;
    fn recent_docs(&self, limit: u32) -> Pending<Vec<RecentDoc>>;
    fn forget_recent(&self, doc: DocId) -> Pending<()>;
    fn save_doc(&self, doc: DocId, text: String, reason: SaveReason) -> Pending<SavedDoc>;
    fn save_doc_as(&self, doc: DocId, text: String, dest: PathBuf) -> Pending<SavedDoc>;
    fn text_in_file(&self, doc: DocId) -> Pending<FileText>;
    fn took_text(&self, doc: DocId, text: String, before: String) -> Pending<()>;
    fn record_insertion(&self, doc: DocId, payload: InsertPayload) -> Pending<()>;
    fn export_doc(&self, doc: DocId, text: String, fmt: ExportFormat, dest: PathBuf) -> Pending<()>;
    fn print_doc(&self, doc: DocId, text: String) -> Pending<PathBuf>;
    fn snapshots(&self, doc: DocId) -> Pending<Vec<SnapshotMeta>>;
    fn snapshot_now(&self, doc: DocId, text: String) -> Pending<SnapshotMeta>;
    fn snapshot_text(&self, doc: DocId, id: i64) -> Pending<String>;
    fn recovery_items(&self) -> Pending<Vec<RecoveryItem>>;
    fn resolve_recovery(&self, doc: DocId, choice: RecoveryChoice) -> Pending<Option<String>>;
    fn spell_config(&self) -> Pending<SpellConfig>;
    fn start_dialogue(&self, s: StartDialogue) -> Pending<DialogueView>;
    fn dialogue(&self, id: DialogueId) -> Pending<DialogueView>;
    fn list_dialogues(&self, q: DialogueQuery) -> Pending<Page<DialogueSummary>>;
    fn send_turn(&self, id: DialogueId, text: String, o: TurnOptions) -> Pending<TurnId>;
    fn regenerate(&self, id: DialogueId, o: TurnOptions) -> Pending<TurnId>;
    fn edit_and_resend(&self, id: DialogueId, turn: TurnId, text: String, o: TurnOptions) -> Pending<TurnId>;
    fn continue_reply(&self, id: DialogueId) -> Pending<TurnId>;
    fn stop_turn(&self, id: DialogueId) -> Pending<()>;
    fn dialogue_control(&self, id: DialogueId, c: DialogueControl) -> Pending<()>;
    fn harvest(&self, id: DialogueId) -> Pending<HarvestResult>;
    fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Pending<Vec<EntryId>>;
    fn critique_passage(&self, passage: String, base_offset: usize, focus: Option<CritiqueIssue>) -> Pending<Vec<CritiqueComment>>;
    fn answer_question(&self, id: QuestionId, choice: String, remember: bool) -> Pending<()>;
    fn retry(&self, job: JobId) -> Pending<()>;
    fn system_status(&self) -> Pending<SystemStatus>;
    fn model_inventory(&self) -> Pending<Vec<ModelStatus>>;
    fn pull_model(&self, name: String) -> StreamHandle<PullProgressView>;
    fn calibrate(&self) -> Pending<CalibrationResult>;
    fn benchmark(&self, model: String) -> Pending<CalibrationResult>;
    fn machine_facts(&self) -> Pending<MachineFacts>;
    fn prewarm(&self, role: ModelRole);
    fn set_attention(&self, a: Attention);
    fn settings(&self) -> Pending<Settings>;
    fn update_settings(&self, edit: SettingsEdit) -> Pending<Arc<Settings>>;
    fn secrets_status(&self) -> Pending<SecretsStatus>;
    fn update_secrets(&self, p: SecretsPatch) -> Pending<SecretsStatus>;
    fn download_gutenberg_catalog(&self) -> StreamHandle<PullProgressView>;
    fn retry_ollama(&self) -> Pending<()>;
    fn shutdown(&self, budget: Duration) -> Pending<ShutdownReport>;
    fn emergency_stop(&self);
}

#[cfg(feature = "fake")] pub mod fake {                                // todo!("api-fake")
    #[derive(Clone, Debug)]
    pub struct FakeScript { pub entries: Vec<EntryDetail>, pub dialogues: Vec<DialogueView>, pub tokens_per_s: f32,
        pub fail_rate: f32, pub host: HostState, pub latency: Duration, pub library: Vec<LibraryNodeView>,
        pub questions: Vec<UserQuestion>, pub fail_captures: u32 }
    pub fn start(script: FakeScript) -> Arc<dyn CoreApi>;
    pub fn sample_script() -> FakeScript;
}
#[cfg(feature = "conformance")] pub mod conformance {                  // todo!("api-fake")
    pub async fn run_all(api: Arc<dyn CoreApi>) -> Vec<(&'static str, Result<(), String>)>;
}
```

### Additions beyond §4.16 (additive)

| Item | Why |
|---|---|
| `PartialEq, Eq` on `CoreError`; `Display` + `std::error::Error` | tests compare errors; `?` into error chains |
| `CoreError::{new, core_stopped, internal, busy, is_busy}` and the three `*_TITLE` consts | one place for "core stopped" (dropped Resolver), "internal error" (caught panic) and Busy, so FakeCore, cb-core and the conformance suite agree on what a Busy error is |
| `FusedFuture` + `Debug` for `Pending`; `Resolver::is_canceled`; `Debug` for `Resolver` | `select!` in the UI; core may skip work nobody awaits |
| `StreamHandle::try_next`; `Debug` for `StreamHandle` | the cb-ui-kit event pump coalesces a burst without awaiting each item |
| `guard::guarded` written as `async fn` | identical to callers (edition 2024 `impl Future` captures `F` either way); clippy `manual_async_fn` rejects the `fn -> impl Future { async move {..} }` form |

### Behaviour notes (frozen with the code)

- `StreamHandle::cancel` (and `Drop`) runs the producer's closure at most once and also closes the channel, so a
  producer that ignores the closure still sees its next `send` fail. Items already buffered can still be received;
  then `next()` returns `None`. The closure may run after the producer finished, on the UI thread: it must be cheap,
  non-blocking and harmless when late.
- `guard` is lock-free and allocation-light: thread-locals for "main thread" and guarded depth (const-initialized
  `Cell`s, readable even during thread teardown), and the non-fatal queue is a static ring of 32 `ArcSwapOption`
  slots with a sequence counter (overflow overwrites the oldest; `drain_nonfatal` sorts by sequence).
- A panic hook runs on the panicking thread before unwinding, so the guarded depth is still raised there: a panic
  inside `guarded_call`/`guarded` classifies as non-fatal.

---

## cb-testkit (stubs frozen by scaffold; implemented by `testkit`)

`crates/cb-testkit` implements DESIGN.md §4.17 (dev-dependency only). Dependencies: `cb-types`, `hyper`,
`hyper-util`, `http-body-util`, `bytes`, `tokio`, `tokio-util`, `futures`, `serde`, `serde_json`, `jiff`, `tracing`
(dev: `tokio` with `test-util`). Speaks Ollama JSON through `serde_json::Value` (no cb-ollama dependency).

Module files (all private, re-exported at the crate root): `src/ollama.rs` (FakeOllama and its script types),
`src/scholar.rs` (FakeScholar, `Fault`), `src/invariants.rs` (the two assertion helpers), `src/fixtures.rs`
(`fixture`). Bodies are `todo!("testkit")` except the data types, `OllamaScript::default`,
`assert_no_unapproved_foreign_eviction` and `fixture`, which are complete (they are pure or trivial and downstream
units can use them now).

```rust
pub struct FakeOllama { /* hyper 1 server on 127.0.0.1:0, recorded requests */ }
impl FakeOllama {
    pub async fn start(script: OllamaScript) -> Self;
    pub fn base_url(&self) -> String;                                  // http://127.0.0.1:<port>, no trailing slash
    pub fn requests(&self) -> Vec<RecordedRequest>;
    pub fn disconnects(&self) -> u32;
    pub fn set_loaded(&self, models: Vec<FakeLoaded>);
    pub fn set_available(&self, up: bool);
    pub fn foreign_evictions(&self) -> Vec<(usize, String, EvictionKind)>;
}
#[derive(Clone, Debug, PartialEq)]
pub struct OllamaScript { pub version: String, pub models: Vec<FakeModel>, pub replies: Vec<(String, Vec<ScriptedReply>)>,
    pub tokens_per_s: f32, pub prefix_cache: bool, pub gpu_discovery_delay: Duration, pub max_loaded: u32, pub vram_bytes: u64 }
impl Default for OllamaScript;   // "0.40.22", no models/replies, 1000 tok/s, no prefix cache, no delay, max_loaded 3, 8 GiB
#[derive(Clone, Debug, PartialEq)]
pub enum ScriptedReply { Content(String), WithThinking { thinking: String, content: String }, Length(String),
    MidStreamError(String), DisconnectAfter(usize), ContextOverflow, Delay(Duration) }
#[derive(Clone, Debug, PartialEq)]
pub struct FakeModel { pub name: String, pub size: u64, pub capabilities: Vec<String>, pub thinking_values: Vec<serde_json::Value> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeLoaded { pub name: String, pub size: u64, pub size_vram: u64, pub context_length: u32,
    pub expires_at: Option<String>, pub foreign: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EvictionKind { KeepAliveZero, Reload, LruOrVram }
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedRequest { pub path: String, pub body: serde_json::Value, pub at: tokio::time::Instant }
pub fn assert_no_unapproved_foreign_eviction(evictions: &[(usize, String, EvictionKind)], approved: &[String]); // #[track_caller]
pub fn assert_ollama_invariants(reqs: &[RecordedRequest]);                                                     // #[track_caller]

pub struct FakeScholar { /* serves testdata/scholar/** by source + query; injects 429, 5xx, latency */ }
impl FakeScholar {
    pub async fn start() -> Self;
    pub fn base_urls(&self) -> BTreeMap<SourceId, String>;
    pub fn inject(&self, source: SourceId, fault: Fault);
    pub fn hits(&self) -> Vec<(SourceId, String)>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault { RateLimited { retry_after_s: u32 }, ServerError, Latency(Duration), Malformed }
pub fn fixture(rel: &str) -> Vec<u8>;   // <workspace>/testdata/<rel>; panics with the full path if missing; #[track_caller]
```

### Additions and choices beyond §4.17

| Item | Why |
|---|---|
| `RecordedRequest::at` is `tokio::time::Instant` (§4.17 says only `Instant`) | every FakeOllama consumer tests with `start_paused = true`; tokio's clock is the virtual one (`into_std()` converts) |
| `impl Default for OllamaScript` | §4.17 gives `max_loaded` a default of 3; the other values are scaffold's choice (the `testkit` unit may change values, not fields) |
| derives on every data type (above) | scripts are reused and compared in tests |
| `#[track_caller]` on both assertion helpers and `fixture` | failures point at the calling test |

---

## cb-llm (stubs frozen by scaffold; implemented by `llm`)

`crates/cb-llm` implements DESIGN.md §4.7 (with §6.2, §7.3, §7.4, §8.10). Dependencies: `cb-types`, `cb-settings`,
`cb-ollama`, `tokio`, `tokio-util`, `futures`, `async-channel`, `arc-swap`, `serde`, `serde_json`, `thiserror`,
`tracing`, `jiff` (dev: `cb-testkit`, tokio `test-util`, `proptest`). Feature `testing` exposes `gate::FakeAsker`
(cb-enrich, cb-dialogue, cb-semantic and cb-core enable it under `[dev-dependencies]`). Everything is re-exported at
the crate root except the lifecycle gate, which is the public module `cb_llm::gate`. Stub bodies are `todo!("llm")`
except the trivial ones marked `implemented` below.

Module files: `src/lib.rs` (re-exports + contract tests), `src/gate.rs` (public; the ONLY file allowed to call
`OllamaClient::unload`/`load`), `src/gate/fake.rs` (`FakeAsker`, cfg `test` or feature `testing`), `src/seams.rs`
(`ModelUseSink`, `Asker`), `src/profiles.rs` (`ModelProfiles`, `LanePolicy`, `effective_profiles`), `src/job.rs`
(`GenRequest`, `GenEvent`, `GenOutcome`, `DoneReasonT`, `JobHandle`, `Validated`, `EmbedKind`), `src/scheduler.rs`
(`Scheduler`, `SchedulerStatus`, `LaneHealth`), `src/error.rs` (`LlmError`), `src/estimator.rs` (`TokenEstimator`),
`src/partial_json.rs` (`PartialJsonString`), `src/repair.rs` (`local_json_repair`), `src/request.rs` (`build_chat`).
The `llm` unit adds private modules (lanes, router, ladder, calibration, Deep, polling) as it needs them.

```rust
pub use cb_types::CoResidencyReport;

#[derive(Clone, Debug, PartialEq)]
pub struct ModelProfiles { pub primary: ModelProfile, pub fast: ModelProfile, pub embed: Option<EmbedProfile>, pub deep: Option<ModelProfile> }
#[derive(Clone, Debug, PartialEq)]
pub struct LanePolicy { pub single_gpu_lane: bool, pub pause_cpu_lane_during_dialogue: bool, pub single_model_mode: bool,
    pub gpu_for_background: GpuBackgroundPolicy, pub gpu_reservation_secs: u32, pub allow_evict_foreign: Option<bool> }
pub fn effective_profiles(s: &Settings, facts: &MachineFacts, host_mode: &str, kv_cache: &str, primary_installed: bool)
    -> (ModelProfiles, LanePolicy);                                   // Settings = cb_types::Settings

pub trait ModelUseSink: Send + Sync {
    fn instance(&self) -> u64; fn loaded_by_us(&self, model: &str, instance: u64);
    fn unloaded(&self, model: &str); fn is_ours(&self, model: &str) -> bool; }
pub trait Asker: Send + Sync { fn ask(&self, q: UserQuestion) -> BoxFuture<'static, Option<(String /* choice */, bool /* remember */)>>; }

pub mod gate {
    pub const CHOICE_ALLOW: &str = "allow";                          // additive: choice ids of gate questions
    pub const CHOICE_DENY: &str = "deny";
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum Purpose { Interactive, UserInitiated, Background, Quit }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum Placement { Gpu, Cpu }
    #[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Residency { Absent, Ours, Foreign { on_gpu: bool, expiry: Option<cb_ollama::Expiry> } }
    #[derive(Clone, Debug, PartialEq, Eq)] pub enum Admission { Ready, WillLoad, Defer { model: String, recheck: Duration }, Refused { model: String } }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum UnloadOutcome { Unloaded, NotResident, SkippedForeign, Refused }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum LoadObservation { Done { load_duration_ms: u64 }, Interrupted }
    #[derive(Clone)] pub struct ModelGate { /* Arc<inner>: client, sink, asker, allow_evict_foreign: ArcSwap<Option<bool>> */ }
    impl ModelGate {
        pub fn new(client: OllamaClient, sink: Arc<dyn ModelUseSink>, asker: Arc<dyn Asker>, allow_evict_foreign: Option<bool>) -> Self;  // implemented
        pub fn set_allow_evict_foreign(&self, v: Option<bool>);                                                  // implemented
        pub async fn admit(&self, model: &str, load: &LoadOptions, placement: Placement, purpose: Purpose) -> Admission;
        pub async fn unload(&self, model: &str, purpose: Purpose) -> UnloadOutcome;
        pub async fn after_load(&self, model: &str, pre: &[RunningModel], outcome: LoadObservation) -> Vec<String>;
    }
    #[cfg(any(test, feature = "testing"))]                            // implemented (test support)
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum FakeAnswer { Allow, Deny, Dismiss }
    #[cfg(any(test, feature = "testing"))]
    #[derive(Debug, Default)] pub struct FakeAsker { /* Mutex<scripts, remember, questions, approved> */ }
    impl FakeAsker {
        pub fn new() -> Self;                                         // dismisses every question until scripted
        pub fn with_answers(self, model: &str, answers: impl IntoIterator<Item = FakeAnswer>) -> Self;  // in order, last repeats
        pub fn with_remember(self, remember: bool) -> Self;           // "Remember" ticked on Allow/Deny answers
        pub fn set_answers(&self, model: &str, answers: impl IntoIterator<Item = FakeAnswer>);
        pub fn questions(&self) -> Vec<UserQuestion>;
        pub fn approved(&self) -> Vec<String>;                        // the `approved` arg of assert_no_unapproved_foreign_eviction
    }
    impl Asker for FakeAsker;
}

#[derive(Clone, Debug, PartialEq)]
pub struct GenRequest { pub task: TaskKind, pub priority: Priority, pub models: Vec<ModelRole>, pub messages: Vec<ChatMessage>,
    pub think: bool, pub sampling: Sampling, pub format: Option<serde_json::Value>, pub family: &'static str, pub owner: JobOwner }
#[derive(Clone, Debug, PartialEq)]
pub enum GenEvent { Queued { position: u32 }, Loading { model: String }, Started { model: String, lane: Lane },
    Restarted { lane: Lane }, Thinking(String), Content(String), Done(GenOutcome) }
#[derive(Clone, Debug, PartialEq)]
pub struct GenOutcome { pub model: String, pub lane: Lane, pub text: String, pub thinking: Option<String>,
    pub done_reason: DoneReasonT, pub metrics: GenMetrics }
#[derive(Clone, Debug, PartialEq, Eq, Hash)] pub enum DoneReasonT { Stop, Length, Other(String) }
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum LlmError { Unavailable(String), Ollama(String), Invalid { issues: Vec<ValidationIssue>, raw: String }, Truncated,
    Cancelled, ContextOverflow { estimated: u32, limit: u32 }, CallCapReached, ShuttingDown, ForeignModel { model: String } }
    // ForeignModel displays "Another app is using <model>, so this wasn't sent." (§7.4 inline text; tested)
#[derive(Debug)] #[must_use = "dropping a JobHandle cancels the job"]
pub struct JobHandle { pub id: JobId, pub events: async_channel::Receiver<GenEvent> /* bounded 64, coalesced */, /* private: CancellationToken */ }
impl JobHandle { pub fn cancel(&self) /* implemented */; pub async fn finish(self) -> Result<GenOutcome, LlmError>; }
impl Drop for JobHandle { fn drop(&mut self); }                       // implemented: cancels the job's token
#[derive(Clone, Debug, PartialEq)]
pub struct Validated<T> { pub value: T, pub model: String, pub lane: Lane, pub attempts: u8, pub repaired: bool,
    pub degraded: bool, pub raw: String, pub metrics: GenMetrics }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum EmbedKind { Document, Query { instruct: &'static str } }
#[derive(Clone, Debug, PartialEq)]
pub struct LaneHealth { pub lane: Lane, pub resident: bool, pub vram_ratio: Option<f32>, pub vram_baseline: Option<f32>,
    pub spilled: bool, pub tok_s_ema: Option<f32>, pub prefill_tok_s_ema: Option<f32> }
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SchedulerStatus { pub lanes: Vec<LaneStatus>, pub health: Vec<LaneHealth>, pub dialogue_reserved_until: Option<Timestamp>,
    pub single_gpu_lane: bool, pub single_model_mode: bool, pub deep_active: bool, pub eviction_observed: bool,
    pub waiting_on_foreign: Vec<String> }

#[derive(Clone)] pub struct Scheduler { /* Arc<inner>, incl. the gate::ModelGate */ }
impl Scheduler {
    pub fn new(client: OllamaClient, profiles: ModelProfiles, policy: LanePolicy, host: tokio::sync::watch::Receiver<HostState>,
               sink: Arc<dyn ModelUseSink>, asker: Arc<dyn Asker>, audit: Arc<dyn Fn(LlmAuditRecord) + Send + Sync>,
               rt: &tokio::runtime::Handle) -> Self;
    pub fn submit(&self, req: GenRequest) -> JobHandle;
    pub async fn structured<T: StructuredOutput>(&self, p: PromptRequest, priority: Priority, models: Vec<ModelRole>, owner: JobOwner)
        -> Result<Validated<T>, LlmError>;
    pub async fn structured_streaming<T: StructuredOutput>(&self, p: PromptRequest, priority: Priority, models: Vec<ModelRole>,
        owner: JobOwner, field: &'static str, on_text: Box<dyn Fn(&str) + Send + Sync>) -> Result<Validated<T>, LlmError>;
    pub async fn embed(&self, texts: Vec<String>, kind: EmbedKind, priority: Priority) -> Result<Vec<Vec<f32>>, LlmError>;
    pub fn cancel_owner(&self, owner: JobOwner);
    pub fn set_attention(&self, a: Attention);
    pub fn prewarm(&self, role: ModelRole);
    pub async fn calibrate_primary(&self, floor_tok_s: f32) -> Result<CalibrationResult, LlmError>;
    pub async fn probe_co_residency(&self) -> Result<CoResidencyReport, LlmError>;
    pub async fn enter_deep(&self) -> Result<(), LlmError>;
    pub async fn leave_deep(&self);
    pub fn estimator(&self) -> &TokenEstimator;                       // implemented (field access)
    pub fn status(&self) -> tokio::sync::watch::Receiver<SchedulerStatus>;  // implemented (watch::Sender::subscribe)
    pub async fn update_profiles(&self, p: ModelProfiles, policy: LanePolicy);
    pub async fn shutdown(&self);
    pub async fn release_models(&self, per_model: Duration) -> Vec<String>;
}

#[derive(Debug, Default)] pub struct TokenEstimator { /* ArcSwap<HashMap<String, f32>> */ }
impl TokenEstimator {
    pub const SEED_CHARS_PER_TOKEN: f32 = 3.2;                        // additive
    pub fn estimate(&self, model: &str, text: &str) -> u32;
    pub fn observe(&self, model: &str, prompt_chars: usize, prompt_tokens: u32, cached_tokens: u32);
}
#[derive(Clone, Debug)] pub struct PartialJsonString { /* private scanner state */ }
impl PartialJsonString { pub fn new(field: &'static str) -> Self; pub fn push(&mut self, chunk: &str) -> Option<String>; }
pub fn local_json_repair(raw: &str) -> Option<String>;
pub fn build_chat(profile: &ModelProfile, msgs: &[ChatMessage], think: cb_ollama::Think, s: &Sampling,
    format: Option<serde_json::Value>) -> cb_ollama::ChatRequest;
```

### Additions and choices beyond §4.7

| Item | Why |
|---|---|
| `gate::CHOICE_ALLOW` (`"allow"`) / `gate::CHOICE_DENY` (`"deny"`) | the choice ids every gate `UserQuestion` offers; `FakeAsker` answers with them and any other fake `Asker` can too |
| `gate::FakeAnswer` and the `FakeAsker` methods above (implemented now) | §4.7 only names "scripted answers per model: Allow, Deny, Dismiss; records every UserQuestion"; `approved()` feeds `cb_testkit::assert_no_unapproved_foreign_eviction` |
| `TokenEstimator::SEED_CHARS_PER_TOKEN` (3.2), `Default` on `TokenEstimator` and `SchedulerStatus` | the §4.7/§8.9 seed in one place; natural empty values (`watch::channel(SchedulerStatus::default())`) |
| derives on every data type (above); `thiserror` messages on `LlmError` | tests compare events and errors; `LlmError` is `Clone` so coalesced gate answers and retries can share one error |
| `#[must_use]` on `JobHandle` | dropping it cancels the job (§6.2), so an ignored `submit()` result is always a bug |
| contract tests in `src/lib.rs` | `Scheduler`, `ModelGate`, `JobHandle`, `TokenEstimator`, `LlmError`, `FakeAsker` are `Send + Sync`; every async method's future (`structured`, `structured_streaming`, `embed`, `calibrate_primary`, `probe_co_residency`, `enter_deep`, `leave_deep`, `update_profiles`, `shutdown`, `release_models`, `JobHandle::finish`, `admit`, `unload`, `after_load`) is `Send`, because cb-core spawns them on its multi-threaded runtime |

Notes:
- Stub lint convention (same as cb-ollama, cb-settings): each module with `todo!()` bodies carries
  `#![expect(unused_variables, reason = ..)]`, and the stub-only private state (`GateInner`, `SchedulerInner`,
  `TokenEstimator`'s map, `PartialJsonString`'s field) carries `#[expect(dead_code, ..)]`. Once implemented, the
  expectation is unfulfilled and `-D warnings` fails, so the `llm` unit deletes the attributes.
- `FakeAsker` has to infer which model a question is about, because `UserQuestion` (§4.1) carries no model field:
  among the scripted models it picks the one named first in the title, then the body (ties: the longest name). The
  gate's questions must therefore name the FOREIGN model first ("Another app has llama3:8b loaded. Unload it and load
  qwen3.5:9b?"). Unscripted questions are dismissed (`None`). Possible future contract change (not requested now): a
  `subject: Option<String>` field on `UserQuestion` would make this structural.
- `gate::Placement` shares its name with `cb_types::Placement` (an entry's placement filter); they never meet because
  the gate's is only reachable as `cb_llm::gate::Placement`. Avoid glob-importing both `cb_types::*` and
  `cb_llm::gate::*` in one module.
- `gate::Residency` is not used by any frozen signature (it is the gate's view of an `/api/ps` snapshot); kept public
  as §4.7 lists it.
- `GenEvent::Done` carries only success; failures are returned by `JobHandle::finish` (the event channel closes).
  `JobHandle` has no public constructor: only `Scheduler::submit` makes one, so dependents test against the real
  scheduler with FakeOllama (§12).
- `LanePolicy::allow_evict_foreign` and `ModelGate::set_allow_evict_foreign` carry the same setting:
  `update_profiles` is expected to forward the policy value to the gate.
- No `From<cb_ollama::OllamaError> for LlmError` yet; the `llm` unit may add it (additive).

---

## cb-ollama (stubs frozen by scaffold; implemented by `ollama`)

`crates/cb-ollama` implements DESIGN.md §4.5 (with §7.2, §7.3, §7.4, §8.10). No internal dependencies. Dependencies:
`reqwest`, `serde`, `serde_json`, `futures`, `tokio`, `tokio-util`, `thiserror`, `tracing`, `jiff`, `arc-swap`, `bytes`
(dev: `cb-testkit`, tokio `test-util`). Every public item is re-exported at the crate root (`cb_ollama::ChatRequest`);
the modules are private. Stub bodies are `todo!("ollama")` except the ones marked `implemented` below.

Module files: `src/lib.rs` (re-exports + contract tests), `src/client.rs` (`OllamaClient`), `src/wire.rs` (`Think`,
`KeepAlive`, `LoadOptions`, `SamplingOptions`, `WireMessage`, private `WireOptions`, `ChatRequest`, `EmbedRequest`),
`src/response.rs` (`DoneReason`, `RawMetrics`, `ChatDelta`, `ChatStream`, `ModelInfo`, `RunningModel`, `Expiry`,
`ShowInfo`, `PullProgress`), `src/ndjson.rs` (`NdjsonDecoder`), `src/pull.rs` (`PullAggregator`, `PullSummary`),
`src/error.rs` (`OllamaError`).

```rust
#[derive(Clone)] pub struct OllamaClient { /* Arc<{ http: reqwest::Client (.no_proxy(), connect_timeout 2 s), base_url: ArcSwap<String> }> */ }
impl fmt::Debug for OllamaClient;                                     // additive: prints base_url
impl OllamaClient {
    pub fn new(base_url: &str) -> Result<Self, OllamaError>;           // implemented: trims a trailing '/', Err(Connect) if the URL does not parse
    pub fn base_url(&self) -> String;                                 // implemented
    pub fn set_base_url(&self, url: &str);                            // implemented: every clone follows
    pub async fn version(&self, timeout: Duration) -> Result<String, OllamaError>;
    pub async fn tags(&self) -> Result<Vec<ModelInfo>, OllamaError>;
    pub async fn ps(&self) -> Result<Vec<RunningModel>, OllamaError>;
    pub async fn show(&self, model: &str) -> Result<ShowInfo, OllamaError>;
    pub async fn chat_stream(&self, req: ChatRequest, cancel: CancellationToken) -> Result<ChatStream, OllamaError>;
    pub async fn embed(&self, req: EmbedRequest, cancel: CancellationToken) -> Result<Vec<Vec<f32>>, OllamaError>;
    pub async fn load(&self, model: &str, load: &LoadOptions, keep_alive: KeepAlive) -> Result<RawMetrics, OllamaError>;
    pub async fn unload(&self, model: &str, timeout: Duration) -> Result<(), OllamaError>;   // only cb_llm::gate (xtask guard)
    pub fn pull(&self, model: &str, cancel: CancellationToken)
        -> Pin<Box<dyn futures::Stream<Item = Result<PullProgress, OllamaError>> + Send>>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)] #[serde(untagged)] pub enum Think { Bool(bool), Level(String) }
#[derive(Debug, Clone, PartialEq, Serialize)] #[serde(untagged)] pub enum KeepAlive { Seconds(f64), Duration(String) }
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoadOptions { num_ctx: u32, num_gpu: Option<i32>, num_thread: Option<u32>, draft_num_predict: Option<i32> }  // None omitted
impl LoadOptions {
    pub fn new(num_ctx: u32, num_gpu: Option<i32>, num_thread: Option<u32>, draft_num_predict: Option<i32>) -> Self;  // implemented
    pub fn num_ctx(&self) -> u32;                                     // implemented
}
#[derive(Debug, Clone, Default, PartialEq, Serialize)]               // every field omitted when None
pub struct SamplingOptions { pub temperature: Option<f32>, pub top_p: Option<f32>, pub top_k: Option<u32>, pub min_p: Option<f32>,
    pub presence_penalty: Option<f32>, pub frequency_penalty: Option<f32>, pub repeat_penalty: Option<f32>,
    pub repeat_last_n: Option<i32>, pub seed: Option<i64>, pub num_predict: Option<i32>, pub stop: Option<Vec<String>> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize)] pub struct WireMessage { pub role: String, pub content: String }
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatRequest { model: String, messages: Vec<WireMessage>, stream: bool, think: Think,
    format: Option<serde_json::Value> /* omitted when None */, options: WireOptions /* private: LoadOptions + SamplingOptions, both flattened */,
    keep_alive: KeepAlive, truncate: bool, shift: bool }
impl ChatRequest {                                                    // all implemented (pure data)
    pub fn new(model: impl Into<String>, messages: Vec<WireMessage>, think: Think, load: &LoadOptions) -> Self;
        // stream=true, truncate=false, shift=false, default sampling, no format, keep_alive "5m" (Ollama's default) until set
    pub fn format(self, schema: serde_json::Value) -> Self;
    pub fn sampling(self, s: SamplingOptions) -> Self;                // never touches the load options
    pub fn keep_alive(self, k: KeepAlive) -> Self;
    pub fn model(&self) -> &str;
    pub fn load_options(&self) -> &LoadOptions;
}
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EmbedRequest { model: String, input: Vec<String>, dimensions: Option<u32> /* omitted when None */, truncate: bool,
    options: WireOptions, keep_alive: KeepAlive }
impl EmbedRequest {                                                   // all implemented (pure data)
    pub fn new(model: impl Into<String>, input: Vec<String>, dimensions: Option<u32>, load: &LoadOptions) -> Self;  // truncate=true, keep_alive "5m" until set
    pub fn keep_alive(self, k: KeepAlive) -> Self;                    // additive
    pub fn model(&self) -> &str;                                      // additive
    pub fn load_options(&self) -> &LoadOptions;                       // additive
}

#[derive(Debug, Clone, PartialEq, Eq)] pub enum DoneReason { Stop, Length, Load, Unload, Other(String) }
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawMetrics { pub total_duration: Option<u64>, pub load_duration: Option<u64>, pub prompt_eval_count: Option<u32>,
    pub prompt_eval_cached_count: Option<u32>, pub prompt_eval_duration: Option<u64>, pub eval_count: Option<u32>,
    pub eval_duration: Option<u64> }                                  // durations in ns
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatDelta { Thinking(String), Content(String), Done { reason: DoneReason, metrics: RawMetrics } }
pub type ChatStream = Pin<Box<dyn futures::Stream<Item = Result<ChatDelta, OllamaError>> + Send>>;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo { pub name: String, pub digest: String, pub size: u64, pub family: String, pub parameter_size: String,
    pub quantization: String, pub context_length: Option<u32>, pub capabilities: Vec<String> }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningModel { pub name: String, pub size: u64, pub size_vram: u64, pub context_length: u32, pub expires_at: String }
impl RunningModel {
    pub fn vram_ratio(&self) -> f32;                                  // implemented: size_vram / size, 0 when size is 0
    pub fn remaining(&self, now: jiff::Timestamp) -> Option<Expiry>;  // None = unparseable; > 1 year ahead = Never
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum Expiry { Never, In(Duration) }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowInfo { pub capabilities: Vec<String>, pub thinking_values: Vec<serde_json::Value>,
    pub thinking_default: Option<serde_json::Value>, pub parameters: String, pub requires: Option<String>,
    pub context_length: Option<u32>, pub embedding_length: Option<u32> }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullProgress { pub status: String, pub digest: Option<String>, pub total: Option<u64>, pub completed: Option<u64> }

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OllamaError { Connect(String), Timeout, Http { status: u16, message: String }, ModelNotFound(String),
    StreamError(String), Incomplete, Cancelled, Decode(String), ContextOverflow(String) }
impl OllamaError { pub fn is_transient(&self) -> bool; }

#[derive(Debug, Default)] pub struct NdjsonDecoder { /* buf: Vec<u8> */ }
impl NdjsonDecoder {
    pub fn new() -> Self;                                             // implemented
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Result<serde_json::Value, OllamaError>>;
    pub fn finish(self) -> Result<(), OllamaError>;
}
#[derive(Debug, Default)] pub struct PullAggregator { /* per-digest totals */ }
impl PullAggregator { pub fn new() -> Self /* implemented */; pub fn push(&mut self, p: &PullProgress) -> PullSummary; }
#[derive(Debug, Clone, PartialEq)]
pub struct PullSummary { pub status: String, pub completed: u64, pub total: u64, pub bytes_per_s: f64, pub eta_s: Option<u64>, pub done: bool }
```

### Additions and choices beyond §4.5

| Item | Why |
|---|---|
| `EmbedRequest::{keep_alive, model, load_options}` | §4.5 gives `EmbedRequest` a `keep_alive` field but no way to set it, so the embed profile's finite keep_alive (30m, §7.4) could never be sent; the readers mirror `ChatRequest`'s for the gate and invariant tests |
| `Serialize` on `EmbedRequest` | it is a request body (§4.5 omits the derive) |
| `Debug`/`Clone`/`PartialEq` (and `Eq` where the fields allow) on every data type; `Copy` on `Expiry`; `Default` on `NdjsonDecoder`, `PullAggregator`; `Debug` for `OllamaClient` | tests compare values; `cb_llm::gate::Residency` is `Copy` and embeds `Option<Expiry>`; `new()` without `Default` fails clippy |
| `OllamaError: Clone + PartialEq + Eq` with `thiserror` messages | §11 (every error enum is `Clone`); tests compare errors |
| contract tests in `src/lib.rs` | `OllamaClient`, `OllamaError`, `ChatRequest`, `EmbedRequest` are `Send + Sync`; every clone follows `set_base_url` |

Notes:
- Stub lint convention: modules and functions with `todo!()` bodies carry `#[expect(unused_variables, ..)]`, and the
  stub-only private state (`Inner::http`, `NdjsonDecoder::buf`, `PullAggregator::per_digest`) carries
  `#[expect(dead_code, ..)]`. Once implemented, the expectation is unfulfilled and `-D warnings` fails, so the `ollama`
  unit deletes the attributes.
- `ChatRequest`, `EmbedRequest` and `LoadOptions` are implemented as pure data. Their serde layout (field order;
  `None` load and sampling options omitted; `format` and `dimensions` omitted when `None`; `keep_alive` default
  `"5m"`, Ollama's own default, until the caller sets the profile's value) is a scaffold choice: the `ollama` unit owns
  the golden JSON and may change private serde details, but not the public API.
- The response types have no serde derives: `/api/tags` nests `family`, `parameter_size` and `quantization` under
  `details`, so the `ollama` unit decodes through private wire structs.
- `OllamaClient::version`/`tags` futures must stay `Send`: cb-ollama-host's `impl Prober for OllamaClient` boxes them
  with `FutureExt::boxed` (a compile-time check).

---

## cb-ollama-host (stubs frozen by scaffold; implemented by `ollama-host`)

`crates/cb-ollama-host` implements DESIGN.md §4.6 (with §7.1, §7.3, §7.4). Dependencies: `cb-types`, `cb-ollama`,
`tokio`, `futures`, `arc-swap`, `thiserror`, `tracing`, `process-wrap`, `sysinfo`, `windows-sys`, `rusqlite` (dev: tokio
`test-util`, `tempfile`). Feature `test-util` exposes `KillTarget::Fake` (cb-core enables it under
`[dev-dependencies]`). Every public item is re-exported at the crate root; the modules are private. Stub bodies are
`todo!("ollama-host")` except the ones marked `implemented` below.

Module files: `src/lib.rs` (re-exports + contract tests), `src/resolve.rs` (`ResolvedHost`, `HostSource`,
`resolve_host`), `src/config.rs` (`HostConfig`), `src/seams.rs` (`Prober` + its impl for `OllamaClient`,
`ServerChild`, `Spawner`, `ProcessScan`, `ModelsDirHint`, `HostDeps`), `src/handle.rs` (`HostHandle` and its private
inner), `src/supervisor.rs` (private: the §7.1 state machine; empty), `src/kill.rs` (`KillTarget`, `KillSwitch`),
`src/child.rs` (`OwnedChild`, the "ollama-reaper" thread), `src/spawn.rs` (`ProcessWrapSpawner`), `src/scan.rs`
(`SystemScan`), `src/sys.rs` (`free_disk_bytes`, `free_ram_bytes`), `src/error.rs` (`HostError`). The `ollama-host`
unit adds private modules as it needs them (unsafe Win32 registry access goes in a module with `#[allow(unsafe_code)]`).

```rust
pub use cb_types::ShutdownReport;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedHost { pub base_url: String, pub bind: Option<String> /* "127.0.0.1:<port>"; None = probe-only */, pub source: HostSource }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub enum HostSource { Settings, Env, Default }
pub fn resolve_host(setting: Option<&str>, env_ollama_host: Option<&str>) -> ResolvedHost;

#[derive(Debug, Clone)]
pub struct HostConfig { pub host: ResolvedHost, pub exe_override: Option<PathBuf>, pub allow_spawn: bool, pub serve_log: PathBuf,
    pub readiness_timeout: Duration, pub poll_interval: Duration, pub probe_timeout: Duration, pub tray_wait: Duration,
    pub expected_models: Vec<String>, pub extra_env: Vec<(String, String)> }
impl HostConfig { pub fn new(host: ResolvedHost, serve_log: PathBuf) -> Self; }   // additive, implemented: 60 s / 250 ms / 10 s / 15 s, allow_spawn

pub trait Prober: Send + Sync {
    fn version(&self, timeout: Duration) -> BoxFuture<'static, Result<String, OllamaError>>;
    fn tags(&self) -> BoxFuture<'static, Result<Vec<ModelInfo>, OllamaError>>;
}
impl Prober for OllamaClient;                                         // implemented: forwards to the inherent methods
pub trait ServerChild: Send { fn pid(&self) -> u32; fn try_wait(&mut self) -> io::Result<Option<i32>>; }
pub trait Spawner: Send + Sync {
    fn spawn(&self, exe: &Path, env: &[(String, String)], log: &Path) -> io::Result<(Box<dyn ServerChild>, KillTarget)>;
}
pub trait ProcessScan: Send + Sync {
    fn tray_running(&self) -> bool; fn tray_installed(&self) -> bool; fn installer_running(&self) -> bool;
    fn locate_exe(&self, override_: Option<&Path>) -> Option<PathBuf>; fn models_dir_hint(&self) -> ModelsDirHint;
    fn port_free(&self, bind: &str) -> bool; fn free_loopback_port(&self) -> Option<u16>;
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelsDirHint { EnvVar(PathBuf), TrayCustom(PathBuf), Default { has_models: bool } }
#[derive(Clone)] pub struct HostDeps { pub prober: Arc<dyn Prober>, pub spawner: Arc<dyn Spawner>, pub scan: Arc<dyn ProcessScan> }
impl HostDeps { pub fn real(client: OllamaClient) -> Self; }          // implemented: client + ProcessWrapSpawner + SystemScan

#[derive(Clone)] pub struct HostHandle { /* Arc<inner>: state watch::Sender, instance AtomicU64, ours Mutex<HashSet>,
                                            child slot std::sync::Mutex<Option<OwnedChild>>, shutting_down AtomicBool, KillSwitch */ }
impl HostHandle {
    pub fn start(cfg: HostConfig, deps: HostDeps, kill: KillSwitch, rt: &tokio::runtime::Handle) -> HostHandle;  // never blocks
    pub fn state(&self) -> HostState;
    pub fn watch(&self) -> tokio::sync::watch::Receiver<HostState>;
    pub fn instance(&self) -> u64;
    pub fn note_loaded_by_us(&self, model: &str, instance: u64);      // ignored when `instance` is stale
    pub fn note_unloaded(&self, model: &str);
    pub fn is_ours(&self, model: &str) -> bool;
    pub fn ours(&self) -> Vec<String>;
    pub async fn retry_now(&self);
    pub fn begin_shutdown(&self);                                     // sync, lock-free, idempotent
    pub async fn graceful_shutdown(&self, budget: Duration) -> ShutdownReport;
}

#[derive(Debug, Clone)]
pub enum KillTarget { #[cfg(windows)] Job(process_wrap::std::JobObjectHandle),
    #[cfg(any(test, feature = "test-util"))] Fake(Arc<AtomicU32> /* terminate count */) }
#[derive(Debug, Clone, Default)] pub struct KillSwitch { /* Arc<{ fired: AtomicBool, target: ArcSwapOption<KillTarget> }> */ }
impl KillSwitch {
    pub fn new() -> Self;                                             // implemented
    pub fn arm(&self, t: KillTarget);
    pub fn disarm(&self);
    pub fn fire(&self) -> bool;
    pub fn is_armed(&self) -> bool;                                   // implemented
    pub fn is_fired(&self) -> bool;                                   // implemented
}
#[derive(Debug)] pub struct OwnedChild { /* child: Option<Box<dyn process_wrap::std::ChildWrapper>>, pid: u32 */ }
impl ServerChild for OwnedChild;                                      // pid() implemented
#[derive(Debug, Default)] pub struct ProcessWrapSpawner { /* private */ }   // additive (public)
impl ProcessWrapSpawner { pub fn new() -> Self; }                     // implemented
impl Spawner for ProcessWrapSpawner;
#[derive(Debug, Default)] pub struct SystemScan { /* private */ }     // additive (public)
impl SystemScan { pub fn new() -> Self; }                             // implemented
impl ProcessScan for SystemScan;
pub fn free_disk_bytes(path: &Path) -> Option<u64>;
pub fn free_ram_bytes() -> u64;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostError { NotInstalled, SpawnFailed(String), Unreachable(String), Stopping }   // §4.1 names it; defined here
```

### Additions and choices beyond §4.6

| Item | Why |
|---|---|
| `ProcessWrapSpawner`, `SystemScan` public (`new()`, `Default`, private fields) | §4.6 names them only as `HostDeps::real`'s seams; the gated Windows integration test (`CB_IT_OLLAMA_SPAWN=1`) and the "never launch anything else" test drive `ProcessWrapSpawner` directly |
| `HostConfig::new(host, serve_log)` | the design's timings in one place (readiness 60 s, poll 250 ms, probe 10 s, tray wait 15 s), `allow_spawn` on, empty `expected_models`/`extra_env`; fields stay public |
| `#[cfg(windows)]` on `KillTarget::Job` | process-wrap defines `JobObjectHandle` on Windows only |
| `Debug`/`Clone`/`PartialEq`/`Eq` derives on the data types; `Debug` + `Default` on `KillSwitch`; `Debug` + `Clone` on `KillTarget`; `Clone` on `HostDeps` | tests compare values; `new()` without `Default` fails clippy |
| `HostError: PartialEq + Eq` | tests compare errors |
| contract tests in `src/lib.rs` | `HostHandle`, `KillSwitch`, `KillTarget`, `HostDeps`, `HostError` are `Send + Sync`, `OwnedChild` is `Send`; a new `KillSwitch` is neither armed nor fired |

Notes:
- Stub lint convention as in cb-ollama (`#[expect(unused_variables | dead_code, ..)]` on stub items; the `ollama-host`
  unit deletes them as it implements).
- `HostConfig::extra_env` holds only variables added after the fixed environment the supervisor builds itself
  (`OLLAMA_HOST=<bind>`, `OLLAMA_NO_CLOUD=1`, `OLLAMA_NUM_PARALLEL=1`, `OLLAMA_MAX_LOADED_MODELS=3`, the
  `OLLAMA_MODELS` hint); cb-core puts the `owned_kv_cache_q8` pair there.
- `Spawner::spawn` returns `io::Result`, so `ProcessWrapSpawner`'s refusal of a non-`ollama.exe` name is
  `io::Error::other(HostError::SpawnFailed(..))` (the "SpawnFailed" of §4.6/§12).
- `OwnedChild` has no `Drop` impl yet; the `ollama-host` unit adds it with the "ollama-reaper" thread. Nothing can
  construct an `OwnedChild` before then.
- The supervisor cannot use `cb_api::guard::guarded` (§4.6 mentions it): the §3.2 DAG gives cb-ollama-host no cb-api
  dependency. It catches its own panics (`futures::FutureExt::catch_unwind` + `AssertUnwindSafe`); a panic on a tokio
  worker thread is never fatal to the panic hook anyway (§6.4).
- The Info notice "Port 11434 is used by another program; Common Book runs its own Ollama on <port>" has no channel in
  the frozen API (`HostHandle` exposes only `HostState`). cb-core can derive it: when the state becomes `Owned` and
  `client.base_url() != cfg.host.base_url`, the host fell back to a private port.
- **Contract-change request (not applied): `Prober::set_base_url`.** On the private-port fallback (§7.1) the
  supervisor must re-target the shared `OllamaClient` (and its own probes), but it only sees `Arc<dyn Prober>`, whose
  frozen methods are `version` and `tags`. Proposed: add `fn set_base_url(&self, url: &str);` to `Prober` (the
  `OllamaClient` impl forwards to the inherent method; `MockProber` records it), so the §12 test "OllamaClient::base_url()
  of every clone reflects it" can pass through the seam.

---

## cb-semantic (stubs frozen by scaffold; implemented by `semantic`)

`crates/cb-semantic` implements DESIGN.md §4.12 (§8.8 behaviour). Dependencies: `cb-types`, `cb-store`, `cb-llm`,
`tokio`, `futures`, `thiserror`, `tracing`, `xxhash-rust` (dev: `cb-testkit`, `cb-llm` `testing`, `cb-store`
`test-util`, `tokio` `test-util`). Stub bodies are `todo!("semantic")` except `dot` (final, one line). Every public item
is re-exported at the crate root; the modules are private.

Module files: `src/lib.rs`, `src/error.rs` (`SemanticError`), `src/table.rs` (`VectorTable`, `dot`, `top_k`),
`src/index.rs` (`SemanticIndex`, the threshold consts).

```rust
#[derive(Debug, Clone, thiserror::Error)]
pub enum SemanticError { Disabled, DimsMismatch { expected: u32, got: u32 }, Llm(#[from] LlmError),
    Store(#[from] StoreError), Cancelled }
#[derive(Clone, Debug, Default)]
pub struct VectorTable { pub owners: Vec<VecOwner>, pub data: Vec<f32>, pub dims: usize }   // VecOwner = cb_store::VecOwner
pub fn dot(a: &[f32], b: &[f32]) -> f32;                 // final: sum of products over the common length
pub fn top_k(q: &[f32], t: &VectorTable, k: usize, exclude: &dyn Fn(&VecOwner) -> bool) -> Vec<(usize, f32)>;
pub const RELATED_K: usize = 5;                           // additive
pub const RELATED_MIN_SCORE: f32 = 0.55;                  // additive
pub const NEAR_DUPLICATE_MIN_SCORE: f32 = 0.95;           // additive
#[derive(Clone)] pub struct SemanticIndex { /* private: Arc<{ store, sched, RwLock<VectorTable>, profile }> */ }
impl SemanticIndex {
    pub async fn load(store: Store, sched: Scheduler, profile: Option<EmbedProfile>) -> Result<Self, SemanticError>;
    pub async fn validate_dims(&self) -> Result<u32, SemanticError>;
    pub fn enabled(&self) -> bool;                                       // #[must_use]
    pub fn key(&self) -> Option<(String /* model */, u32 /* dims */)>;   // #[must_use]
    pub async fn embed_original(&self, entry: EntryId, version: u32, text: &str) -> Result<Vec<f32>, SemanticError>;
    pub async fn embed_refinement(&self, r: &Refinement) -> Result<Vec<f32>, SemanticError>;
    pub async fn embed_resources(&self, rs: &[Resource]) -> Result<Vec<Vec<f32>>, SemanticError>;
    pub async fn cosine_text(&self, a: &str, b: &str) -> Result<f32, SemanticError>;
    pub async fn related(&self, entry: EntryId, k: usize, min_score: f32) -> Result<Vec<(EntryId, f32)>, SemanticError>;
    pub async fn near_duplicates(&self, entry: EntryId) -> Result<Vec<(EntryId, f32)>, SemanticError>;
    pub async fn suggest_for_passage(&self, passage: &str, exclude: &[EntryId], k: usize)
        -> Result<Vec<(EntryId, f32, SuggestionWhy)>, SemanticError>;
    pub async fn backfill(&self, progress: Box<dyn Fn(u32, u32) + Send + Sync>) -> Result<u32, SemanticError>;
}
```

### Additions beyond §4.12 (additive)

| Item | Why |
|---|---|
| `RELATED_K` (5), `RELATED_MIN_SCORE` (0.55), `NEAR_DUPLICATE_MIN_SCORE` (0.95) | the §8.8 thresholds in one place: cb-enrich's Link stage calls `related(entry, RELATED_K, RELATED_MIN_SCORE)`, and cb-core's `BookContext` uses `related(.., 3, RELATED_MIN_SCORE)` (§8.9) |
| `Clone, Debug, Default` on `VectorTable` | an empty table for a disabled index; test fixtures |
| `From<LlmError>`, `From<StoreError>` for `SemanticError` (`#[from]`) | `?` in the implementation; the `thiserror` messages are values, not signatures |
| contract tests in `src/lib.rs` | `SemanticIndex`, `VectorTable`, `SemanticError` are `Send + Sync`; every async method's future is `Send` (cb-core and cb-enrich spawn them) |

Notes:
- Stub lint convention (as in cb-llm): `table.rs` and `index.rs` carry `#![expect(unused_variables, ..)]`, and the
  stub-only private state carries `#[expect(dead_code, ..)]`; the `semantic` unit deletes them when it implements the
  bodies (an unfulfilled expectation fails `-D warnings`).
- `top_k` documents its tie rule (equal scores keep the lower row index first) so "equals the naive implementation"
  (§12) is deterministic.
- `suggest_for_passage` never returns `Disabled`: without an embedder it uses FTS only (§8.8 step 6).

---

## cb-enrich (stubs frozen by scaffold; implemented by `enrich`)

`crates/cb-enrich` implements DESIGN.md §4.13 (§8 behaviour). Dependencies: `cb-types`, `cb-settings`, `cb-text`,
`cb-store`, `cb-llm`, `cb-prompts`, `cb-faithful`, `cb-scholar`, `cb-rank`, `cb-semantic`, `tokio`, `tokio-util`,
`futures`, `async-channel`, `serde`, `serde_json`, `thiserror`, `tracing`, `jiff` (dev: `cb-testkit`, `cb-llm`
`testing`, `cb-store` `test-util`, `tokio` `test-util`). Stub bodies are `todo!("enrich")` except
`EnrichLimits::default()` (final). Every public item is re-exported at the crate root; the modules are private.

Module files: `src/lib.rs`, `src/error.rs` (`EnrichError`), `src/enricher.rs` (`EnrichDeps`, `Enricher`,
`EnrichLimits`). The stage implementations are private modules the `enrich` unit adds.

```rust
pub use cb_types::{EventSink, StageSet};
#[derive(Debug, Clone, thiserror::Error)]
pub enum EnrichError { NotFound(EntryId), Store(#[from] StoreError), Llm(#[from] LlmError), Cancelled, ShuttingDown }
pub struct EnrichDeps { pub store: Store, pub sched: Scheduler, pub hub: ScholarHub, pub semantic: Option<SemanticIndex>,
    pub settings: tokio::sync::watch::Receiver<Settings>, pub events: Arc<dyn EventSink> }
#[derive(Clone)] pub struct Enricher { /* private: Arc<{ deps, limits }> */ }
impl Enricher {
    pub fn new(deps: EnrichDeps) -> Self;                                // #[must_use]; called inside cb-core's runtime
    pub fn on_captured(&self, entry: EntryId, priority: Priority);
    pub fn rerun(&self, entry: EntryId, stages: StageSet, force: bool);
    pub fn cancel(&self, entry: EntryId);
    pub async fn resume_pending(&self) -> Result<u32, EnrichError>;
    pub fn find_sources_for_text(&self, text: String) -> JobId;          // #[must_use]
    pub fn refine(&self, entry: EntryId, style: RefineStyle);
    pub fn pause(&self, paused: bool);
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnrichLimits { pub max_llm_calls_per_entry: u32, pub window: usize }
impl Default for EnrichLimits { /* { max_llm_calls_per_entry: 6, window: 4 } */ }
```

### Additions beyond §4.13 (additive)

| Item | Why |
|---|---|
| `Clone, Copy, Debug, PartialEq, Eq` and `Default` (6 calls, 4 in flight) on `EnrichLimits` | §4.13 gives the defaults in comments; `Settings::enrich.max_llm_calls_per_entry` overrides the cap |
| `From<StoreError>`, `From<LlmError>` for `EnrichError` (`#[from]`) | `?` in the implementation |
| contract tests in `src/lib.rs` | `Enricher`, `EnrichDeps`, `EnrichError` are `Send + Sync`; `resume_pending`'s future is `Send` |

Notes:
- Same stub lint convention: `enricher.rs` carries `#![expect(unused_variables, ..)]` and the private `Inner`
  `#[expect(dead_code, ..)]`.
- Open question (signature unchanged): "no embedder" can be expressed twice, as `EnrichDeps::semantic == None` or as
  `Some(index)` with `index.enabled() == false` (`SemanticIndex::load(.., None)` builds a disabled index). Proposal:
  cb-core always passes `Some(index)` and the enricher checks `enabled()` per stage, so turning the embedder on in
  Settings needs no new `Enricher`; `None` stays valid (tests) and means the same as disabled.

---

## cb-dialogue (stubs frozen by scaffold; implemented by `dialogue`)

`crates/cb-dialogue` implements DESIGN.md §4.14 (§8.9 behaviour). Dependencies: `cb-types`, `cb-settings`, `cb-text`,
`cb-store`, `cb-llm`, `cb-prompts`, `cb-faithful`, `tokio`, `tokio-util`, `futures`, `async-channel`, `serde`,
`serde_json`, `thiserror`, `tracing`, `jiff` (dev: `cb-testkit`, `cb-llm` `testing`, `cb-store` `test-util`, `tokio`
`test-util`, `proptest`). Stub bodies are `todo!("dialogue")` except `ContextBudget::{new, default}` and
`ModeState::new` (final). Every public item is re-exported at the crate root; the modules are private.

Module files: `src/lib.rs`, `src/error.rs` (`DialogueError`), `src/assemble.rs` (`ContextBudget`, `PromptPlan`,
`StoredTurn`, `assemble`), `src/phase.rs` (`ModeState`, `advance_phase`), `src/planner.rs` (`MovePlan`, `plan_move`),
`src/lint.rs` (`lint_reply`), `src/book.rs` (`BookContext`), `src/engine.rs` (`DialogueEngine`). Ledger folds,
harvest and critique are private modules the `dialogue` unit adds.

```rust
#[derive(Debug, Clone, thiserror::Error)]
pub enum DialogueError { Busy { dialogue: DialogueId, turn: TurnId }, NotFound(DialogueId), TurnNotFound(TurnId),
    NotEditable(String), ModelUnavailable(String), ContextOverflow { estimated: u32, limit: u32 },
    AwaitingAnswer(QuestionId), Llm(#[from] LlmError), Store(#[from] StoreError), Cancelled }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextBudget { pub num_ctx: u32, pub reserve_output: u32, pub max_seed: u32, pub max_context_block: u32,
    pub max_record: u32, pub min_verbatim_turns: u32, pub margin: f32, pub fold_trigger: f32 }
impl ContextBudget { pub fn new(num_ctx: u32, think: bool) -> Self; }   // additive; reserve_output 1200 (4096 with think),
                                                                         // 2000 / 600 / 800 / 6 / 0.08 / 0.85
impl Default for ContextBudget { /* ContextBudget::new(16384, false) */ }
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]               // persisted as dialogues.state_json
pub struct ModeState { pub mode: DialogueMode, pub phase_ix: usize, pub user_turns_in_phase: u32, pub turn: u32,
    pub moves_used: Vec<String>, pub card: BTreeMap<String, String>, pub challenge: Challenge,
    pub pending_mode_switch: bool, pub lints_for_next: Vec<String> }
impl ModeState { pub fn new(mode: DialogueMode, challenge: Challenge) -> Self; }   // additive; phase 0, turn 0, empty
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovePlan { pub move_id: Option<&'static str>, pub extra: Vec<String>, pub max_words: u32 }
pub fn plan_move(spec: &ModeSpec, state: &ModeState, last_user: &str, chosen: Option<&str>, length: LengthHint) -> MovePlan;
pub fn advance_phase(spec: &ModeSpec, state: &mut ModeState, chosen_move: Option<&str>);
pub fn lint_reply(spec: &ModeSpec, state: &mut ModeState, reply: &str) -> Vec<String>;   // ModeSpec = cb_prompts::dialogue::ModeSpec
#[derive(Clone, Debug, PartialEq)]
pub struct PromptPlan { pub system: String, pub history: Vec<ChatMessage>, pub new_user: ChatMessage, pub estimate: u32,
    pub report: ContextReport, pub needs_fold: Option<Range<u32>> }
pub fn assemble(stored_system: &str, turns: &[StoredTurn], new_user_text: &str, guide: &str,
    budget: &ContextBudget, est: &dyn Fn(&str) -> u32) -> Result<PromptPlan, LlmError>;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredTurn { pub n: u32, pub role: TurnRole, pub sent_content: String, pub status: TurnStatus, pub folded: bool }
pub trait BookContext: Send + Sync { fn context_block(&self, seed: &Seed) -> BoxFuture<'static, Option<String>>; }
#[derive(Clone)] pub struct DialogueEngine { /* private: Arc<{ store, sched, events, settings, book }> */ }
impl DialogueEngine {
    pub fn new(store: Store, sched: Scheduler, events: Arc<dyn EventSink>,
        settings: tokio::sync::watch::Receiver<Settings>, book: Arc<dyn BookContext>) -> Self;   // #[must_use]
    pub async fn start(&self, s: StartDialogue) -> Result<DialogueView, DialogueError>;
    pub async fn view(&self, id: DialogueId) -> Result<DialogueView, DialogueError>;
    pub async fn send(&self, id: DialogueId, text: String, opts: TurnOptions) -> Result<TurnId, DialogueError>;
    pub async fn regenerate(&self, id: DialogueId, opts: TurnOptions) -> Result<TurnId, DialogueError>;
    pub async fn edit_and_resend(&self, id: DialogueId, turn: TurnId, text: String, opts: TurnOptions)
        -> Result<TurnId, DialogueError>;
    pub async fn continue_reply(&self, id: DialogueId) -> Result<TurnId, DialogueError>;
    pub fn stop(&self, id: DialogueId);
    pub async fn control(&self, id: DialogueId, c: DialogueControl) -> Result<(), DialogueError>;
    pub async fn harvest(&self, id: DialogueId) -> Result<HarvestResult, DialogueError>;
    pub async fn save_insights(&self, id: DialogueId, picks: Vec<InsightCandidate>) -> Result<Vec<EntryId>, DialogueError>;
    pub async fn critique(&self, passage: String, base: usize, focus: Option<CritiqueIssue>)
        -> Result<Vec<CritiqueComment>, DialogueError>;
}
```

### Additions beyond §4.14 (additive)

| Item | Why |
|---|---|
| `ContextBudget::new(num_ctx, think)` and `Default` (16384, no think) | the §8.9 budget values in one place; `num_ctx` comes from the effective Primary (or Deep) profile |
| `ModeState::new(mode, challenge)` | `Challenge` has no `Default`, so `ModeState` cannot derive one |
| `Serialize, Deserialize` on `ModeState` | it is the `dialogues.state_json` payload (`Dialogues::save_state`) |
| derives on the data types above | property tests compare plans and states |
| `From<LlmError>`, `From<StoreError>` for `DialogueError` (`#[from]`) | `?`, including on `assemble`'s `LlmError` |
| contract tests in `src/lib.rs` | `DialogueEngine`, `DialogueError`, `ModeState`, `PromptPlan` are `Send + Sync`; every async method's future and `BookContext::context_block`'s future are `Send`; `ContextBudget::default()` equals §8.9; `ModeState` round-trips through JSON |

Notes:
- Same stub lint convention: every module with `todo!()` bodies carries `#![expect(unused_variables, ..)]`, and the
  engine's private `Inner` carries `#[expect(dead_code, ..)]`.
- `BookContext::context_block` returns the BODY of the `<book>` block (no tags): `cb_prompts::dialogue::system_message`
  and `GuideParts::book_change` add the tags.
- `assemble`'s new user message is `"{new_user_text}\n\n{guide}"` (§8.9 prompt layout; the opener turn's
  `sent_content` has the same shape).
- `ModeState` is stored JSON: a field added later must carry `#[serde(default)]` so older `state_json` rows still load
  (the struct itself cannot be `#[serde(default)]`, see above).
- `InsightCandidate::author()` has no model name (see the cb-types open question); `save_insights` uses
  `author_with(model)`.

---

## cb-scholar (stubs frozen by scaffold; implemented by `scholar-core` and `scholar-sources`)

`crates/cb-scholar` implements DESIGN.md §4.10. Dependencies: `cb-types`, `cb-settings`, `cb-text`, `reqwest`, `tokio`,
`tokio-util`, `futures`, `async-channel`, `serde`, `serde_json`, `thiserror`, `tracing`, `jiff`, `regex`, `strsim`,
`unicode-normalization`, `scraper`, `html2text`, `flate2` (dev: `cb-testkit`, `tokio` + `test-util`, `tempfile`).
`BoxFuture` is `futures::future::BoxFuture`; `CancellationToken` is `tokio_util::sync::CancellationToken`. Stub bodies
are `todo!("scholar-core")` / `todo!("scholar-sources")` except the source constructors, `sources::registry`,
`Endpoints::default`, `ScholarConfig::from_settings` and `Debug for ScholarHub`, which are complete.

Module files (ownership per §13). **scholar-core:** `src/lib.rs` (shared types below), `hub.rs` (`ScholarHub`,
`SourceEvent`), `pacer.rs` (`Pacer`, `PacerPermit`), `ratelimit.rs` (`RateGate`), `breaker.rs` (`Breaker`), `budget.rs`
(crate-private placeholder), `plan.rs` (`RetrievalPlan`, `plan_retrieval`, `plan_instant`), `cache.rs`
(`SourceCache`), `provenance.rs` (`ProvenanceInput`), `querylog.rs` (`QueryLogSink`), `sources/mod.rs`,
`sources/{openalex,wikipedia,wikiquote,wikidata}.rs`, `parse/mod.rs`, `parse/{openalex,wikimedia}.rs`.
**scholar-sources:** `sources/{sep,iep,openlibrary,gutenberg,crossref,semantic_scholar,core,doaj,arxiv,europepmc}.rs`,
`parse/{sep,iep,openlibrary,optin}.rs`, `gutenberg.rs`. The private modules are re-exported at the crate root
(`cb_scholar::Pacer`, `cb_scholar::ScholarHub`, `cb_scholar::plan_retrieval`, ...); `sources`, `parse` and `gutenberg`
are public modules.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)] #[serde(rename_all = "snake_case")]
pub enum QueryKind { Keyword, Semantic, Phrase, Entity }
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceQuery { pub text: String, pub kind: QueryKind, pub limit: u32, pub lang: String }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourcePolicy { pub min_interval: Duration, pub max_concurrency: u32, pub timeout: Duration,
    pub cost_usd: Option<f64>, pub cache_ttl: Duration /* ZERO = not cached */, pub host_group: Option<HostGroup> }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HostGroup { Wikimedia }
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SourceError { Http(u16), RateLimited { retry_after: Option<Duration> }, Timeout, BudgetExhausted { until: Timestamp },
    CircuitOpen { until: Timestamp }, Parse(String), Offline, Disabled, Private }
#[derive(Debug)] pub struct Pacer { /* min_interval, sem: Arc<Semaphore>, base: tokio::time::Instant, next_start_ms: AtomicU64 */ }
impl Pacer { pub fn new(min_interval: Duration, concurrency: u32) -> Self; pub async fn acquire(&self) -> PacerPermit;
    pub fn defer_until(&self, t: tokio::time::Instant); }
#[derive(Debug)] pub struct PacerPermit { /* _permit: OwnedSemaphorePermit */ }
#[derive(Debug)] pub struct RateGate { /* private */ }
#[derive(Debug)] pub struct Breaker { /* private */ }
pub trait SourceCache: Send + Sync {
    fn get(&self, source: SourceId, key: String) -> BoxFuture<'static, Option<Vec<Resource>>>;
    fn put(&self, source: SourceId, key: String, hits: Vec<Resource>, ttl: Duration) -> BoxFuture<'static, ()>;
    fn record_spend(&self, source: SourceId, cost: f64, remaining: Option<f64>) -> BoxFuture<'static, ()>;
    fn budget_today(&self, source: SourceId) -> BoxFuture<'static, Option<(f64, Option<f64>)>>;
}
pub trait QueryLogSink: Send + Sync { fn log(&self, entry: Option<EntryId>, rec: QueryLogEntry); }
pub trait GutenbergIndex: Send + Sync {
    fn search(&self, terms: String, limit: u32) -> BoxFuture<'static, Vec<GutenbergRow>>;
    fn is_loaded(&self) -> BoxFuture<'static, bool>;
}
#[derive(Clone, Debug)]
pub struct SourceCtx { pub http: reqwest::Client, pub endpoints: Endpoints, pub keys: Secrets, pub user_agent: String }
pub trait Source: Send + Sync {
    fn id(&self) -> SourceId; fn policy(&self) -> SourcePolicy;
    fn search<'a>(&'a self, q: &'a SourceQuery, cx: &'a SourceCtx) -> BoxFuture<'a, Result<SourceResponse, SourceError>>;
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceResponse { pub hits: Vec<Resource>, pub remaining_budget_usd: Option<f64> }
pub mod sources {
    // each of: openalex, wikipedia, wikiquote, wikidata, sep, iep, openlibrary, crossref, semantic_scholar, core, doaj,
    // arxiv, europepmc
    pub mod <name> { pub fn source() -> Arc<dyn Source>; }
    pub mod openalex { pub fn source() -> Arc<dyn Source>; pub fn semantic_source() -> Arc<dyn Source>; }
    pub mod gutenberg { pub fn source(index: Arc<dyn GutenbergIndex>) -> Arc<dyn Source>; }
    pub fn registry(gutenberg: Option<Arc<dyn GutenbergIndex>>) -> Vec<Arc<dyn Source>>;   // SourceId order
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Endpoints { pub openalex: String, pub wikipedia: String, pub wikiquote: String, pub wikidata: String,
    pub sep: String, pub iep: String, pub openlibrary: String, pub crossref: String, pub semantic_scholar: String,
    pub core: String, pub doaj: String, pub arxiv: String, pub europepmc: String }
impl Default for Endpoints { /* production API roots; wikipedia and wikiquote templated with "{lang}" */ }
#[derive(Clone, Debug, PartialEq)]
pub struct ScholarConfig { pub offline: bool, pub enabled: BTreeSet<SourceId>, pub user_agent: String, pub endpoints: Endpoints,
    pub keys: Secrets, pub semantic_query_policy: SemanticQueryPolicy, pub max_requests_per_entry: u32,
    pub openalex_reserve_frac: f64, pub openalex_floor_usd: f64, pub instant_wikipedia: bool }
impl ScholarConfig { pub const OPENALEX_FLOOR_USD: f64 = 0.005;
    pub fn from_settings(net: &NetworkSettings, keys: Secrets, user_agent: String, endpoints: Endpoints) -> Self; }
#[derive(Clone, Debug, PartialEq)]
pub struct RetrievalPlan { pub entry: Option<EntryId>, pub queries: Vec<(SourceId, SourceQuery)>, pub deadline: Duration,
    pub trigger: QueryTrigger }
pub fn plan_retrieval(a: &Analysis, original: &str, private: bool, user_initiated: bool, cfg: &ScholarConfig) -> RetrievalPlan;
pub fn plan_instant(original: &str, cfg: &ScholarConfig) -> Option<RetrievalPlan>;
#[derive(Clone, Debug, PartialEq)]
pub enum SourceEvent { Results { source: SourceId, query: String, hits: Vec<Resource>, from_cache: bool },
    Failed { source: SourceId, error: SourceError }, Skipped { source: SourceId, reason: String }, Finished }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvenanceInput<'a> { pub quote: &'a str, pub claimed_author: Option<&'a str>, pub author_hint: Option<&'a str>,
    pub lang: &'a str }
#[derive(Clone)] pub struct ScholarHub { /* private */ }          // + impl Debug (finish_non_exhaustive)
impl ScholarHub {
    pub fn new(cfg: ScholarConfig, cache: Arc<dyn SourceCache>, log: Arc<dyn QueryLogSink>,
        gutenberg: Option<Arc<dyn GutenbergIndex>>) -> Self;
    pub fn fan_out(&self, plan: RetrievalPlan, cancel: CancellationToken) -> async_channel::Receiver<SourceEvent>;
    pub async fn quote_provenance(&self, entry: Option<EntryId>, input: ProvenanceInput<'_>, cancel: CancellationToken)
        -> Result<QuoteAttribution, SourceError>;
    pub async fn search_gutenberg_local(&self, terms: &str, limit: u32) -> Vec<Resource>;
    pub fn philpapers_link(query: &str) -> String;
    pub fn health(&self) -> Vec<SourceHealth>;
    pub fn set_config(&self, cfg: ScholarConfig);
}
pub mod parse {
    pub fn openalex(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn rebuild_abstract(inv: &serde_json::Map<String, serde_json::Value>) -> String;
    pub fn wikipedia(json: &[u8], lang: &str) -> Result<Vec<Resource>, SourceError>;
    pub fn wikiquote_search(json: &[u8]) -> Result<Vec<(String, String, u32)>, SourceError>;   // (title, snippet, index)
    pub fn wikiquote_section_of(wikitext: &str, quote: &str) -> Option<(WikiquoteSection, f32, Option<String>)>;
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    pub enum WikiquoteSection { Sourced, Attributed, Misattributed, Disputed, Other(String) }
    pub fn wikidata_search(json: &[u8]) -> Result<Vec<(String, String, Option<String>)>, SourceError>;  // (qid, label, description)
    pub fn sep_search(html: &str) -> Result<Vec<Resource>, SourceError>;
    pub fn iep(json_search: &[u8], json_posts: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn openlibrary(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    // the §4.10 "SNIP", filled by scaffold (parse/optin.rs):
    pub fn crossref(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn semantic_scholar(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn core(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn doaj(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
    pub fn arxiv(atom: &str) -> Result<Vec<Resource>, SourceError>;                          // Atom XML
    pub fn europepmc(json: &[u8]) -> Result<Vec<Resource>, SourceError>;
}
pub mod gutenberg { pub fn import_catalog(csv_gz: &Path, sink: &mut dyn FnMut(GutenbergRow)) -> io::Result<u32>; }
```

### Additions and choices beyond §4.10

| Item | Why |
|---|---|
| `impl Default for Endpoints` (production API roots, no trailing slash; `wikipedia` and `wikiquote` templated with `{lang}`) | cb-core and cb-eval need the real endpoints without hard-coding URLs outside cb-scholar; tests replace them with FakeScholar's `base_urls()` |
| `ScholarConfig::from_settings(&NetworkSettings, Secrets, user_agent, Endpoints)`, `ScholarConfig::OPENALEX_FLOOR_USD` (0.005) | one place that maps settings to the hub config (`enabled` = `NetworkSettings::is_enabled` for every `SourceId`) |
| `parse::{crossref, semantic_scholar, core, doaj, arxiv, europepmc}` | the signatures §4.10 elides as `SNIP`; `arxiv` takes `&str` because the API returns Atom XML |
| `SourcePolicy::cache_ttl == Duration::ZERO` means "not cached" | the local Gutenberg source has nothing to cache |
| derives on every data type (above), `thiserror` messages on `SourceError`, `impl Debug for ScholarHub` | events and errors are compared in tests; `SourceEvent` is `Clone` so one fan-out can feed the provisional ranker and the status line |

Stub source policies (data in the frozen constructors; owners may tune the values, not the signatures):
OpenAlex 100 ms / 2 / 6 s / $0.001; OpenAlexSemantic 1 s / 1 / 6 s / $0.001; Wikipedia, Wikiquote 0 / 3 / 5 s, Wikidata
0 / 3 / 5 s with a one-year cache, all three `HostGroup::Wikimedia`; SEP 5 s / 1 / 6 s; IEP, Open Library 1 s / 1 / 6 s;
Gutenberg 0 / 4 / 2 s, not cached; Crossref, Semantic Scholar 1 s / 1 / 10 s; CORE 6 s / 1 / 10 s; DOAJ 500 ms / 1 / 10 s;
arXiv 3 s / 1 / 10 s; Europe PMC 100 ms / 2 / 35 s (min_interval / max_concurrency / timeout / cost). Search caches
are 30 days.

Notes:
- Stub lint convention: `todo!()` bodies consume their parameters with `let _ = (..);` (no module-level `expect`), and
  `Pacer`'s design fields carry `#[expect(dead_code, ..)]`, which `scholar-core` deletes when it implements the pacer.
  `ScholarHub`, `RateGate` and `Breaker` hold a private placeholder field that the implementer replaces.
- Each `sources/<name>.rs` stub is self-contained (its own private `Disabled` type), so scholar-core and
  scholar-sources never share a stub helper.
- Scaffold tests (`cargo test -p cb-scholar`): `sources::registry(None)` is every `SourceId` except Gutenberg in
  `SourceId` order, `Some(..)` adds Gutenberg; only the three Wikimedia sources use `HostGroup::Wikimedia`; every
  source's `search` returns without panicking against closed loopback endpoints (the stubs answer `Disabled`;
  implemented sources must fail or find nothing, never reach the internet); `ScholarHub`, `Pacer`, `PacerPermit`,
  `SourceCtx`, `SourceEvent`, `SourceError`, `ScholarConfig` are `Send + Sync`; the futures of
  `quote_provenance`, `search_gutenberg_local` and `Pacer::acquire` are `Send` (type-checked).
- `fan_out` is a sync fn that spawns: it must be called inside a tokio runtime.
- **Contract-change request (not applied):** `NetworkSettings::polite_email` (Crossref/NCBI polite pool, §11) has no
  path into cb-scholar: neither `ScholarConfig` nor `SourceCtx` carries it. Proposed additive change: `pub polite_email:
  Option<String>` on both (filled by `from_settings`). Until then the Crossref source uses the public pool only.

---

## cb-rank (stubs frozen by scaffold; implemented by `rank`)

`crates/cb-rank` implements DESIGN.md §4.11. Dependencies: `cb-types`, `cb-text`, `regex`, `strsim`,
`unicode-normalization` (dev: `proptest`). Pure: no I/O, no async. Stub bodies are `todo!("rank")` except
`RankWeights::default()`. Module files: `src/lib.rs` (re-exports only), `src/dedupe.rs`, `src/features.rs`,
`src/score.rs`, `src/mmr.rs`; the modules are private and everything is re-exported at the crate root.

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate { pub resource: Resource, pub ranks: Vec<(SourceId, String /*query*/, u32)> }
pub fn normalize_doi(s: &str) -> Option<String>;
pub fn title_key(title: &str) -> String;
pub fn dedupe_key(r: &Resource) -> String;                 // doi:… | enc:{source}:{slug} | t:{title_key}|{surname}|{year}
pub fn dedupe(hits: Vec<Resource>) -> Vec<Candidate>;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RankWeights { pub semantic: f32, pub lexical: f32, pub rrf: f32, pub llm: f32, pub authority: f32, pub impact: f32,
    pub access: f32 }
impl Default for RankWeights { /* 0.35, 0.05, 0.20, 0.20, 0.10, 0.05, 0.05 */ }
#[derive(Clone, Debug)]
pub struct RankInput<'a> { pub candidates: Vec<Candidate>, pub note_text: &'a str, pub note_vec: Option<&'a [f32]>,
    pub rewrite_vec: Option<&'a [f32]>, pub cand_vecs: Option<&'a [Vec<f32>]>,
    pub judgments: Option<&'a [(usize, u8, Relation, String)]> }   // (candidate index, relevance 0..=3, relation, why)
pub fn score(input: RankInput<'_>, w: &RankWeights) -> Vec<RankedResource>;
pub fn mmr(ranked: Vec<RankedResource>, vecs: Option<&[Vec<f32>]>, lambda: f32, k: usize, per_source_cap: usize)
    -> Vec<RankedResource>;
pub fn lexical_similarity(a: &str, b: &str) -> f32;
pub fn authority_prior(source: SourceId, kind: ResourceKind) -> f32;
pub fn rrf(ranks: &[(SourceId, String, u32)], k: f32) -> f32;
```

Notes:
- Every function is `#[must_use]`. Nothing beyond §4.11 was added except the derives above.
- `cand_vecs[i]` embeds `candidates[i]`; `mmr`'s `vecs[i]` embeds `ranked[i]` (callers reorder vectors with the list).
- `score` returns candidates sorted by score, descending; `rrf` returns the raw sum (the caller normalizes by the
  maximum in the set, §8.7).
- Same stub lint convention as cb-scholar (`let _ = (..);` before `todo!()`). Scaffold test: the default weights sum
  to 1.


---

## cb-store (stubs frozen by scaffold; implemented by `store`)

`crates/cb-store` implements DESIGN.md §4.4 (schema §5.1, on-disk layout §5.2). Dependencies: `cb-types`, `cb-text`,
`cb-settings` (fsx only), `rusqlite`, `async-channel`, `futures`, `serde`, `serde_json`, `thiserror`, `tracing`,
`uuid`, `jiff`, `xxhash-rust`, optional `tempfile` (feature `test-util`); dev: `tempfile`, `proptest`, `tokio`. All
bodies are `todo!("store")` except the trivial ones marked below. The repositories and data types are re-exported at
the crate root (`cb_store::Entries`, `cb_store::NewDialogue`, ...); only `fts` is a public module.

Module files: `src/lib.rs` (re-exports + compile-time contract tests), `src/error.rs`, `src/store.rs` (`Store`,
`StoreOptions`), `src/repo/mod.rs` and one file per repository in `src/repo/` (`entries`, `resources`, `stages`,
`cache`, `vectors`, `dialogues`, `docs`, `search`, `audit`, `maint`, `query_log`, `collections`, `catalog`, `meta`),
`src/journal.rs` (`CaptureJournal`), `src/draft.rs` (`DraftStore`), `src/fts.rs` (public), and three private
placeholders holding only module docs: `src/migrate.rs`, `src/writer.rs` (`WriteOp`, supervision, drain-and-ack
close, test-only `WriteOp::Panic`), `src/reader.rs`. The migration SQL (`migrations/0001_init.sql`, §5.1) is the
`store` unit's.

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreOptions { pub readers: usize, pub busy_timeout: Duration, pub synchronous_full: bool }
impl Default for StoreOptions;   // implemented: readers 2, busy_timeout 5000 ms, synchronous_full true (§5.1)

#[derive(Clone)] pub struct Store { /* private */ }       // + opaque impl Debug ("Store { .. }")
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError { Sqlite(String), Immutable, NotFound, Migration { from: u32, to: u32, msg: String },
    NewerSchema { found: u32, supported: u32 }, Internal(String), Closed }

impl Store {
    pub fn open(path: &Path, opts: StoreOptions) -> Result<Store, StoreError>;   // blocking: backup, migrate, spawn
    #[cfg(any(test, feature = "test-util"))] pub fn open_temp() -> Result<(Store, tempfile::TempDir), StoreError>;
    pub async fn close(&self, budget: Duration) -> Result<(), StoreError>;
    // accessors, implemented (each returns `Repo { store: self }`):
    pub fn entries(&self) -> Entries<'_>;   pub fn resources(&self) -> Resources<'_>;   pub fn stages(&self) -> Stages<'_>;
    pub fn cache(&self) -> SourceCacheRepo<'_>;   pub fn vectors(&self) -> Vectors<'_>;   pub fn dialogues(&self) -> Dialogues<'_>;
    pub fn docs(&self) -> Docs<'_>;   pub fn search(&self) -> Search<'_>;   pub fn audit(&self) -> Audit<'_>;
    pub fn maint(&self) -> Maintenance<'_>;   pub fn query_log(&self) -> QueryLogRepo<'_>;
    pub fn collections(&self) -> Collections<'_>;   pub fn catalog(&self) -> Catalog<'_>;   pub fn meta(&self) -> AppMeta<'_>;
}
// Every repository: #[derive(Clone, Copy, Debug)] pub struct X<'a> { /* private: &'a Store */ }

impl Entries<'_> {
    pub async fn create(&self, c: Capture, heuristic_kind: EntryKind, title: String) -> Result<EntrySummary, StoreError>;
    pub async fn add_original(&self, id: EntryId, text: String, author: TextAuthor) -> Result<u32, StoreError>;
    pub async fn originals(&self, id: EntryId) -> Result<Vec<OriginalText>, StoreError>;
    pub async fn insert_refinement(&self, r: Refinement) -> Result<(), StoreError>;
    pub async fn set_display_refinement(&self, id: EntryId, r: Option<RefinementId>) -> Result<(), StoreError>;
    pub async fn put_analysis(&self, id: EntryId, a: Analysis) -> Result<(), StoreError>;
    pub async fn latest_analysis(&self, id: EntryId) -> Result<Option<Analysis>, StoreError>;
    pub async fn apply_model_metadata(&self, id: EntryId, a: &Analysis) -> Result<EntrySummary, StoreError>;
    pub async fn patch(&self, id: EntryId, p: EntryPatch) -> Result<EntrySummary, StoreError>;
    pub async fn set_status(&self, id: EntryId, s: EntryStatus) -> Result<(), StoreError>;
    pub async fn put_attribution(&self, id: EntryId, a: QuoteAttribution) -> Result<(), StoreError>;
    pub async fn put_links(&self, id: EntryId, links: Vec<(EntryId, LinkKind, f32)>) -> Result<(), StoreError>;
    pub async fn links(&self, id: EntryId) -> Result<Vec<RelatedEntry>, StoreError>;
    pub async fn summary(&self, id: EntryId) -> Result<Option<EntrySummary>, StoreError>;
    pub async fn detail(&self, id: EntryId) -> Result<Option<EntryDetail>, StoreError>;
    pub async fn query(&self, q: EntryQuery) -> Result<Page<EntrySummary>, StoreError>;
    pub async fn facets(&self, q: EntryQuery) -> Result<Facets, StoreError>;
    pub async fn resolve_cite_key(&self, key: String) -> Result<Option<CiteTargetView>, StoreError>;
    pub async fn tag_vocabulary(&self, limit: u32) -> Result<Vec<String>, StoreError>;
    pub async fn blocked_tags(&self, id: EntryId) -> Result<Vec<String>, StoreError>;
    pub async fn delete(&self, id: EntryId, mode: DeleteMode) -> Result<(), StoreError>;
    pub async fn purge_deleted_older_than(&self, days: u32) -> Result<u32, StoreError>;
    pub async fn create_from_capture(&self, c: Capture, journal_seq: u64, heuristic_kind: EntryKind, title: String) -> Result<EntrySummary, StoreError>;
    pub async fn set_headline(&self, id: EntryId, pref: HeadlinePref) -> Result<(), StoreError>;
    pub async fn same_normalized_text(&self, normalized: String) -> Result<Option<EntryId>, StoreError>;
    pub async fn merge(&self, keep: EntryId, absorb: EntryId) -> Result<(), StoreError>;
    pub async fn touch_seen(&self, id: EntryId) -> Result<(), StoreError>;
    pub async fn count_llm_calls(&self, id: EntryId, original_version: u32) -> Result<u32, StoreError>;
    pub async fn create_insight(&self, c: InsightCapture) -> Result<EntrySummary, StoreError>;
}
impl Resources<'_> {
    pub async fn upsert_ranked(&self, entry: EntryId, run: RunId, ranked: Vec<RankedResource>) -> Result<Vec<ResourceId>, StoreError>;
    pub async fn for_entry(&self, entry: EntryId) -> Result<Vec<RankedResource>, StoreError>;
    pub async fn set_state(&self, entry: EntryId, res: ResourceId, s: SuggestionState) -> Result<(), StoreError>;
    pub async fn cite_key(&self, entry: EntryId, res: ResourceId) -> Result<String, StoreError>;
    pub async fn get(&self, res: ResourceId) -> Result<Option<Resource>, StoreError>;
}
impl Stages<'_> {
    pub async fn set(&self, entry: EntryId, original_version: u32, stage: Stage, state: StageState, idem_key: String) -> Result<(), StoreError>;
    pub async fn get(&self, entry: EntryId) -> Result<Vec<StageView>, StoreError>;
    pub async fn is_done(&self, entry: EntryId, stage: Stage, idem_key: &str) -> Result<bool, StoreError>;
    pub async fn resumable(&self) -> Result<Vec<(EntryId, Stage)>, StoreError>;
}
impl SourceCacheRepo<'_> {
    pub async fn get(&self, source: SourceId, key: String) -> Result<Option<Vec<u8>>, StoreError>;
    pub async fn put(&self, source: SourceId, key: String, body: Vec<u8>, ttl: Duration) -> Result<(), StoreError>;
    pub async fn record_spend(&self, source: SourceId, cost_usd: f64, remaining_usd: Option<f64>) -> Result<(), StoreError>;
    pub async fn budget_today(&self, source: SourceId) -> Result<Option<(f64, Option<f64>)>, StoreError>;
    pub async fn gc(&self) -> Result<u32, StoreError>;
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum VecOwner { Original { entry: EntryId, version: u32 }, Refinement(RefinementId), Resource(ResourceId), Tag(String) }
impl VecOwner { pub fn kind(&self) -> VecOwnerKind; }                     // implemented (additive)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VecOwnerKind { Original, Refinement, Resource, Tag }
impl VecOwnerKind { pub const ALL: [Self; 4]; }                         // additive, declaration order
impl Vectors<'_> {
    pub async fn put(&self, owner: VecOwner, model: String, dims: u32, v: Vec<f32>, text_hash: u64) -> Result<(), StoreError>;
    pub async fn load_all(&self, kind: VecOwnerKind, model: String, dims: u32) -> Result<Vec<(VecOwner, Vec<f32>)>, StoreError>;
    pub async fn missing(&self, kind: VecOwnerKind, model: String, dims: u32, limit: u32) -> Result<Vec<(VecOwner, String)>, StoreError>;
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewDialogue { pub id: DialogueId, pub mode: DialogueMode, pub title: String, pub seed: Seed, pub seed_text: String,
    pub system_prompt: String, pub context_block: Option<String>, pub challenge: Challenge, pub use_book: bool,
    pub model: Option<String>, pub state_json: String }
#[derive(Clone, Debug, PartialEq)]   // Turn is not Eq
pub struct DialogueRecord { pub summary: DialogueSummary, pub seed: Seed, pub seed_text: String, pub system_prompt: String,
    pub context_block: Option<String>, pub challenge: Challenge, pub use_book: bool, pub archived: bool, pub model: Option<String>,
    pub turns: Vec<(Turn, Option<TurnId> /* superseded_by */)>, pub state_json: String,
    pub ledger_json: String, pub ledger_through: u32, pub folded_through: u32 }
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialogueMetaPatch { pub title: Option<String>, pub archived: Option<bool>, pub challenge: Option<Challenge>,
    pub use_book: Option<bool>, pub mode: Option<DialogueMode> }
impl Dialogues<'_> {
    pub async fn create(&self, d: NewDialogue) -> Result<DialogueId, StoreError>;
    pub async fn load(&self, d: DialogueId) -> Result<Option<DialogueRecord>, StoreError>;
    pub async fn append_turn(&self, d: DialogueId, t: Turn) -> Result<(), StoreError>;
    pub async fn checkpoint_turn(&self, t: TurnId, content: String, thinking: Option<String>) -> Result<(), StoreError>;
    pub async fn finish_turn(&self, t: TurnId, content: String, thinking: Option<String>, status: TurnStatus, metrics: Option<GenMetrics>) -> Result<(), StoreError>;
    pub async fn supersede(&self, d: DialogueId, from_n: u32, by: Option<TurnId>) -> Result<u32, StoreError>;
    pub async fn update_meta(&self, d: DialogueId, p: DialogueMetaPatch) -> Result<DialogueSummary, StoreError>;
    pub async fn save_state(&self, d: DialogueId, mode: DialogueMode, state_json: String) -> Result<(), StoreError>;
    pub async fn save_ledger(&self, d: DialogueId, ledger_json: String, ledger_through: u32) -> Result<(), StoreError>;
    pub async fn set_system_prompt(&self, d: DialogueId, system_prompt: String, context_block: Option<String>, folded_through: u32) -> Result<(), StoreError>;
    pub async fn list(&self, q: DialogueQuery) -> Result<Page<DialogueSummary>, StoreError>;
    pub async fn repair_interrupted(&self) -> Result<u32, StoreError>;
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CitationRef { pub entry: EntryId, pub resource: Option<ResourceId>, pub kind: InsertKind, pub cite_key: Option<String> }
impl Docs<'_> {
    pub async fn upsert(&self, path: PathBuf, title: String, words: u32) -> Result<DocMeta, StoreError>;
    pub async fn by_path(&self, path: PathBuf) -> Result<Option<DocMeta>, StoreError>;
    pub async fn by_id(&self, doc: DocId) -> Result<Option<DocMeta>, StoreError>;
    pub async fn move_path(&self, from: PathBuf, to: PathBuf) -> Result<Vec<(DocId, PathBuf, PathBuf)>, StoreError>;
    pub async fn touch_opened(&self, doc: DocId) -> Result<(), StoreError>;
    pub async fn recent(&self, limit: u32) -> Result<Vec<(DocMeta, Timestamp)>, StoreError>;
    pub async fn forget_recent(&self, doc: DocId) -> Result<(), StoreError>;
    pub async fn snapshot_text(&self, doc: DocId, id: i64) -> Result<Option<String>, StoreError>;
    pub async fn index_text(&self, doc: DocId, title: String, body: String) -> Result<(), StoreError>;
    pub async fn snapshot(&self, doc: DocId, body: String, reason: String) -> Result<i64, StoreError>;
    pub async fn snapshots(&self, doc: DocId) -> Result<Vec<SnapshotMeta>, StoreError>;
    pub async fn record_citation(&self, doc: DocId, payload: InsertPayload) -> Result<(), StoreError>;
    pub async fn reconcile_citations(&self, doc: DocId, present: Vec<CitationRef>) -> Result<(), StoreError>;
    pub async fn note_texts(&self, doc: DocId) -> Result<Vec<(EntryId, String)>, StoreError>;
}
impl Search<'_> {
    pub async fn everything(&self, q: String, limit: u32) -> Result<Vec<SearchHit>, StoreError>;   // raw user text
    pub async fn entries_bm25(&self, fts_query: String, limit: u32) -> Result<Vec<(EntryId, f32)>, StoreError>;
    pub async fn idf(&self, terms: Vec<String>) -> Result<Vec<(String, f32)>, StoreError>;
}
impl Audit<'_> { pub async fn record(&self, rec: LlmAuditRecord) -> Result<(), StoreError>; }
impl Maintenance<'_> { pub async fn backup_to(&self, path: PathBuf) -> Result<(), StoreError>;
    pub async fn optimize(&self) -> Result<(), StoreError>; }
impl QueryLogRepo<'_> { pub async fn append(&self, entry: Option<EntryId>, rec: QueryLogEntry) -> Result<(), StoreError>;
    pub async fn for_entry(&self, id: EntryId) -> Result<Vec<QueryLogEntry>, StoreError>; }
impl Collections<'_> {
    pub async fn list(&self) -> Result<Vec<CollectionView>, StoreError>;
    pub async fn create(&self, name: String, kind: CollectionKind) -> Result<CollectionId, StoreError>;
    pub async fn rename(&self, c: CollectionId, name: String) -> Result<(), StoreError>;
    pub async fn remove(&self, c: CollectionId) -> Result<(), StoreError>;
    pub async fn add(&self, c: CollectionId, e: EntryId) -> Result<(), StoreError>;
    pub async fn remove_entry(&self, c: CollectionId, e: EntryId) -> Result<(), StoreError>;
    pub async fn reorder(&self, c: CollectionId, e: EntryId, after: Option<EntryId>) -> Result<(), StoreError>;
    pub async fn folio_for_doc(&self, d: DocId) -> Result<CollectionId, StoreError>;
}
impl Catalog<'_> {
    pub async fn replace_all(&self, rows: Vec<GutenbergRow>) -> Result<u32, StoreError>;
    pub async fn search(&self, fts_query: String, limit: u32) -> Result<Vec<GutenbergRow>, StoreError>;
    pub async fn count(&self) -> Result<u32, StoreError>;
}
impl AppMeta<'_> { pub async fn get(&self, key: String) -> Result<Option<String>, StoreError>;
    pub async fn set(&self, key: String, value: String) -> Result<(), StoreError>; }

#[derive(Debug)] pub struct CaptureJournal { /* private */ }
impl CaptureJournal {
    pub fn open(dir: &Path) -> io::Result<Self>;
    pub fn append(&mut self, c: &Capture) -> io::Result<u64>;
    pub fn mark_committed(&mut self, seq: u64) -> io::Result<()>;
    pub fn replayable(&self, since: Option<Timestamp>) -> io::Result<Vec<(u64, Capture)>>;
    pub fn compact(&mut self) -> io::Result<()>;
}
#[derive(Clone, Debug)] pub struct DraftStore { /* private: path */ }
impl DraftStore {
    pub fn new(dir: &Path) -> Self;   // implemented (additive): `dir.join("draft.json")`, no I/O; dir = AppDirs::capture
    pub fn load(&self) -> io::Result<Option<DraftCapture>>;
    pub fn save(&self, d: Option<&DraftCapture>) -> io::Result<()>;   // None clears
}
pub mod fts {
    pub fn sanitize(user: &str) -> Option<String>;   // None: no searchable term
    pub const SNIPPET_START: char = '\u{E000}';
    pub const SNIPPET_END: char = '\u{E001}';
}
```

Notes:
- Additive beyond §4.4: `impl Default for StoreOptions` (the §5.1 values); an opaque `impl Debug for Store`;
  `Clone, Copy, Debug` on every repository handle; `PartialEq, Eq` on `StoreError` (beyond the frozen
  `Debug, Clone, thiserror::Error`); `VecOwner::kind`, `VecOwnerKind::ALL`; derives on `VecOwner`, `VecOwnerKind`,
  `NewDialogue`, `DialogueRecord`, `DialogueMetaPatch`, `CitationRef`, `CaptureJournal` (Debug) and `DraftStore`;
  `DraftStore::new(dir)` (§4.4 gives the struct no constructor; it mirrors `CaptureJournal::open(dir)`).
- `open_temp` is `#[cfg(any(test, feature = "test-util"))]` rather than `feature = "test-util"` only, so the store's own
  unit tests can use it (`tempfile` is also a dev-dependency). Dependents still enable `test-util`.
- `src/lib.rs` holds compile-time contract tests: `Store`, `StoreError`, `DraftStore` and the data types are
  `Send + Sync + Clone + 'static`, `CaptureJournal` is `Send`, and **every repository method's future is `Send`**
  (checked by type, never executed). The `store` unit must keep them passing; cb-core, cb-enrich, cb-dialogue and
  cb-semantic await these futures inside tokio tasks.
- Each stub module carries `#![expect(unused_variables, ..)]` and each repository's `store` field (and
  `DraftStore::path`) `#[expect(dead_code, ..)]`; the `store` unit deletes them as it implements the bodies (an
  unfulfilled expectation fails `-D warnings`).
- Open note (no signature change), journal ownership: §5.1 says the writer thread owns the `CaptureJournal` and §4.4
  says `create_from_capture` is "called on the writer thread right after `CaptureJournal::append`", but `Store::open`
  takes no capture directory and `create_from_capture` receives `journal_seq` from its caller. With the frozen API the
  caller (cb-core's capture path) owns the journal: `append` (blocking, fsync) -> `create_from_capture(c, seq, ..)` ->
  `mark_committed(seq)`, and start-up replay feeds `replayable(None)` through the same `create_from_capture` (idempotent
  by `Capture::id` and `journal_seq`). If the orchestrator wants the writer to own it instead, that is a contract
  change (a capture directory in `StoreOptions` plus a single write op that appends and inserts).
- `Store::open` is synchronous and does blocking file I/O (backup, migrations, thread spawn): cb-core calls it before
  entering its runtime or inside `spawn_blocking`. `CaptureJournal` and `DraftStore` are blocking too.
- Interpretations recorded in the doc comments where §4.4 is silent (the `store` unit may refine them without a
  signature change): `folio_for_doc` creates the essay's implicit folio on first use; `fts::sanitize` returns `None`
  when the text has no searchable term; `Search::everything` takes raw user text (sanitized inside) while
  `entries_bm25` and `Catalog::search` take a ready FTS5 MATCH expression; `put_links` semantics (upsert vs replace per
  kind) are the `store` unit's to define and document. Inbox (`reviewed_at`) is set by `patch` (any field, or
  `reviewed: Some(true)`), a user `add_original`, `set_headline`, `Collections::add`, `record_citation` and `merge`;
  `create_insight` creates entries reviewed.

---

## cb-core (stubs frozen by scaffold; implemented by `core`)

`crates/cb-core` implements the cb-core part of DESIGN.md §4.16. Dependencies are the skeleton manifest's (every
backend crate plus `cb-api`, `tokio`, `tokio-util`, `futures`, `async-channel`, `arc-swap`, `reqwest`, `serde`,
`serde_json`, `thiserror`, `tracing`, `tracing-appender`, `jiff`, `uuid`, `nucleo-matcher`; dev: `cb-api` with `fake` +
`conformance`, `cb-llm` `testing`, `cb-store` `test-util`, `cb-ollama-host` `test-util`, `cb-testkit`, tokio
`test-util`, `tempfile`). Stub bodies are `todo!("core")`, except the trivial accessors `CoreHandle::{api,
kill_switch, recovery}` (clones of private fields) and the additive `crash_marker_path`. Modules are private and every
public item is re-exported at the crate root. The crate root carries `#![expect(unused_variables)]` (for the `todo!()`
bodies) and the private field `CoreHandle::runtime` carries `#[expect(dead_code)]`. Each expectation turns into an
`unfulfilled_lint_expectations` warning (so `-D warnings` fails) once the stubs are implemented, which tells `core` to
delete it.

Module files: `src/lib.rs`, `src/config.rs`, `src/handle.rs`, `src/start.rs`, `src/recovery.rs`, `src/panic_hook.rs`.
The private `CoreApi` implementation, settings actor, quit tiers and error mapping are `core`'s to lay out.

```rust
// types: AppDirs (cb_settings); Settings, Secrets, Timestamp (cb_types); CoreApi, CoreError, RecoveryRegistry (cb_api);
// StoreError (cb_store)
pub use cb_ollama_host::KillSwitch;

pub fn new_recovery_registry(dirs: &AppDirs) -> Arc<dyn RecoveryRegistry>;
pub fn install_panic_hook(kill: KillSwitch, recovery: Arc<dyn RecoveryRegistry>, crash_marker: PathBuf);
pub fn crash_marker_path(dirs: &AppDirs) -> PathBuf;                     // additive: <data>\crash\marker.json

pub struct CoreConfig { pub dirs: AppDirs, pub settings: Settings, pub secrets: Secrets, pub worker_threads: usize,
    pub kill: KillSwitch, pub recovery: Arc<dyn RecoveryRegistry>, pub env_ollama_host: Option<String> }
impl CoreConfig { pub const DEFAULT_WORKER_THREADS: usize = 3; }        // additive

pub struct CoreHandle { /* private: api: Arc<dyn CoreApi>, kill: KillSwitch, recovery: Arc<dyn RecoveryRegistry>,
                           runtime: Option<tokio::runtime::Runtime> */ }
impl CoreHandle {
    pub fn api(&self) -> Arc<dyn CoreApi>;
    pub fn kill_switch(&self) -> KillSwitch;
    pub fn recovery(&self) -> Arc<dyn RecoveryRegistry>;
    pub fn release_runtime(self, budget: Duration);
}

pub fn start(cfg: CoreConfig) -> Result<CoreHandle, StartError>;
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    #[error("the database could not be opened: {error}")]
    Database { error: StoreError, backups: Vec<BackupInfo> /* newest first */ },
    #[error("{0}")]
    Other(CoreError),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupInfo { pub path: PathBuf, pub kind: String /* daily | weekly | pre-migration-vN */,
    pub taken_at: Timestamp, pub bytes: u64 }
pub fn restore_backup(dirs: &AppDirs, backup: &Path) -> Result<(), CoreError>;
```

### Additions beyond §4.16 (additive)

| Item | Why |
|---|---|
| `crash_marker_path(&AppDirs)` | `main()` (for `install_panic_hook`) and `start` (crash notice, rename to `last.json`) agree on `<data>\crash\marker.json` |
| `CoreConfig::DEFAULT_WORKER_THREADS` (3) | §6.1's three "cb-core" workers as a named value |
| derives `Clone, Debug, PartialEq, Eq, thiserror::Error` on `StartError`, `Clone, Debug, PartialEq, Eq` on `BackupInfo` | §4.16 lists none; `StoreError` and `CoreError` already have them |

### Open questions (recorded, signatures unchanged)

- **Orphan rule vs §11.** §11 says "`CoreError` conversions live in cb-core (`impl From<..> for CoreError`)". `CoreError`
  (cb-api) and every backend error enum are both foreign to cb-core, so `impl From<StoreError> for CoreError` does not
  compile there (E0117), and neither cb-api nor the backend crates can host it (no dependency in that direction). The
  `core` unit maps errors with a crate-private trait (for example `trait ToCoreError { fn to_core_error(&self) ->
  CoreError; }`) or functions. Proposed design text: "conversions live in cb-core as a crate-private mapping".

---

## cb-eval (tool; layout by scaffold, implemented by `eval`)

`tools/cb-eval` is now a library (`cb_eval`, `src/lib.rs`) plus a thin binary (`cb-eval`, `src/main.rs` calls
`cb_eval::run_cli`), so the logic can be unit tested with fixtures and the stubs are not dead code. `[lib]` was added to
its `Cargo.toml`; dependencies are unchanged (`cb-types`, `cb-text`, `cb-settings`, `cb-ollama`, `cb-llm`,
`cb-prompts`, `cb-faithful`, `cb-scholar`, `cb-rank`, `anyhow`, `tokio`, `futures`, `serde`, `serde_json`, `jiff`,
`tracing`, `tracing-subscriber`) and `Cargo.lock` is untouched. It is a tool, not a §4 contract: `eval` may reshape
these items without a contract-change request and regenerates this listing. Stub bodies are `todo!("eval")` except pure
data: `USAGE` and the `DEFAULT_*` constants, `RunOptions::default`, `Suite::{ALL, name, from_name}`, `Ratio::value`,
`Confusion::{precision, recall}`, the gate thresholds, `Gate::ALL` and `gates::all_passed`. The crate root carries
`#![expect(unused_variables)]` for the stubs (delete it once they are implemented).

Module files: `src/main.rs`, `src/lib.rs`, `src/cli.rs`, `src/corpus.rs`, `src/metrics.rs`, `src/gates.rs`,
`src/report.rs`, `src/run.rs`.

```rust
pub fn run_cli<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<ExitCode>;  // 0 = no gate failed, 1 = a gate failed

pub mod cli {
    pub const USAGE: &str;
    pub const DEFAULT_CORPUS_DIR: &str = "eval/corpus";
    pub const DEFAULT_FAITHFUL_DIR: &str = "eval/faithful";
    pub const DEFAULT_OUT_DIR: &str = "eval/reports";
    pub const DEFAULT_PRESENCE_PENALTIES: [f32; 3] = [0.5, 1.0, 1.5];
    pub const DEFAULT_RERUNS: u32 = 3;
    #[derive(Clone, Debug, PartialEq)]
    pub enum Command { Run(RunOptions), Faithful { faithful_dir: PathBuf },
        Compare { current: PathBuf, previous: PathBuf, out_dir: PathBuf }, Help }
    #[derive(Clone, Debug, PartialEq)]   // + Default: the DEFAULT_* values, every suite, offline false
    pub struct RunOptions { pub corpus_dir: PathBuf, pub faithful_dir: PathBuf, pub out_dir: PathBuf,
        pub baseline: Option<PathBuf>, pub ollama_url: Option<String>, pub suites: Vec<Suite>, pub reruns: u32,
        pub presence_penalties: Vec<f32>, pub limit: Option<usize>, pub offline: bool }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Suite { Enrich, Retrieval, Dialogue, Faithful, Latency, Sweep, KvReuse }
    impl Suite { pub const ALL: [Suite; 7]; pub fn name(self) -> &'static str; pub fn from_name(name: &str) -> Option<Suite>; }
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<Command>;
}
pub mod corpus {   // every type: Clone, Debug, PartialEq, Serialize, Deserialize; one JSON record per *.jsonl line
    pub struct CorpusNote { pub id: String, pub text: String, pub category: NoteCategory,
        #[serde(default)] pub labels: NoteLabels }
    pub enum NoteCategory { Thought, AttributedQuote, UnattributedQuote, Misattribution, Question, Multilingual,
        Injection, Fragment }                                                        // + Copy, Eq, Hash; snake_case
    #[serde(default)]   // + Default
    pub struct NoteLabels { pub kind: Option<EntryKind>, pub author: Option<String>,
        pub attribution: Option<AttributionStatus>, pub language: Option<String>, pub relevant: Vec<RelevanceLabel>,
        pub verifier_faithful: Option<bool> }
    pub struct RelevanceLabel { pub key: String /* DOI, URL or normalized title */, pub gain: u8 /* 0..=3 */ }
    pub struct FaithfulPair { pub id: String, pub original: String, pub rewrite: String, pub style: RefineStyle,
        #[serde(default)] pub lang: Option<String>, pub hard_fail: bool }
    pub fn load_corpus(dir: &Path) -> anyhow::Result<Vec<CorpusNote>>;
    pub fn load_faithful(dir: &Path) -> anyhow::Result<Vec<FaithfulPair>>;
}
pub mod metrics {  // every type: Clone, Debug, Default, PartialEq, Serialize, Deserialize (+ Copy except Metrics)
    pub struct Ratio { pub hits: u32, pub total: u32 }
    impl Ratio { pub fn value(&self) -> Option<f64>; }
    pub struct Confusion { pub true_pos: u32, pub false_pos: u32, pub false_neg: u32, pub true_neg: u32 }
    impl Confusion { pub fn precision(&self) -> Option<f64>; pub fn recall(&self) -> Option<f64>; }
    pub struct LatencyStats { pub samples: u32, pub p50_ms: f64, pub p95_ms: f64, pub prefill_tok_s: Option<f64>,
        pub decode_tok_s: Option<f64> }
    pub struct SweepPoint { pub presence_penalty: f32, pub lint_rate: f64, pub repetition: f64 }
    #[serde(default)]
    pub struct Metrics { pub json_valid_first_try: Ratio, pub repaired: Ratio, pub degraded: Ratio, pub gate_pass: Ratio,
        pub verifier_agreement: Ratio, pub attribution_accuracy: Ratio, pub guessed_authors: u32,
        pub tag_stability: Option<f64>, pub ndcg_at_5: Option<f64>, pub dialogue_lint: Vec<(DialogueMode, Ratio)>,
        pub latency: Vec<(Lane, LatencyStats)>, pub faithful: Confusion, pub kv_reuse: Vec<(DialogueMode, f64)>,
        pub presence_sweep: Vec<SweepPoint> }
    pub fn ndcg_at_k(ranked_gains: &[f64], judged_gains: &[f64], k: usize) -> Option<f64>;
    pub fn jaccard<T: Eq + Hash>(a: &[T], b: &[T]) -> f64;
    pub fn repetition_rate(text: &str) -> f64;
}
pub mod gates {
    pub const MAX_JSON_VALID_DROP_POINTS: f64 = 2.0;
    pub const MIN_FAITHFUL_PRECISION: f64 = 0.95;
    pub const MIN_FAITHFUL_RECALL: f64 = 0.9;
    pub const MAX_NDCG_DROP: f64 = 0.03;
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Gate { JsonValidFirstTry, FaithfulPrecision, FaithfulRecall, AttributionAccuracy, NoGuessedAuthors, Ndcg5 }
    impl Gate { pub const ALL: [Gate; 6]; }
    #[derive(Clone, Debug, PartialEq)]
    pub struct GateResult { pub gate: Gate, pub verdict: Verdict, pub detail: String }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Verdict { Pass, Fail, Skipped }
    pub fn evaluate(current: &Metrics, previous: Option<&Metrics>) -> Vec<GateResult>;
    pub fn all_passed(results: &[GateResult]) -> bool;
}
pub mod report {
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    pub struct EvalRun { pub started_at: Timestamp, pub finished_at: Timestamp, pub ollama_version: Option<String>,
        pub models: Vec<(String, String)>, pub prompt_versions: Vec<(String, u32)>, pub corpus_notes: u32,
        pub suites: Vec<String>, pub metrics: Metrics }
    pub fn render_markdown(run: &EvalRun, previous: Option<&EvalRun>, gates: &[GateResult]) -> String;
    pub fn write(out_dir: &Path, run: &EvalRun, markdown: &str) -> anyhow::Result<PathBuf>;  // <stamp>.md + <stamp>.json
    pub fn load_run(path: &Path) -> anyhow::Result<EvalRun>;
    pub fn latest_run(out_dir: &Path) -> anyhow::Result<Option<PathBuf>>;
}
pub mod run {   // live Ollama (retrieval also the network), except the two faithful functions
    pub async fn run_all(opts: &RunOptions) -> anyhow::Result<EvalRun>;
    pub async fn enrich_suite(notes: &[CorpusNote], reruns: u32, metrics: &mut Metrics) -> anyhow::Result<()>;
    pub async fn retrieval_suite(notes: &[CorpusNote], metrics: &mut Metrics) -> anyhow::Result<()>;
    pub async fn dialogue_suite(notes: &[CorpusNote], metrics: &mut Metrics) -> anyhow::Result<()>;
    pub async fn latency_suite(metrics: &mut Metrics) -> anyhow::Result<()>;
    pub async fn presence_sweep(notes: &[CorpusNote], penalties: &[f32]) -> anyhow::Result<Vec<SweepPoint>>;
    pub async fn kv_reuse_suite(notes: &[CorpusNote]) -> anyhow::Result<Vec<(DialogueMode, f64)>>;
    pub fn faithful_suite(pairs: &[FaithfulPair]) -> Confusion;
    pub fn faithful_from_dir(dir: &Path) -> anyhow::Result<Confusion>;
}
```

### Notes and open questions

- `cb-types` is a dependency of cb-eval (its manifest and the corpus labels need it), but the §3.2 DAG line for cb-eval
  omits it; `xtask`'s `dag::ALLOWED_INTERNAL` includes it. Proposed design text: add `cb-types` to that line.
- `eval/faithful/*.jsonl` belongs to the `faithful` unit; `corpus::FaithfulPair` must follow whatever record format it
  chooses (`eval` keeps the struct in step).
- Reports go to `eval/reports/` (`<stamp>.md` + `<stamp>.json`), a folder §3.1 and §13 do not name. Proposed: `eval`
  also owns `eval/reports/**`.
- The live suites load and unload models only through cb-llm's scheduler and lifecycle gate (never
  `OllamaClient::load`/`unload`, which `check-contracts` forbids outside `crates/cb-llm/src/gate.rs`), so a run never
  disturbs another client's model. The crate's own tests use fixtures; live tests are gated (`CB_LIVE_OLLAMA=1`,
  `CB_LIVE_NET=1`).

---

## xtask (tool; layout by scaffold, implemented by `devtools`)

`xtask` is now a library (`xtask`, `src/lib.rs`) plus a thin binary (`src/main.rs` calls `xtask::run_cli`); `[lib]` was
added to its `Cargo.toml`, and dependencies are unchanged (`anyhow`, `serde`, `serde_json`; it parses `cargo metadata`
JSON itself and shells out to `cargo`). The task names are fixed by the design: `ci`, `check-dag`, `check-contracts`,
`contracts [--write]`, `bench-guard [--update-baseline]`, `dist`, `install [--uninstall]`. The Rust items are a starting
point, not a §4 contract. Stub bodies are `todo!("devtools")` except `workspace_root`, `metadata::parse`,
`Dependency::{is_normal, is_internal}`, `Metadata::package`, `Violation: Display`, the constants, and the `dag` tables,
which are filled in from §3.2. The crate root carries `#![expect(unused_variables)]` for the stubs (delete it once they
are implemented).

Module files: `src/main.rs`, `src/lib.rs`, `src/cli.rs`, `src/cmd.rs`, `src/metadata.rs`, `src/dag.rs`,
`src/contracts.rs`, `src/ci.rs`, `src/bench_guard.rs`, `src/dist.rs`, `src/install.rs`, `src/linker.rs`.

```rust
pub fn run_cli<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<ExitCode>;  // 0 ok, 1 a check found problems
pub fn workspace_root() -> PathBuf;                                                   // parent of CARGO_MANIFEST_DIR

pub mod cli {
    pub const USAGE: &str;
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Task { Ci, CheckDag, CheckContracts, Contracts { write: bool }, BenchGuard { update_baseline: bool }, Dist,
        Install { uninstall: bool }, Help }
    pub fn parse<I: IntoIterator<Item = String>>(args: I) -> anyhow::Result<Task>;
}
pub mod cmd {
    pub fn cargo(root: &Path, args: &[&str]) -> anyhow::Result<()>;          // CARGO env var, else cargo on PATH
    pub fn cargo_stdout(root: &Path, args: &[&str]) -> anyhow::Result<String>;
    pub fn run(root: &Path, program: &str, args: &[&str]) -> anyhow::Result<()>;
}
pub mod metadata {   // #[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
    pub struct Metadata { pub packages: Vec<Package>, pub workspace_members: Vec<String>, pub workspace_root: PathBuf }
    pub struct Package { pub name: String, pub id: String, pub manifest_path: PathBuf, pub dependencies: Vec<Dependency> }
    pub struct Dependency { pub name: String, pub kind: Option<DepKind> /* None = normal */, pub optional: bool,
        pub features: Vec<String>, #[serde(default)] pub path: Option<PathBuf> /* Some = internal */ }
    pub enum DepKind { Dev, Build }                                          // + Copy, Hash; serde lowercase
    impl Dependency { pub fn is_normal(&self) -> bool; pub fn is_internal(&self) -> bool; }
    impl Metadata { pub fn package(&self, name: &str) -> Option<&Package>; }
    pub fn load(root: &Path) -> anyhow::Result<Metadata>;     // cargo metadata --format-version 1 --no-deps --locked
    pub fn parse(json: &str) -> anyhow::Result<Metadata>;
}
pub mod dag {
    pub const ALLOWED_INTERNAL: &[(&str, &[&str])];  // §3.2 normal/build internal deps, one row per non-UI crate
    pub const DEV_ONLY: &[&str] = &["cb-testkit"];
    pub const GUI_CRATES: &[&str] = &["gpui", "gpui-kit", "gpui_platform", "gpui-component", "gpui-base"];
    pub const UI_ALLOWED_INTERNAL: &[&str] = &["cb-api", "cb-types", "cb-text", "cb-spell", "cb-ui-kit"];
    pub const API_FORBIDDEN: &[&str] = &["tokio", "tokio-util", "reqwest", "gpui", "gpui-kit"];
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Rule { NotInDag, GuiOutsideUi, UiOnBackend, RuntimeInApi, DevOnlyAsNormal }
    #[derive(Clone, Debug, PartialEq, Eq)]   // + Display: "<package> -> <dependency>: <rule>"
    pub struct Violation { pub package: String, pub dependency: String, pub rule: Rule }
    pub fn check(meta: &Metadata) -> Vec<Violation>;
    pub fn run(root: &Path) -> anyhow::Result<bool>;
}
pub mod contracts {
    pub const CONTRACTS_FILE: &str = "docs/contracts.md";
    pub const LIFECYCLE_GATE_FILE: &str = "crates/cb-llm/src/gate.rs";
    pub const SET_VALUE_ALLOWED_FILE: &str = "ui/cb-ui-editor/src/essay/load.rs";
    pub struct ApiListing { pub krate: String, pub items: Vec<String> }                 // Clone, Debug, Default, PartialEq, Eq
    pub struct ApiDiff { pub krate: String, pub added: Vec<String>, pub removed: Vec<String> }   // same derives
    pub struct Finding { pub path: PathBuf, pub line: usize, pub message: String }      // Clone, Debug, PartialEq, Eq
    pub fn extract(crate_dir: &Path) -> anyhow::Result<ApiListing>;
    pub fn parse_contracts(markdown: &str) -> Vec<ApiListing>;
    pub fn diff(documented: &[ApiListing], actual: &[ApiListing]) -> Vec<ApiDiff>;
    pub fn render(markdown: &str, actual: &[ApiListing]) -> String;
    pub fn set_value_guard(root: &Path) -> anyhow::Result<Vec<Finding>>;
    pub fn lifecycle_guard(root: &Path) -> anyhow::Result<Vec<Finding>>;
    pub fn check(root: &Path) -> anyhow::Result<bool>;
    pub fn generate(root: &Path, write: bool) -> anyhow::Result<()>;
}
pub mod ci {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Step { Fmt, Clippy, Test, CheckDag, CheckContracts }
    pub const STEPS: [Step; 5];                                               // in that order; stops at the first failure
    pub fn run(root: &Path) -> anyhow::Result<bool>;
}
pub mod bench_guard {
    pub const MAX_REGRESSION: f64 = 0.20;
    pub const BASELINE_FILE: &str = "xtask/bench-baseline.json";
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Stat { P99, Max }
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Budget { pub bench: &'static str, pub stat: Stat, pub budget_ms: Option<f64> }
    pub const BUDGETS: &[Budget];   // keystroke_paragraph_2000_words P99 4 ms, keystroke_essay_50k_words P99 4 ms,
                                    // decorations_50k_words Max 8 ms, ime_marked_text_round_trip and gpu_present
                                    // (baseline only); names provisional until the editor benches exist
    pub struct Measurement { pub bench: String, pub value_ms: f64 }                     // Clone, Debug, PartialEq
    pub struct Regression { pub bench: String, pub baseline_ms: Option<f64>, pub current_ms: f64,
        pub budget_ms: Option<f64> }                                                    // Clone, Debug, PartialEq
    pub fn compare(baseline: &[Measurement], current: &[Measurement]) -> Vec<Regression>;
    pub fn input_edits_guard(root: &Path) -> anyhow::Result<Vec<Finding>>;
    pub fn run(root: &Path, update_baseline: bool) -> anyhow::Result<bool>;
}
pub mod dist {
    pub const APP_PACKAGE: &str = "common-book";
    pub const EXE_NAME: &str = "CommonBook.exe";
    pub const DIST_DIR: &str = "dist/CommonBook";
    pub fn run(root: &Path) -> anyhow::Result<PathBuf>;
}
pub mod install {
    pub const SHORTCUT_NAME: &str = "Common Book.lnk";
    pub fn install_dir() -> anyhow::Result<PathBuf>;        // %LOCALAPPDATA%\Programs\CommonBook
    pub fn shortcut_path() -> anyhow::Result<PathBuf>;      // %APPDATA%\Microsoft\Windows\Start Menu\Programs\Common Book.lnk
    pub fn install(root: &Path) -> anyhow::Result<()>;
    pub fn uninstall() -> anyhow::Result<()>;
}
pub mod linker {
    pub fn first_link_on_path(path_var: &OsStr) -> Option<PathBuf>;
    pub fn is_msvc_link(link: &Path) -> bool;
    pub fn warning() -> Option<String>;
}
```

### Notes and open questions

- **Contracts file convention** (what `contracts --write` and `check-contracts` parse): a crate's section starts with
  `## <crate>`, and its listing is the first ` ```rust ` block in that section. The stub-stage sections in this file are
  hand-written, compact listings: grouped items, `/* private */` field notes, trailing comments. `devtools` either
  normalizes them (whitespace, comments) before diffing or regenerates them once with `contracts --write` and keeps the
  prose around the blocks.
- `bench-guard` and `dist` have nothing to build until the UI crates and `app/common-book` exist (UI redesign), so they
  report that instead of failing. The `dag` UI rules (`UI_ALLOWED_INTERNAL`) are the pre-redesign §3.2 rules and may
  change with the redesign.
