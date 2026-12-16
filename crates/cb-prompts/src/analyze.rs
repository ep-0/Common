//! The analyze prompt (`analyze`, v1, family "catalog", §8.4): kind, quote extraction, title, entities, tags,
//! domains and query generation for one original version of an entry.
//!
//! Combined is one call with the full schema ([`build`], output [`Out`]). Split is three short calls that share the
//! byte-identical cataloguing prefix ([`crate::catalog`]) and differ only in a final `TASK: kind` / `TASK: tags` /
//! `TASK: queries` user message ([`build_split`]); each uses the matching sub-schema of the same property
//! definitions, answered by [`KindPart`], [`TagsPart`] and [`QueriesPart`] and joined with [`Out::from_parts`].
//!
//! The kind hint (`<hint>looks like: ...</hint>`) rides in the final user message (Combined: a message of its own,
//! sent only when there is a hint; Split: before `TASK: kind`), so the cataloguing prefix stays byte-identical.
//!
//! Validation never fails an analyze output: every rule of §8.4 is a deterministic repair recorded as a non-fatal
//! issue (quote text replaced by the exact words of the entry, ungrounded authors and entities removed, tags and
//! queries cleaned, title fallback).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

use cb_faithful::{align_verbatim, fuzzy_contains};
use cb_text::capture::{heuristic_kind, parse_capture};
use cb_text::tokens;
use cb_types::{
    Analysis, AuthorBasis, ChatMessage, Domain, Entity, EntityKind, EntryKind, ModelFamily,
    ModelProvenance, PromptRequest, Provenance, QuoteParts, StructuredOutput, TaskKind, Validate,
    ValidationCtx, ValidationIssue,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog;
use crate::out::{EntityOut, QuoteOut};
use crate::presets::sampling;
use crate::schema;
use crate::util::{
    DASHES, clip, content_set, inline_block, lexicon_lang, one_line, unquoted_range,
    without_double_quotes, word_count,
};

pub(crate) const PROMPT_ID: &str = "analyze";
pub(crate) const VERSION: u32 = 1;
pub(crate) const FAMILY: &str = "catalog";

/// The final user message of each Split call (after the optional hint on the kind call).
pub(crate) const TASK_KIND: &str =
    "TASK: kind. Fill in only language, kind, quote, title and entities.";
pub(crate) const TASK_TAGS: &str = "TASK: tags. Fill in only tags and domains.";
pub(crate) const TASK_QUERIES: &str =
    "TASK: queries. Fill in only keyword_queries and semantic_query.";

pub(crate) const LANGUAGES: [&str; 10] = [
    "en", "de", "fr", "es", "it", "pt", "nl", "la", "el", "other",
];
pub(crate) const KINDS: [&str; 5] = ["thought", "quote", "question", "observation", "reference"];
pub(crate) const ENTITY_KINDS: [&str; 6] = [
    "person",
    "work",
    "concept",
    "place",
    "organization",
    "event",
];
pub(crate) const DOMAINS: [&str; 13] = [
    "philosophy",
    "literature",
    "history",
    "religion",
    "psychology",
    "science",
    "technology",
    "politics",
    "economics",
    "art",
    "education",
    "personal",
    "other",
];

const MAX_TITLE_CHARS: usize = 80;
const TITLE_FALLBACK_WORDS: usize = 6;
const MAX_ENTITIES: usize = 8;
const MAX_ENTITY_CHARS: usize = 80;
const MAX_TAGS: usize = 5;
const MAX_TAG_WORDS: usize = 3;
const MAX_TAG_CHARS: usize = 40;
const MAX_DOMAINS: usize = 2;
const MAX_QUERIES: usize = 3;
const MAX_QUERY_WORDS: usize = 6;
const MAX_QUERY_CHARS: usize = 80;
const DETERMINISTIC_QUERY_WORDS: usize = 5;
const MAX_SEMANTIC_CHARS: usize = 240;
/// `align_verbatim` similarity needed to accept the model's quote text (§8.4).
const QUOTE_MIN_SIMILARITY: f32 = 0.9;
/// `fuzzy_contains` similarity for an author, work, locator or entity name to count as stated in the entry (§8.4).
const NAME_MIN_SIMILARITY: f32 = 0.85;
/// An unquoted trailing ` — Name, Work` counts as an attribution when it has at most this many words.
const MAX_ATTRIBUTION_WORDS: usize = 8;
/// Words in the name part of an attribution tail.
const MAX_NAME_WORDS: usize = 5;
/// Quoted spans shorter than this are not taken as "the quotation" of an entry.
const MIN_QUOTED_WORDS: usize = 3;

/// What the analyze prompt is built from.
#[derive(Clone, Copy, Debug)]
pub struct Input<'a> {
    /// The original text of the entry (rendered inside `<entry>`).
    pub note: &'a str,
    /// The kind known before analysis and who set it (heuristic or user); rendered as a `<hint>`. A user-set kind is
    /// never overwritten by the model's.
    pub kind_hint: Option<(EntryKind, Provenance)>,
    /// The most-used tags (`Store::tag_vocabulary`, top 40), rendered as `<known_tags>`.
    pub tag_vocab: &'a [String],
    /// The user-stated source (capture grammar or the source field); overrides the model's author and work.
    pub user_source: Option<&'a str>,
}

/// The Combined request: one call with the full schema. `blocked_tags` (tags the user removed) go into
/// `ctx.blocked_tags` and are never re-added; `ctx.original` is the note. A kind the author set travels in
/// `ctx.allowed_ids` as `user_kind={kind}` (analyze cites no IDs, and `ValidationCtx` has no kind field), so the
/// validator keeps a quotation for an entry the author marked as a quote or excerpt whatever kind the model picks.
///
/// Messages: the cataloguing prefix, plus a final `<hint>` message when `kind_hint` is set. Sampling is the
/// Qwen3.5 preset (the family of every recommended profile, §8.3).
#[must_use]
pub fn build(i: &Input<'_>, blocked_tags: Vec<String>) -> PromptRequest {
    let mut messages = catalog::prefix(i.note, i.tag_vocab);
    if let Some(hint) = hint_line(i.kind_hint) {
        messages.push(ChatMessage::user(hint));
    }
    request(TaskKind::Analyze, messages, i, blocked_tags)
}

/// The Split requests, in order: kind + quote + title + entities ([`KindPart`]), tags + domains ([`TagsPart`]),
/// queries ([`QueriesPart`]). All three start with the same byte-identical cataloguing prefix as [`build`].
#[must_use]
pub fn build_split(i: &Input<'_>, blocked_tags: Vec<String>) -> [PromptRequest; 3] {
    let prefix = catalog::prefix(i.note, i.tag_vocab);
    let with_task = |task: String| {
        let mut messages = prefix.clone();
        messages.push(ChatMessage::user(task));
        messages
    };
    let kind_task = match hint_line(i.kind_hint) {
        Some(hint) => format!("{hint}\n{TASK_KIND}"),
        None => TASK_KIND.to_owned(),
    };
    [
        request(
            TaskKind::AnalyzeKind,
            with_task(kind_task),
            i,
            blocked_tags.clone(),
        ),
        request(
            TaskKind::AnalyzeTags,
            with_task(TASK_TAGS.to_owned()),
            i,
            blocked_tags.clone(),
        ),
        request(
            TaskKind::AnalyzeQueries,
            with_task(TASK_QUERIES.to_owned()),
            i,
            blocked_tags,
        ),
    ]
}

fn request(
    task: TaskKind,
    messages: Vec<ChatMessage>,
    i: &Input<'_>,
    blocked_tags: Vec<String>,
) -> PromptRequest {
    PromptRequest {
        prompt_id: PROMPT_ID,
        version: VERSION,
        family: FAMILY,
        task,
        messages,
        sampling: sampling(task, ModelFamily::Qwen35, false),
        think: false,
        ctx: ValidationCtx {
            original: Some(i.note.to_owned()),
            allowed_ids: user_kind_marker(i.kind_hint).into_iter().collect(),
            blocked_tags,
            ..ValidationCtx::default()
        },
    }
}

/// Prefix of the `ctx.allowed_ids` entry that records a kind the author set (`user_kind=quote`).
const USER_KIND_PREFIX: &str = "user_kind=";

/// `user_kind={wire kind}` for a kind the author set; `None` for a heuristic or model kind.
fn user_kind_marker(hint: Option<(EntryKind, Provenance)>) -> Option<String> {
    match hint? {
        (kind, Provenance::User) => Some(format!("{USER_KIND_PREFIX}{}", wire_kind(kind))),
        (_, Provenance::Heuristic | Provenance::Model) => None,
    }
}

/// Whether the author marked the entry as a quote or excerpt (see [`build`]).
fn user_marked_quote(ctx: &ValidationCtx) -> bool {
    ctx.allowed_ids
        .iter()
        .any(|id| id.strip_prefix(USER_KIND_PREFIX) == Some("quote"))
}

/// `<hint>looks like: question</hint>` (heuristic or model) or `<hint>the author marked it as: quote</hint>` (user).
fn hint_line(hint: Option<(EntryKind, Provenance)>) -> Option<String> {
    let (kind, prov) = hint?;
    let name = wire_kind(kind);
    let text = match prov {
        Provenance::User => format!("the author marked it as: {name}"),
        Provenance::Heuristic | Provenance::Model => format!("looks like: {name}"),
    };
    Some(inline_block("hint", &text))
}

/// The schema `kind` value closest to an entry kind (Excerpt counts as a quote, Insight as a thought).
fn wire_kind(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Thought | EntryKind::Insight => "thought",
        EntryKind::Quote | EntryKind::Excerpt => "quote",
        EntryKind::Question => "question",
        EntryKind::Observation => "observation",
        EntryKind::Reference => "reference",
    }
}

/// The analyze output (schema property order is generation order: entities before tags and queries).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Out {
    /// `en|de|fr|es|it|pt|nl|la|el|other`.
    pub language: String,
    /// `thought|quote|question|observation|reference`.
    pub kind: String,
    pub quote: QuoteOut,
    /// At most 80 characters; empty falls back to the first 6 words of the original.
    pub title: String,
    /// At most 8.
    pub entities: Vec<EntityOut>,
    /// 1 to 5; lowercased, trimmed, `#` stripped, deduplicated, at most 3 words; blocked tags removed.
    pub tags: Vec<String>,
    /// 1 or 2 of the `Domain` values.
    pub domains: Vec<String>,
    /// 2 or 3; quotes and operators stripped, deduplicated by token set; the first uses only words of the entry.
    pub keyword_queries: Vec<String>,
    /// One sentence, at most 240 characters.
    pub semantic_query: String,
}

impl Validate for Out {
    /// Normalizes in place per §8.4 (verbatim quote alignment, author basis, entity grounding, tag and query
    /// cleaning, title fallback). Never fatal: every rule is a deterministic repair, recorded as a non-fatal issue.
    ///
    /// After validation: `quote.text` is empty or an exact substring of `ctx.original` (outer quotation marks and a
    /// trailing attribution excluded), and `quote.author`, `quote.work` and `quote.locator` are non-empty only when
    /// the entry states them outside the quotation (`fuzzy_contains` 0.85; the quotation counts with its marks and
    /// any quoted region it overlaps). A model-proposed author without that basis is removed, so it can never be
    /// shown as an attribution (§8.2 rule 9).
    ///
    /// When the model's quote text aligns, only the aligned words are used: they are clipped to the quotation the
    /// capture grammar marks (or cut before the entry's trailing attribution) and trimmed of whitespace, a leading
    /// `>` and outer quotation marks; quoted speech and dashes inside the quotation are kept. The whole-entry
    /// heuristics (longest quoted span, attribution tail) run only when nothing aligns. An entry the author marked as
    /// a quote or excerpt always keeps a quotation, whatever kind the model picked.
    fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue> {
        let original = ctx.original.as_deref().unwrap_or("");
        let mut issues = Vec::new();
        validate_language(&mut self.language, &mut issues);
        validate_kind(&mut self.kind, original, &mut issues);
        let is_quote = self.kind == "quote" || user_marked_quote(ctx);
        validate_quote(&mut self.quote, &self.kind, is_quote, original, &mut issues);
        validate_title(&mut self.title, original, &mut issues);
        validate_entities(&mut self.entities, original, &mut issues);
        validate_tags(&mut self.tags, &ctx.blocked_tags, &mut issues);
        validate_domains(&mut self.domains, &mut issues);
        let lang = lexicon_lang(&self.language, original);
        validate_queries(&mut self.keyword_queries, original, lang, &mut issues);
        validate_semantic_query(&mut self.semantic_query, &mut issues);
        issues
    }
}

impl StructuredOutput for Out {
    /// The full analyze schema (§8.4), with every array bounded.
    fn schema(_ctx: &ValidationCtx) -> Value {
        schema_for(&FULL_FIELDS)
    }

    /// Degraded output: heuristic kind and a keyword query from the top content words of `ctx.original`, no tags.
    ///
    /// For a quote kind (heuristic, or set by the author) the quotation is the original without its attribution,
    /// with the author, work and locator the capture grammar finds in the text (user-stated). `domains` is empty,
    /// which marks the output as the fallback (a validated model output always has a domain; never validate the
    /// fallback, which the ladder does not), and `semantic_query` is empty because only a generated sentence may
    /// leave the machine (§8.6 `GeneratedOnly`). `None` without an original.
    fn fallback(ctx: &ValidationCtx) -> Option<Self> {
        let original = ctx.original.as_deref()?;
        let kind = wire_kind(heuristic_kind(original));
        let language = crate::util::guess_lang(original).to_owned();
        let quote = if kind == "quote" || user_marked_quote(ctx) {
            let range = quote_core(original);
            let parsed = parse_capture(original);
            QuoteOut {
                text: original[range].to_owned(),
                author: parsed.author.unwrap_or_default(),
                work: parsed.work.unwrap_or_default(),
                locator: parsed.locator.unwrap_or_default(),
            }
        } else {
            QuoteOut::default()
        };
        let query = deterministic_query(original, &language);
        Some(Out {
            language,
            kind: kind.to_owned(),
            quote,
            title: first_words(original, TITLE_FALLBACK_WORDS),
            entities: Vec::new(),
            tags: Vec::new(),
            domains: Vec::new(),
            keyword_queries: if query.is_empty() {
                Vec::new()
            } else {
                vec![query]
            },
            semantic_query: String::new(),
        })
    }
}

impl Out {
    /// Joins the three Split outputs into one analyze output (validated parts stay validated).
    #[must_use]
    pub fn from_parts(kind: KindPart, tags: TagsPart, queries: QueriesPart) -> Out {
        Out {
            language: kind.language,
            kind: kind.kind,
            quote: kind.quote,
            title: kind.title,
            entities: kind.entities,
            tags: tags.tags,
            domains: tags.domains,
            keyword_queries: queries.keyword_queries,
            semantic_query: queries.semantic_query,
        }
    }

    /// Converts a validated output into the stored [`Analysis`] for original `version`. `user_source` (user-stated)
    /// overrides the model's author and work; an author without a basis is kept only as `author_hint`.
    ///
    /// `self` must have been validated (or come from [`StructuredOutput::fallback`]): the validator has already
    /// removed every author without a basis in the entry, so a remaining author gets `AuthorBasis::InText`.
    /// `user_source` is read like the capture grammar's attribution, `Author[, Work][, locator]` (or
    /// `Author (Work, locator)`); a URL is never taken as an author. When it names an author, that author is
    /// `UserStated` and its work and locator win over the model's. The work and locator the entry states are kept
    /// beside a user-stated author only when they belong to that author: the in-text author is absent or the same
    /// person (`fuzzy_contains` 0.85 either way), and a locator only with the same work. Otherwise they belong to
    /// another attribution ("— Will Durant, The Story of Philosophy" under a user-stated "Aristotle") and are
    /// dropped.
    ///
    /// Not derivable here (the frozen signature has no original text): `QuoteParts::span` is `None` (the quote text is
    /// an exact substring of the original, so the caller finds it with `str::find`), and `author_hint` is `None`
    /// (ungrounded model authors were removed by the validator rather than kept as hints; a contract change would
    /// carry them).
    ///
    /// `degraded` is true when the output has no domain: the fallback output, or a Split join whose tags call
    /// failed (`TagsPart::default()`, so the analysis has neither tags nor domains). A validated Combined output or
    /// validated [`TagsPart`] always has a domain.
    #[must_use]
    pub fn into_analysis(
        self,
        version: u32,
        prov: ModelProvenance,
        user_source: Option<&str>,
    ) -> Analysis {
        let kind = parse_wire_kind(&self.kind);
        let stated = user_source.and_then(parse_source);
        let quote = if self.quote.text.trim().is_empty() {
            None
        } else {
            let model_author = non_empty(self.quote.author);
            let model_work = non_empty(self.quote.work);
            let model_locator = non_empty(self.quote.locator);
            let (author, basis, work, locator) = match stated {
                Some(src) => {
                    let same_author = model_author
                        .as_deref()
                        .is_none_or(|m| same_name(m, &src.author));
                    let same_work = match (&src.work, &model_work) {
                        (Some(user), Some(model)) => same_name(model, user),
                        _ => true,
                    };
                    let work = src.work.or(model_work.filter(|_| same_author));
                    let locator = src
                        .locator
                        .or(model_locator.filter(|_| same_author && same_work));
                    (
                        Some(src.author),
                        Some(AuthorBasis::UserStated),
                        work,
                        locator,
                    )
                }
                None => {
                    let basis = model_author.as_ref().map(|_| AuthorBasis::InText);
                    (model_author, basis, model_work, model_locator)
                }
            };
            Some(QuoteParts {
                text: self.quote.text,
                span: None,
                author,
                work,
                locator,
                author_basis: basis,
                author_hint: None,
            })
        };
        let degraded = self.domains.is_empty();
        Analysis {
            original_version: version,
            language: self.language,
            kind,
            title: self.title,
            quote,
            entities: self
                .entities
                .into_iter()
                .filter_map(|e| {
                    let kind: EntityKind = parse_enum(&e.kind)?;
                    Some(Entity { name: e.name, kind })
                })
                .collect(),
            tags: self.tags,
            domains: self
                .domains
                .iter()
                .filter_map(|d| parse_enum::<Domain>(d))
                .collect(),
            keyword_queries: self.keyword_queries,
            semantic_query: self.semantic_query,
            degraded,
            provenance: prov,
        }
    }
}

/// Split call 1 output: language, kind, quote, title and entities (the same property definitions as [`Out`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindPart {
    pub language: String,
    pub kind: String,
    pub quote: QuoteOut,
    pub title: String,
    pub entities: Vec<EntityOut>,
}

impl Validate for KindPart {
    fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue> {
        let original = ctx.original.as_deref().unwrap_or("");
        let mut issues = Vec::new();
        validate_language(&mut self.language, &mut issues);
        validate_kind(&mut self.kind, original, &mut issues);
        let is_quote = self.kind == "quote" || user_marked_quote(ctx);
        validate_quote(&mut self.quote, &self.kind, is_quote, original, &mut issues);
        validate_title(&mut self.title, original, &mut issues);
        validate_entities(&mut self.entities, original, &mut issues);
        issues
    }
}

impl StructuredOutput for KindPart {
    fn schema(_ctx: &ValidationCtx) -> Value {
        schema_for(&KIND_FIELDS)
    }
}

/// Split call 2 output: tags and domains.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagsPart {
    pub tags: Vec<String>,
    pub domains: Vec<String>,
}

impl Validate for TagsPart {
    fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue> {
        let mut issues = Vec::new();
        validate_tags(&mut self.tags, &ctx.blocked_tags, &mut issues);
        validate_domains(&mut self.domains, &mut issues);
        issues
    }
}

impl StructuredOutput for TagsPart {
    fn schema(_ctx: &ValidationCtx) -> Value {
        schema_for(&TAGS_FIELDS)
    }
}

/// Split call 3 output: keyword queries and the semantic query.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueriesPart {
    pub keyword_queries: Vec<String>,
    pub semantic_query: String,
}

impl Validate for QueriesPart {
    /// The query language is guessed from the original (the language field travels in the kind part).
    fn validate(&mut self, ctx: &ValidationCtx) -> Vec<ValidationIssue> {
        let original = ctx.original.as_deref().unwrap_or("");
        let mut issues = Vec::new();
        let lang = crate::util::guess_lang(original);
        validate_queries(&mut self.keyword_queries, original, lang, &mut issues);
        validate_semantic_query(&mut self.semantic_query, &mut issues);
        issues
    }
}

impl StructuredOutput for QueriesPart {
    fn schema(_ctx: &ValidationCtx) -> Value {
        schema_for(&QUERIES_FIELDS)
    }
}

// -------------------------------------------------------------------------------------------------------------------
// Schema
// -------------------------------------------------------------------------------------------------------------------

const FULL_FIELDS: [&str; 9] = [
    "language",
    "kind",
    "quote",
    "title",
    "entities",
    "tags",
    "domains",
    "keyword_queries",
    "semantic_query",
];
const KIND_FIELDS: [&str; 5] = ["language", "kind", "quote", "title", "entities"];
const TAGS_FIELDS: [&str; 2] = ["tags", "domains"];
const QUERIES_FIELDS: [&str; 2] = ["keyword_queries", "semantic_query"];

fn schema_for(fields: &[&'static str]) -> Value {
    schema::object(fields.iter().map(|&f| (f, property(f))).collect())
}

/// The `quote` object (`QuoteOut`).
pub(crate) fn quote_schema() -> Value {
    schema::object(vec![
        ("text", schema::string()),
        ("author", schema::string()),
        ("work", schema::string()),
        ("locator", schema::string()),
    ])
}

/// One `entities` item (`EntityOut`; the JSON property is `type`).
pub(crate) fn entity_schema() -> Value {
    schema::object(vec![
        ("name", schema::string()),
        ("type", schema::string_enum(&ENTITY_KINDS)),
    ])
}

/// The one definition of each analyze property, shared by the full schema and the Split sub-schemas.
fn property(name: &str) -> Value {
    match name {
        "language" => schema::string_enum(&LANGUAGES),
        "kind" => schema::string_enum(&KINDS),
        "quote" => quote_schema(),
        "title" => schema::string_max(MAX_TITLE_CHARS),
        "entities" => schema::array(entity_schema(), None, MAX_ENTITIES),
        "tags" => schema::array(schema::string_max(MAX_TAG_CHARS), Some(1), MAX_TAGS),
        "domains" => schema::array(schema::string_enum(&DOMAINS), Some(1), MAX_DOMAINS),
        "keyword_queries" => {
            schema::array(schema::string_max(MAX_QUERY_CHARS), Some(2), MAX_QUERIES)
        }
        "semantic_query" => schema::string_max(MAX_SEMANTIC_CHARS),
        _ => schema::string(),
    }
}

// -------------------------------------------------------------------------------------------------------------------
// Field validators (shared by Out and the Split parts)
// -------------------------------------------------------------------------------------------------------------------

fn validate_language(language: &mut String, issues: &mut Vec<ValidationIssue>) {
    let lang = language.trim().to_ascii_lowercase();
    if LANGUAGES.contains(&lang.as_str()) {
        *language = lang;
    } else {
        issues.push(ValidationIssue::non_fatal(
            "language",
            format!(
                "\"{}\" is not one of the language codes; used \"other\"",
                one_line(language)
            ),
        ));
        *language = "other".to_owned();
    }
}

fn validate_kind(kind: &mut String, original: &str, issues: &mut Vec<ValidationIssue>) {
    let k = kind.trim().to_ascii_lowercase();
    if KINDS.contains(&k.as_str()) {
        *kind = k;
    } else {
        let fallback = wire_kind(heuristic_kind(original));
        issues.push(ValidationIssue::non_fatal(
            "kind",
            format!(
                "\"{}\" is not a kind; used the heuristic kind \"{fallback}\"",
                one_line(kind)
            ),
        ));
        *kind = fallback.to_owned();
    }
}

fn validate_quote(
    quote: &mut QuoteOut,
    kind: &str,
    is_quote: bool,
    original: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    quote.author = one_line(&quote.author);
    quote.work = one_line(&quote.work);
    quote.locator = one_line(&quote.locator);
    let proposed = quote.text.trim().to_owned();

    let aligned = if proposed.is_empty() {
        None
    } else {
        align_verbatim(original, &proposed)
            .filter(|(_, sim)| *sim >= QUOTE_MIN_SIMILARITY)
            .map(|(range, _)| aligned_quote(original, range))
            .filter(|r| !r.is_empty())
    };
    let span = match aligned {
        Some(range) => {
            if original[range.clone()] != proposed {
                issues.push(ValidationIssue::non_fatal(
                    "quote.text",
                    "replaced with the exact words of the entry",
                ));
            }
            Some(range)
        }
        None if is_quote => {
            let message = if proposed.is_empty() {
                "empty for a quote; used the entry without its attribution"
            } else {
                "does not match the words of the entry; used the entry without its attribution"
            };
            issues.push(ValidationIssue::non_fatal("quote.text", message));
            Some(quote_core(original)).filter(|r| !r.is_empty())
        }
        None => {
            if !proposed.is_empty() {
                issues.push(ValidationIssue::non_fatal(
                    "quote.text",
                    "not words of the entry; removed",
                ));
            }
            None
        }
    };

    let Some(range) = span else {
        if !(quote.author.is_empty() && quote.work.is_empty() && quote.locator.is_empty()) {
            issues.push(ValidationIssue::non_fatal(
                "quote",
                "author, work and locator need a quotation; removed",
            ));
        }
        *quote = QuoteOut::default();
        return;
    };
    if !is_quote {
        issues.push(ValidationIssue::non_fatal(
            "quote",
            format!("a quotation was given for kind \"{kind}\"; kept because it is verbatim"),
        ));
    }
    quote.text = original[range.clone()].to_owned();
    // Author, work and locator must be stated outside the quotation: a name inside it is no attribution.
    let outside = outside_quotation(original, &range);
    keep_if_stated(&mut quote.author, "quote.author", &outside, issues);
    keep_if_stated(&mut quote.work, "quote.work", &outside, issues);
    keep_if_stated(&mut quote.locator, "quote.locator", &outside, issues);
}

/// Clears `field` unless the entry states it (outside the quotation).
fn keep_if_stated(
    field: &mut String,
    path: &str,
    outside: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    if field.is_empty() || fuzzy_contains(outside, field, NAME_MIN_SIMILARITY) {
        return;
    }
    issues.push(ValidationIssue::non_fatal(
        path,
        format!("\"{field}\" is not stated in the entry; removed (never guess it)"),
    ));
    field.clear();
}

/// The quotation the model's aligned words `range` stand for. Only those words are used: they are clipped to the
/// quotation the capture grammar marks (`"…" — Author`; when they lie wholly outside it, the marked quotation is
/// used instead), or, without one, cut before the entry's trailing attribution ([`attribution_start`], judged on the
/// whole entry); then trimmed of whitespace, a leading `>` and outer quotation marks. Quoted speech and dashes inside
/// the quotation are kept: the whole-entry heuristics of [`quote_core`] never run on aligned words, where the outer
/// marks and the real attribution are already gone.
fn aligned_quote(original: &str, range: Range<usize>) -> Range<usize> {
    let mut r = range;
    if let Some(q) = capture_quote(original) {
        r = if r.start < q.end && q.start < r.end {
            r.start.max(q.start)..r.end.min(q.end)
        } else {
            q
        };
    } else if let Some(t) = attribution_start(original)
        && r.end > t
    {
        r.end = t.max(r.start);
    }
    trim_quote(original, r)
}

/// The quotation of the whole entry, used when the model's words do not align (and by the fallback): the capture
/// grammar's quoted span when it has one; else the longest span inside paired double quotes (3 words or more);
/// else the entry without its trailing attribution ([`attribution_start`]), a leading `>` marker and outer quotation
/// marks.
pub(crate) fn quote_core(original: &str) -> Range<usize> {
    if let Some(q) = capture_quote(original) {
        return trim_quote(original, q);
    }
    if let Some(span) = longest_quoted(original) {
        return span;
    }
    let end = attribution_start(original).unwrap_or_else(|| original.trim_end().len());
    trim_quote(original, 0..end)
}

/// The quoted words of a `"…" — Author` capture (marks excluded), when the capture grammar finds one.
fn capture_quote(original: &str) -> Option<Range<usize>> {
    parse_capture(original)
        .quote_span
        .filter(|s| !original[s.clone()].trim().is_empty())
}

/// `range` without surrounding whitespace, a leading `>` excerpt marker (when only whitespace precedes it in the
/// entry) and outer quotation marks ([`unquoted_range`]).
fn trim_quote(original: &str, range: Range<usize>) -> Range<usize> {
    let text = &original[range.clone()];
    let mut start = range.start + (text.len() - text.trim_start().len());
    if original[start..range.end].starts_with('>') && original[..start].trim().is_empty() {
        start += 1;
    }
    let inner = unquoted_range(&original[start..range.end]);
    start + inner.start..start + inner.end
}

/// The longest span between paired double quotation marks with at least three words (without the marks).
fn longest_quoted(text: &str) -> Option<Range<usize>> {
    const PAIRS: [(char, char); 4] = [
        ('"', '"'),
        ('\u{201C}', '\u{201D}'),
        ('\u{201E}', '\u{201C}'),
        ('\u{00AB}', '\u{00BB}'),
    ];
    let mut best: Option<Range<usize>> = None;
    for (open, close) in PAIRS {
        let mut from = 0;
        while let Some(o) = text[from..].find(open) {
            let start = from + o + open.len_utf8();
            let Some(c) = text[start..].find(close) else {
                break;
            };
            let end = start + c;
            if word_count(&text[start..end]) >= MIN_QUOTED_WORDS
                && best.as_ref().is_none_or(|b| end - start > b.len())
            {
                best = Some(start..end);
            }
            from = end + close.len_utf8();
        }
    }
    best.map(|r| {
        let inner = unquoted_range(&text[r.clone()]);
        r.start + inner.start..r.start + inner.end
    })
}

/// The properly closed quotations of `text` (marks included), scanning left to right (quotes inside a quotation are
/// part of it), and the positions of opening marks that are never closed. Openings are `“`, `„`, `«`, and `"` when
/// it does not follow a letter or digit; each closes at [`closing_mark`].
fn quote_scan(text: &str) -> (Vec<Range<usize>>, Vec<usize>) {
    let mut regions = Vec::new();
    let mut unclosed = Vec::new();
    // Once a mark has no closing after one opening, it has none after any later one either: skip it from then on.
    let mut dead: Vec<char> = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        let Some((at, open)) = text[pos..]
            .char_indices()
            .map(|(i, c)| (pos + i, c))
            .find(|&(i, c)| !dead.contains(&c) && opens_quote(text, i, c))
        else {
            break;
        };
        let from = at + open.len_utf8();
        match closing_mark(text, from, open) {
            Some(close) => {
                let end = close + text[close..].chars().next().map_or(0, char::len_utf8);
                regions.push(at..end);
                pos = end;
            }
            None => {
                unclosed.push(at);
                dead.push(open);
                pos = from;
            }
        }
    }
    (regions, unclosed)
}

/// The byte index of the mark closing a quotation opened by `open`, searching from `from`.
fn closing_mark(text: &str, from: usize, open: char) -> Option<usize> {
    let close = match open {
        '\u{201C}' => '\u{201D}',
        '\u{201E}' => '\u{201C}',
        '\u{00AB}' => '\u{00BB}',
        _ => '"',
    };
    text[from..].find(close).map(|i| from + i)
}

/// Whether two names (authors or works) are the same, ignoring case, punctuation and spacing (fuzzy, 0.85).
fn same_name(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect::<String>()
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (a, b) = (norm(a), norm(b));
    !a.is_empty()
        && !b.is_empty()
        && (a == b
            || fuzzy_contains(&a, &b, NAME_MIN_SIMILARITY)
            || fuzzy_contains(&b, &a, NAME_MIN_SIMILARITY))
}

fn opens_quote(text: &str, at: usize, c: char) -> bool {
    match c {
        '\u{201C}' | '\u{201E}' | '\u{00AB}' => true,
        '"' => text[..at]
            .chars()
            .next_back()
            .is_none_or(|p| !p.is_alphanumeric()),
        _ => false,
    }
}

/// The entry without the quotation at `span`, for the author, work and locator basis check. The quotation counts
/// with the capture grammar's quotation and every quoted region (marks included) it overlaps, and an opening mark
/// before it that is never closed extends it to the entry's attribution (or end): words the quotation merely
/// mentions ("— Seneca knew this well.") never count as stated outside it.
fn outside_quotation(original: &str, span: &Range<usize>) -> String {
    let overlaps = |a: &Range<usize>, b: &Range<usize>| a.start < b.end && b.start < a.end;
    let mut ex = span.clone();
    if let Some(q) = capture_quote(original).filter(|q| overlaps(q, &ex)) {
        ex = ex.start.min(q.start)..ex.end.max(q.end);
    }
    let (regions, unclosed) = quote_scan(original);
    for r in &regions {
        if overlaps(r, &ex) {
            ex = ex.start.min(r.start)..ex.end.max(r.end);
        }
    }
    if let Some(&open) = unclosed.iter().find(|&&o| o < ex.start) {
        let end = attribution_start(original)
            .filter(|&t| t >= ex.end)
            .unwrap_or(original.len());
        ex = open..end;
    }
    format!("{} {}", &original[..ex.start], &original[ex.end..])
}

/// Dashes that open a last line holding the attribution (a lone `-` there is a list bullet).
const LINE_DASHES: [&str; 5] = ["\u{2014}", "\u{2013}", "\u{2015}", "--", "~"];
/// Spaced dashes that introduce an attribution at the end of a line.
const SPACED_DASHES: [&str; 6] = [
    " \u{2014} ",
    " \u{2013} ",
    " \u{2015} ",
    " -- ",
    " ~ ",
    " - ",
];

/// Where the entry's trailing attribution starts, when it ends with one: the end of the text before a last line
/// that starts with a dash, or before the last spaced dash outside every quotation. Either way the text after the
/// dash must read as an attribution ([`reads_as_attribution`]) and some text must come before it.
fn attribution_start(text: &str) -> Option<usize> {
    let body = text.trim_end();
    let (regions, _) = quote_scan(body);
    let inside = |i: usize| regions.iter().any(|r| r.start < i && i < r.end);
    if let Some(nl) = body.rfind('\n') {
        let last = body[nl + 1..].trim_start();
        let head = body[..nl].trim_end();
        if let Some(rest) = LINE_DASHES.iter().find_map(|d| last.strip_prefix(d))
            && !head.trim_start().is_empty()
            && !inside(nl)
            && reads_as_attribution(rest)
        {
            return Some(head.len());
        }
    }
    let mut best: Option<usize> = None;
    for sep in SPACED_DASHES {
        let Some(i) = body.rfind(sep) else {
            continue;
        };
        if best.is_some_and(|b| b >= i) || inside(i) || body[..i].trim().is_empty() {
            continue;
        }
        if reads_as_attribution(&body[i + sep.len()..]) {
            best = Some(i);
        }
    }
    best.map(|i| body[..i].trim_end().len())
}

/// Whether `tail`, the text after an attribution dash, reads as `Name[, Work][, locator]` rather than prose: it
/// starts with a capital letter, has at most 10 words and does not end in `?`, `!` or `…`; its name part (up to the
/// first comma or bracket) has 1 to 5 words, each a capitalized word that is no pronoun or function word, an initial
/// or a name particle ("da", "von"); and no lowercase pronoun or auxiliary verb follows ("Rex, who is my dog").
/// So "Everyone else is already taken." and "Seneca knew this well." are prose.
fn reads_as_attribution(tail: &str) -> bool {
    let tail = tail.trim();
    if !tail.starts_with(char::is_uppercase)
        || word_count(tail) > MAX_ATTRIBUTION_WORDS
        || tail.ends_with(['?', '!', '\u{2026}'])
    {
        return false;
    }
    let (name, rest) = tail.split_at(tail.find([',', '(']).unwrap_or(tail.len()));
    let words: Vec<&str> = name.split_whitespace().collect();
    if words.is_empty() || words.len() > MAX_NAME_WORDS || !words.iter().all(|w| is_name_word(w)) {
        return false;
    }
    !rest.split_whitespace().any(|w| {
        let bare = w.trim_matches(|c: char| !c.is_alphanumeric());
        bare.starts_with(char::is_lowercase) && CLAUSE_WORDS.contains(&bare)
    })
}

/// A word of an author's name: a name particle in any case, or a capitalized word (an initial, "d'Alembert") that is
/// not a pronoun or function word ("Will" and "May" can be given names).
fn is_name_word(w: &str) -> bool {
    let bare = w.trim_matches(|c: char| !c.is_alphanumeric());
    let lower = bare.to_lowercase();
    if NAME_PARTICLES.contains(&lower.as_str()) {
        return true;
    }
    let capitalized = bare.starts_with(char::is_uppercase)
        || bare
            .split(['\'', '\u{2019}'])
            .nth(1)
            .is_some_and(|s| s.starts_with(char::is_uppercase));
    let function = (CLAUSE_WORDS.contains(&lower.as_str())
        || tokens::stopwords("en").contains(&lower.as_str()))
        && !NAME_LIKE_STOPWORDS.contains(&lower.as_str());
    capitalized && !function
}

/// Lowercase name particles ("Leonardo da Vinci", "Simone de Beauvoir", "Seneca the Younger").
const NAME_PARTICLES: [&str; 39] = [
    "da", "dal", "dalla", "de", "dei", "degli", "del", "della", "dello", "dem", "den", "der",
    "des", "di", "do", "dos", "das", "du", "la", "las", "le", "los", "van", "von", "vom", "zum",
    "zur", "op", "y", "bin", "ibn", "al", "of", "the", "and", "\u{e0}", "zu", "ten", "ter",
];
/// English stopwords that are also given names ("Will Durant", "May Sarton").
const NAME_LIKE_STOPWORDS: [&str; 2] = ["will", "may"];
/// Pronouns, auxiliaries and clause words: never part of a name, and lowercase they mark a tail as a sentence.
const CLAUSE_WORDS: [&str; 52] = [
    "i", "me", "my", "we", "us", "our", "you", "your", "he", "him", "his", "she", "her", "it",
    "its", "they", "them", "their", "who", "whom", "which", "that", "this", "these", "those",
    "is", "are", "was", "were", "be", "been", "am", "has", "have", "had", "do", "does", "did",
    "will", "would", "can", "could", "should", "must", "not", "everyone", "everybody", "someone",
    "nobody", "else", "if", "because",
];

fn validate_title(title: &mut String, original: &str, issues: &mut Vec<ValidationIssue>) {
    let cleaned = one_line(&without_double_quotes(title));
    let cleaned = cleaned.trim_end_matches('.').trim().to_owned();
    let cleaned = if cleaned.chars().count() > MAX_TITLE_CHARS {
        issues.push(ValidationIssue::non_fatal(
            "title",
            format!("longer than {MAX_TITLE_CHARS} characters; shortened"),
        ));
        clip(&cleaned, MAX_TITLE_CHARS, false)
    } else {
        cleaned
    };
    if cleaned.is_empty() {
        issues.push(ValidationIssue::non_fatal(
            "title",
            "empty; used the first words of the entry",
        ));
        *title = first_words(original, TITLE_FALLBACK_WORDS);
    } else {
        *title = cleaned;
    }
}

/// The first `n` words of `text` (punctuation dropped, `#tags` and links skipped), joined by spaces.
fn first_words(text: &str, n: usize) -> String {
    tokens::words(&without_tags_and_links(text))
        .into_iter()
        .take(n)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` without `#tag` tokens and links, for word statistics.
fn without_tags_and_links(text: &str) -> String {
    text.split_whitespace()
        .filter(|t| !t.starts_with('#') && !t.contains("://") && !t.starts_with("www."))
        .collect::<Vec<_>>()
        .join(" ")
}

fn validate_entities(
    entities: &mut Vec<EntityOut>,
    original: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    let mut seen = HashSet::new();
    let mut kept = Vec::with_capacity(entities.len().min(MAX_ENTITIES));
    for (i, e) in entities.drain(..).enumerate() {
        let path = format!("entities[{i}]");
        let name = clip(&one_line(&e.name), MAX_ENTITY_CHARS, false);
        let name = name
            .trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | ')'))
            .to_owned();
        let kind = e.kind.trim().to_ascii_lowercase();
        if name.is_empty() {
            issues.push(ValidationIssue::non_fatal(path, "empty name; removed"));
            continue;
        }
        if !ENTITY_KINDS.contains(&kind.as_str()) {
            issues.push(ValidationIssue::non_fatal(
                path,
                format!("\"{kind}\" is not an entity type; removed"),
            ));
            continue;
        }
        if kind != "concept" && !fuzzy_contains(original, &name, NAME_MIN_SIMILARITY) {
            issues.push(ValidationIssue::non_fatal(
                path,
                format!("\"{name}\" is not named in the entry; removed"),
            ));
            continue;
        }
        if !seen.insert(name.to_lowercase()) {
            issues.push(ValidationIssue::non_fatal(
                path,
                format!("\"{name}\" is listed twice; removed"),
            ));
            continue;
        }
        kept.push(EntityOut { name, kind });
    }
    if kept.len() > MAX_ENTITIES {
        issues.push(ValidationIssue::non_fatal(
            "entities",
            format!(
                "`entities` has {} items; at most {MAX_ENTITIES} are allowed",
                kept.len()
            ),
        ));
        kept.truncate(MAX_ENTITIES);
    }
    *entities = kept;
}

/// Lowercase, trimmed, `#` and surrounding punctuation stripped, whitespace collapsed, at most 3 words and 40
/// characters.
pub(crate) fn normalize_tag(raw: &str) -> String {
    let lower = one_line(raw).to_lowercase();
    let trimmed = lower.trim_matches(|c: char| !c.is_alphanumeric());
    let words: Vec<&str> = trimmed.split(' ').take(MAX_TAG_WORDS).collect();
    let mut tag = words.join(" ");
    while tag.chars().count() > MAX_TAG_CHARS {
        match tag.rfind(' ') {
            Some(i) => tag.truncate(i),
            None => {
                tag = tag.chars().take(MAX_TAG_CHARS).collect();
            }
        }
    }
    tag.trim_matches(|c: char| !c.is_alphanumeric()).to_owned()
}

fn validate_tags(tags: &mut Vec<String>, blocked: &[String], issues: &mut Vec<ValidationIssue>) {
    let blocked: HashSet<String> = blocked.iter().map(|b| normalize_tag(b)).collect();
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    for (i, raw) in tags.drain(..).enumerate() {
        let path = format!("tags[{i}]");
        let tag = normalize_tag(&raw);
        if tag.is_empty() {
            issues.push(ValidationIssue::non_fatal(path, "empty tag; removed"));
            continue;
        }
        if word_count(&one_line(raw.trim_start_matches('#'))) > MAX_TAG_WORDS {
            issues.push(ValidationIssue::non_fatal(
                path.clone(),
                format!("more than {MAX_TAG_WORDS} words; shortened to \"{tag}\""),
            ));
        }
        if blocked.contains(&tag) {
            issues.push(ValidationIssue::non_fatal(
                path,
                format!("\"{tag}\" was removed by the author; dropped"),
            ));
            continue;
        }
        if !seen.insert(tag.clone()) {
            issues.push(ValidationIssue::non_fatal(
                path,
                format!("\"{tag}\" is a duplicate; removed"),
            ));
            continue;
        }
        kept.push(tag);
    }
    if kept.len() > MAX_TAGS {
        issues.push(ValidationIssue::non_fatal(
            "tags",
            format!(
                "`tags` has {} items; at most {MAX_TAGS} are allowed",
                kept.len()
            ),
        ));
        kept.truncate(MAX_TAGS);
    }
    *tags = kept;
}

fn validate_domains(domains: &mut Vec<String>, issues: &mut Vec<ValidationIssue>) {
    let mut kept: Vec<String> = Vec::new();
    for (i, raw) in domains.drain(..).enumerate() {
        let d = raw.trim().to_ascii_lowercase();
        if !DOMAINS.contains(&d.as_str()) {
            issues.push(ValidationIssue::non_fatal(
                format!("domains[{i}]"),
                format!("\"{}\" is not a domain; removed", one_line(&raw)),
            ));
        } else if !kept.contains(&d) {
            kept.push(d);
        }
    }
    if kept.len() > MAX_DOMAINS {
        issues.push(ValidationIssue::non_fatal(
            "domains",
            format!(
                "`domains` has {} items; at most {MAX_DOMAINS} are allowed",
                kept.len()
            ),
        ));
        kept.truncate(MAX_DOMAINS);
    }
    if kept.is_empty() {
        issues.push(ValidationIssue::non_fatal(
            "domains",
            "no valid domain; used \"other\"",
        ));
        kept.push("other".to_owned());
    }
    *domains = kept;
}

/// A search query without quotation marks, brackets, wildcards, boolean operators (`AND`, `OR`, `NOT`, `&&`,
/// `||`), exclusions (`-word`), `+` prefixes and field prefixes (`site:`, `intitle:`); at most 6 words and 80
/// characters.
pub(crate) fn clean_query(raw: &str) -> String {
    const STRIP: [char; 18] = [
        '"', '\u{201C}', '\u{201D}', '\u{201E}', '\u{00AB}', '\u{00BB}', '(', ')', '[', ']', '{',
        '}', '*', '|', '^', '~', '`', '\\',
    ];
    let mut words = Vec::new();
    for token in raw.split_whitespace() {
        if matches!(token, "AND" | "OR" | "NOT" | "&&" | "||" | "&" | "|") {
            continue;
        }
        if token.starts_with('-') {
            continue;
        }
        let mut token = token.trim_start_matches('+');
        if let Some((field, rest)) = token.split_once(':')
            && !field.is_empty()
            && field.chars().all(char::is_alphabetic)
            && !rest.is_empty()
        {
            token = rest;
        }
        let cleaned: String = token.chars().filter(|c| !STRIP.contains(c)).collect();
        let cleaned = cleaned.trim_matches(|c: char| {
            matches!(
                c,
                '\'' | '\u{2018}' | '\u{2019}' | ',' | ';' | ':' | '.' | '!' | '?'
            )
        });
        if !cleaned.is_empty() {
            words.push(cleaned.to_owned());
        }
        if words.len() == MAX_QUERY_WORDS {
            break;
        }
    }
    clip(&words.join(" "), MAX_QUERY_CHARS, false)
}

/// The lowercase token set of a query, for deduplication.
fn token_set(q: &str) -> BTreeSet<String> {
    q.split_whitespace().map(str::to_lowercase).collect()
}

fn validate_queries(
    queries: &mut Vec<String>,
    original: &str,
    lang: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    let mut kept: Vec<String> = Vec::new();
    let mut sets: Vec<BTreeSet<String>> = Vec::new();
    for (i, raw) in queries.drain(..).enumerate() {
        let path = format!("keyword_queries[{i}]");
        let q = clean_query(&raw);
        if q.is_empty() {
            issues.push(ValidationIssue::non_fatal(path, "empty query; removed"));
            continue;
        }
        if q != one_line(&raw) {
            issues.push(ValidationIssue::non_fatal(
                path.clone(),
                "quotation marks or search operators removed",
            ));
        }
        let set = token_set(&q);
        if sets.contains(&set) {
            issues.push(ValidationIssue::non_fatal(
                path,
                format!("\"{q}\" repeats an earlier query; removed"),
            ));
            continue;
        }
        sets.push(set);
        kept.push(q);
    }

    // The first query uses only words of the entry (§8.4); otherwise a deterministic one is prepended.
    let original_words = content_set(original, lang);
    let first_ok = kept.first().is_some_and(|q| {
        let words = content_set(q, lang);
        !words.is_empty() && words.is_subset(&original_words)
    });
    if !first_ok {
        let det = deterministic_query(original, lang);
        if !det.is_empty() {
            let set = token_set(&det);
            if let Some(pos) = sets.iter().position(|s| *s == set) {
                kept.remove(pos);
                sets.remove(pos);
            }
            issues.push(ValidationIssue::non_fatal(
                "keyword_queries[0]",
                format!("the first query must use only words of the entry; added \"{det}\""),
            ));
            kept.insert(0, det);
        }
    }
    if kept.len() > MAX_QUERIES {
        issues.push(ValidationIssue::non_fatal(
            "keyword_queries",
            format!(
                "`keyword_queries` has {} items; at most {MAX_QUERIES} are allowed",
                kept.len()
            ),
        ));
        kept.truncate(MAX_QUERIES);
    }
    if kept.is_empty() {
        issues.push(ValidationIssue::non_fatal(
            "keyword_queries",
            "no usable query",
        ));
    }
    *queries = kept;
}

/// A query from the entry's own most frequent content words (ties: first occurrence), in text order, lowercase; at
/// most 5 words. `#tags` and links are ignored. Empty when the entry has no content words.
pub(crate) fn deterministic_query(original: &str, lang: &str) -> String {
    let text = without_tags_and_links(original);
    let stops: HashSet<&str> = tokens::stopwords(lang).iter().copied().collect();
    let mut stats: HashMap<String, (usize, usize)> = HashMap::new();
    for (i, w) in tokens::words(&text).into_iter().enumerate() {
        let lower = w.to_lowercase().replace('\u{2019}', "'");
        if lower.chars().count() < 2 || stops.contains(lower.as_str()) {
            continue;
        }
        let entry = stats.entry(lower).or_insert((0, i));
        entry.0 += 1;
    }
    let mut ranked: Vec<(String, usize, usize)> = stats
        .into_iter()
        .map(|(w, (n, first))| (w, n, first))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
    ranked.truncate(DETERMINISTIC_QUERY_WORDS);
    ranked.sort_by_key(|r| r.2);
    clean_query(
        &ranked
            .into_iter()
            .map(|r| r.0)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn validate_semantic_query(query: &mut String, issues: &mut Vec<ValidationIssue>) {
    let line = one_line(query);
    let range = unquoted_range(&line);
    let mut cleaned = line[range].to_owned();
    if cleaned.chars().count() > MAX_SEMANTIC_CHARS {
        issues.push(ValidationIssue::non_fatal(
            "semantic_query",
            format!("longer than {MAX_SEMANTIC_CHARS} characters; shortened"),
        ));
        cleaned = clip(&cleaned, MAX_SEMANTIC_CHARS, false);
    }
    if cleaned.is_empty() {
        issues.push(ValidationIssue::non_fatal("semantic_query", "empty"));
    }
    *query = cleaned;
}

// -------------------------------------------------------------------------------------------------------------------
// Conversion helpers
// -------------------------------------------------------------------------------------------------------------------

fn parse_wire_kind(kind: &str) -> EntryKind {
    match kind {
        "quote" => EntryKind::Quote,
        "question" => EntryKind::Question,
        "observation" => EntryKind::Observation,
        "reference" => EntryKind::Reference,
        _ => EntryKind::Thought,
    }
}

/// Parses a schema enum string into the cb-types enum with the same (snake_case) serde name.
pub(crate) fn parse_enum<T: serde::de::DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_value(Value::String(s.to_owned())).ok()
}

fn non_empty(s: String) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_owned())
    }
}

/// A user-stated source read like the capture grammar's attribution.
#[derive(Debug, PartialEq, Eq)]
struct StatedSource {
    author: String,
    work: Option<String>,
    locator: Option<String>,
}

/// `Author[, Work][, locator]` or `Author (Work[, locator])`; `None` for an empty source or a link.
fn parse_source(source: &str) -> Option<StatedSource> {
    let line = one_line(source);
    let line = line.trim_start_matches(DASHES).trim();
    if line.is_empty() || line.contains("://") || line.starts_with("www.") {
        return None;
    }
    let flat = match (line.find(" ("), line.ends_with(')')) {
        (Some(i), true) => format!("{}, {}", &line[..i], &line[i + 2..line.len() - 1]),
        _ => line.to_owned(),
    };
    let mut parts = flat.split(',').map(str::trim).filter(|p| !p.is_empty());
    let author = parts.next()?.to_owned();
    let work = parts.next().map(str::to_owned);
    let rest: Vec<&str> = parts.collect();
    let locator = (!rest.is_empty()).then(|| rest.join(", "));
    Some(StatedSource {
        author,
        work,
        locator,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(original: &str) -> ValidationCtx {
        ValidationCtx {
            original: Some(original.to_owned()),
            ..ValidationCtx::default()
        }
    }

    #[test]
    fn quote_core_finds_the_quotation() {
        let o = "\u{201C}We suffer more often in imagination than in reality.\u{201D} \u{2014} Seneca, Letters";
        assert_eq!(
            &o[quote_core(o)],
            "We suffer more often in imagination than in reality."
        );
        let o = "We suffer more in imagination than in reality \u{2014} Seneca";
        assert_eq!(
            &o[quote_core(o)],
            "We suffer more in imagination than in reality"
        );
        let o = "The unexamined life is not worth living\n\u{2014} Socrates, Apology";
        assert_eq!(
            &o[quote_core(o)],
            "The unexamined life is not worth living"
        );
        let o = "> A long excerpt from a book";
        assert_eq!(&o[quote_core(o)], "A long excerpt from a book");
        let o = "I love how Kant puts it: \"two things fill the mind with wonder\" in the Critique";
        assert_eq!(
            &o[quote_core(o)],
            "two things fill the mind with wonder"
        );
        // A dash inside prose followed by a lowercase clause is not an attribution.
        let o = "Plato is dear to me \u{2014} but dearer still is truth";
        assert_eq!(&o[quote_core(o)], o);
    }

    #[test]
    fn parse_source_reads_attributions() {
        assert_eq!(
            parse_source("Seneca, Letters, 13"),
            Some(StatedSource {
                author: "Seneca".into(),
                work: Some("Letters".into()),
                locator: Some("13".into())
            })
        );
        assert_eq!(
            parse_source("\u{2014} Marcus Aurelius (Meditations, Book 4)"),
            Some(StatedSource {
                author: "Marcus Aurelius".into(),
                work: Some("Meditations".into()),
                locator: Some("Book 4".into())
            })
        );
        assert_eq!(parse_source("https://example.com/x"), None);
        assert_eq!(parse_source("  "), None);
    }

    #[test]
    fn clean_query_strips_operators() {
        assert_eq!(
            clean_query("\"stoic ethics\" AND virtue -modern"),
            "stoic ethics virtue"
        );
        assert_eq!(
            clean_query("site:plato.stanford.edu +Seneca (anger)"),
            "plato.stanford.edu Seneca anger"
        );
        assert_eq!(
            clean_query("one two three four five six seven"),
            "one two three four five six"
        );
        assert_eq!(clean_query("Aristotle's ethics?"), "Aristotle's ethics");
        assert_eq!(clean_query("|| && *"), "");
    }

    #[test]
    fn normalize_tag_rules() {
        assert_eq!(normalize_tag("  #Stoic Ethics "), "stoic ethics");
        assert_eq!(normalize_tag("one two three four"), "one two three");
        assert_eq!(normalize_tag("\"memory.\""), "memory");
        assert_eq!(normalize_tag("ethics/virtue"), "ethics/virtue");
        assert!(normalize_tag(&"x".repeat(60)).chars().count() <= 40);
        assert_eq!(normalize_tag("#"), "");
    }

    #[test]
    fn deterministic_query_uses_top_words_in_text_order() {
        let q = deterministic_query(
            "Memory is a muscle; memory fades without practice #memory https://x.y",
            "en",
        );
        assert_eq!(q, "memory muscle fades without practice");
        assert_eq!(deterministic_query("the and of", "en"), "");
    }

    #[test]
    fn hint_rendering() {
        assert_eq!(
            hint_line(Some((EntryKind::Question, Provenance::Heuristic))).as_deref(),
            Some("<hint>looks like: question</hint>")
        );
        assert_eq!(
            hint_line(Some((EntryKind::Excerpt, Provenance::User))).as_deref(),
            Some("<hint>the author marked it as: quote</hint>")
        );
        assert_eq!(hint_line(None), None);
    }

    #[test]
    fn fallback_is_degraded_and_private() {
        let c = ctx(
            "\u{201C}We suffer more often in imagination than in reality.\u{201D} \u{2014} Seneca, Letters",
        );
        let out = Out::fallback(&c).expect("fallback");
        assert_eq!(out.kind, "quote");
        assert_eq!(
            out.quote.text,
            "We suffer more often in imagination than in reality."
        );
        assert_eq!(out.quote.author, "Seneca");
        assert!(out.tags.is_empty() && out.domains.is_empty() && out.semantic_query.is_empty());
        assert_eq!(out.keyword_queries.len(), 1);
        let prov = ModelProvenance {
            model: "qwen3.5:4b".into(),
            digest: None,
            prompt_id: "analyze".into(),
            prompt_version: 1,
        };
        let a = out.into_analysis(1, prov, None);
        assert!(a.degraded);
        assert_eq!(a.kind, EntryKind::Quote);
        assert_eq!(
            a.quote.and_then(|q| q.author_basis),
            Some(AuthorBasis::InText)
        );
        assert!(Out::fallback(&ValidationCtx::default()).is_none());
    }
}
