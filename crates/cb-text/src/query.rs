//! The Book query language (§1 F3, §4.2). Each term becomes a removable chip; free words go to FTS5 (bm25) through
//! cb-store's sanitizer.
//!
//! Terms are separated by whitespace. A value with spaces is quoted: `by:"Marcus Aurelius"`, `in:"Idle Hours"`,
//! `#"free will"`. Matching of keys and values is case-insensitive; author, folio and tag values keep their case
//! (the store compares them case-insensitively).
//!
//! | Term | Effect |
//! |---|---|
//! | `word`, `"a phrase"` | free text (`EntryQuery::text`, words and phrases joined by single spaces) |
//! | `#tag`, `-#tag` | `tags_all`, `tags_none` (`#private` / `-#private` mean `is:private` / `-is:private`) |
//! | `kind:quote` (also `kind:quote,thought`; empty items such as a trailing comma are skipped) | `kinds` |
//! | `by:<author>` | `author` |
//! | `in:<folio>` | `collection = CollectionRef::Name` (resolved by the store) |
//! | `collection:<uuid>` | `collection = CollectionRef::Id` |
//! | `source:sep` | `source` (any `SourceId` name: `open_alex`, `openalex`, `europe-pmc`...) |
//! | `is:inbox`, `is:untagged`, `is:flagged` | `inbox`, `untagged`, `flagged_only` |
//! | `is:homeless`, `is:housed` | `placement` (negated: the other one) |
//! | `is:private`, `is:starred` (`-is:...`) | `private`, `starred` = `Some(true)` (`Some(false)`) |
//! | `is:archived`, `is:trashed` (`-is:...`) | `Visibility::Only` (`Visibility::Exclude`) |
//! | `include:archived`, `include:trashed` | `Visibility::Include` |
//! | `has:sources`, `has:links` (`-has:...`) | `Some(true)` (`Some(false)`) |
//! | `status:failed` (also `status:failed,partial`) | `statuses` |
//! | `attribution:misattributed` | `attribution` |
//! | `before:YYYY[-MM[-DD]]` | created before the period starts |
//! | `after:YYYY[-MM[-DD]]` | created after the period ends (`after:2024` = from 2025-01-01) |
//! | `since:7d`, `4w`, `3m`, `1y` | created at or after `now` minus that span (resolved when parsed) |
//! | `since:YYYY[-MM[-DD]]` | created at or after the period starts |
//! | `before:`/`after:`/`since:` + RFC 3339 instant | exact bound (`since:2024-05-01T08:30:00Z`) |
//! | `sort:<key>[-asc\|-desc]` | `sort`, `dir` |
//!
//! Dates are UTC (the parser is pure and has no time zone). `created` is the half-open range `[from, to)` with
//! `Timestamp::MIN` / `Timestamp::MAX` for an open end; several date terms intersect.
//!
//! Sort keys: `new` (Created, Desc), `old` (Created, Asc), `touched` (Updated), `relevance`, `title`, `kind`, `tags`,
//! `author`, `sources`, `used`, `status`, `stale` (also `created`, `updated`). Without a suffix the key's
//! `EntrySort::default_dir` applies (`old` defaults to Asc). Without any `sort:` term a query with free text sorts by
//! Relevance (Desc), and one without by Created (Desc).
//!
//! A term with an unknown key or value (`foo:bar`, `kind:poem`, `-is:inbox`) is free text; a known key with an empty
//! value (`kind:` or `kind:,` while typing) and a lone `#` are ignored.

use std::ops::Range;

use cb_types::{
    AttributionStatus, CollectionId, CollectionRef, EntryKind, EntryQuery, EntrySort, EntryStatus,
    PlacementFilter, SortDir, SourceId, Timestamp, Visibility,
};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, ZonedDateTime};
use uuid::Uuid;

/// One recognized query term, shown as a removable chip.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FilterChip {
    /// Display text of the chip.
    pub label: String,
    /// Byte range in the raw query that produced the chip (removing the chip removes this range).
    pub span: Range<usize>,
    /// The term was negated (`-#tag`).
    pub negated: bool,
}

/// Parses a query. Pure: no lookups (`in:<folio>` stays a name; the store resolves it).
///
/// Grammar:
///
/// ```text
/// words | "phrase" | #tag | -#tag | kind:quote|thought|... | by:author | in:<folio> (-> CollectionRef::Name)
/// | source:sep | is:inbox|homeless|housed|private|starred|untagged|flagged | is:archived|trashed (-> Visibility::Only)
/// | has:sources|links | before:YYYY[-MM[-DD]] | after:... | since:7d|4w|3m
/// | sort:<key>[-asc|-desc] with key = new (Created Desc) | old (Created Asc) | touched | relevance | title | kind | tags
///   | author | sources | used | status | stale
/// ```
///
/// Without a `-asc`/`-desc` suffix the key's `EntrySort::default_dir` applies. `now` anchors relative terms
/// (`since:`). See the module documentation for the complete term list.
#[must_use]
pub fn parse_query(raw: &str, now: Timestamp) -> (EntryQuery, Vec<FilterChip>) {
    let mut q = EntryQuery::default();
    let mut chips = Vec::new();
    let mut free: Vec<&str> = Vec::new();
    let mut from: Option<Timestamp> = None;
    let mut to: Option<Timestamp> = None;
    let mut sort: Option<(EntrySort, SortDir)> = None;

    for tok in tokenize(raw) {
        let text = &raw[tok.clone()];
        let (negated, body) = match text.strip_prefix('-') {
            Some(b) if !b.is_empty() => (true, b),
            _ => (false, text),
        };
        let mut ctx = Ctx {
            q: &mut q,
            from: &mut from,
            to: &mut to,
            sort: &mut sort,
            now,
        };
        match apply_term(&mut ctx, body, negated) {
            Outcome::Applied(label) => chips.push(FilterChip {
                label,
                span: tok,
                negated,
            }),
            Outcome::Ignored => {}
            Outcome::Free => free.push(text),
        }
    }

    if !free.is_empty() {
        q.text = Some(free.join(" "));
    }
    if from.is_some() || to.is_some() {
        q.created = Some((from.unwrap_or(Timestamp::MIN), to.unwrap_or(Timestamp::MAX)));
    }
    let (s, d) = sort.unwrap_or_else(|| default_sort(q.text.is_some()));
    q.sort = s;
    q.dir = d;
    (q, chips)
}

/// The sort of a query without a `sort:` term.
fn default_sort(has_text: bool) -> (EntrySort, SortDir) {
    if has_text {
        (EntrySort::Relevance, SortDir::Desc)
    } else {
        (EntrySort::Created, SortDir::Desc)
    }
}

/// Splits on whitespace; a quotation (`"…"`, `“…”`) inside a token keeps its spaces.
fn tokenize(raw: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut chars = raw.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut end = start;
        while let Some(&(i, c)) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            chars.next();
            end = i + c.len_utf8();
            if let Some(close) = closing_quote(c) {
                // Consume through the closing quote (or to the end of the input).
                for (j, d) in chars.by_ref() {
                    end = j + d.len_utf8();
                    if close(d) {
                        break;
                    }
                }
            }
        }
        // An unterminated quotation runs to the end of the input, but not over trailing whitespace.
        out.push(start..start + raw[start..end].trim_end().len());
    }
    out
}

/// For an opening quote, the predicate recognizing its closing quote.
fn closing_quote(c: char) -> Option<fn(char) -> bool> {
    match c {
        '"' => Some(|d| d == '"'),
        '\u{201C}' => Some(|d| d == '\u{201D}'),
        _ => None,
    }
}

/// A value without its quotation marks: `"Marcus Aurelius"` -> `Marcus Aurelius` (an unterminated quotation runs to
/// the end; text after the closing quote is ignored). The flag says whether it was quoted.
fn unquote(v: &str) -> (&str, bool) {
    let mut chars = v.char_indices();
    let Some((_, first)) = chars.next() else {
        return (v, false);
    };
    let Some(close) = closing_quote(first) else {
        return (v, false);
    };
    let start = first.len_utf8();
    for (i, d) in chars {
        if close(d) {
            return (&v[start..i], true);
        }
    }
    (&v[start..], true)
}

struct Ctx<'a> {
    q: &'a mut EntryQuery,
    from: &'a mut Option<Timestamp>,
    to: &'a mut Option<Timestamp>,
    sort: &'a mut Option<(EntrySort, SortDir)>,
    now: Timestamp,
}

enum Outcome {
    Applied(String),
    Ignored,
    Free,
}

fn apply_term(ctx: &mut Ctx<'_>, body: &str, negated: bool) -> Outcome {
    if let Some(tag) = body.strip_prefix('#') {
        let (tag, quoted) = unquote(tag);
        if tag.is_empty() {
            return if quoted {
                Outcome::Free
            } else {
                Outcome::Ignored
            };
        }
        if !quoted && tag.eq_ignore_ascii_case("private") {
            ctx.q.private = Some(!negated);
            return Outcome::Applied("Private".to_owned());
        }
        if negated {
            ctx.q.tags_none.push(tag.to_owned());
        } else {
            ctx.q.tags_all.push(tag.to_owned());
        }
        return Outcome::Applied(format!("#{tag}"));
    }
    let Some((key, raw_value)) = body.split_once(':') else {
        return Outcome::Free;
    };
    let key = key.to_ascii_lowercase();
    if !KEYS.contains(&key.as_str()) {
        return Outcome::Free;
    }
    let (value, _) = unquote(raw_value);
    if value.trim().is_empty() {
        return Outcome::Ignored;
    }
    let lower = value.to_lowercase();
    let applied = match key.as_str() {
        "is" => apply_is(ctx.q, &lower, negated),
        "has" => {
            let v = Some(!negated);
            match lower.as_str() {
                "sources" | "source" => {
                    ctx.q.has_sources = v;
                    Some("Has sources".to_owned())
                }
                "links" | "link" => {
                    ctx.q.has_links = v;
                    Some("Has links".to_owned())
                }
                _ => None,
            }
        }
        _ if negated => None,
        "kind" => {
            let Some(items) = list_items(&lower) else {
                return Outcome::Ignored;
            };
            let kinds: Option<Vec<EntryKind>> = items.into_iter().map(parse_kind).collect();
            kinds.map(|ks| {
                let label = ks
                    .iter()
                    .map(|k| kind_name(*k))
                    .collect::<Vec<_>>()
                    .join(", ");
                ctx.q.kinds.extend(ks);
                format!("Kind: {label}")
            })
        }
        "status" => {
            let Some(items) = list_items(&lower) else {
                return Outcome::Ignored;
            };
            let statuses: Option<Vec<EntryStatus>> = items.into_iter().map(parse_status).collect();
            statuses.map(|ss| {
                let label = ss
                    .iter()
                    .map(|s| status_name(*s))
                    .collect::<Vec<_>>()
                    .join(", ");
                ctx.q.statuses.extend(ss);
                format!("Status: {label}")
            })
        }
        "by" => {
            ctx.q.author = Some(value.to_owned());
            Some(format!("By: {value}"))
        }
        "in" => {
            ctx.q.collection = Some(CollectionRef::Name(value.to_owned()));
            Some(format!("Folio: {value}"))
        }
        "collection" => Uuid::parse_str(value.trim()).ok().map(|u| {
            ctx.q.collection = Some(CollectionRef::Id(CollectionId::from_uuid(u)));
            format!("Collection: {u}")
        }),
        "source" => parse_source(&lower).map(|s| {
            ctx.q.source = Some(s);
            format!("Source: {}", source_label(s))
        }),
        "attribution" => parse_attribution(&lower).map(|a| {
            ctx.q.attribution = Some(a);
            format!("Attribution: {}", attribution_name(a).replace('_', " "))
        }),
        "include" => match lower.as_str() {
            "archived" => {
                ctx.q.archived = Visibility::Include;
                Some("Including archived".to_owned())
            }
            "trashed" => {
                ctx.q.trashed = Visibility::Include;
                Some("Including trashed".to_owned())
            }
            _ => None,
        },
        "before" => parse_bound(value).map(|b| {
            let t = match b {
                Bound::Period { start, .. } => start,
                Bound::Instant(t) => t,
            };
            *ctx.to = Some(ctx.to.map_or(t, |old| old.min(t)));
            format!("Before {value}")
        }),
        "after" => parse_bound(value).map(|b| {
            let t = match b {
                Bound::Period { end, .. } => end,
                Bound::Instant(t) => t,
            };
            *ctx.from = Some(ctx.from.map_or(t, |old| old.max(t)));
            format!("After {value}")
        }),
        "since" => parse_since(value, ctx.now).map(|t| {
            *ctx.from = Some(ctx.from.map_or(t, |old| old.max(t)));
            format!("Since {value}")
        }),
        "sort" => parse_sort(&lower).map(|(s, d)| {
            *ctx.sort = Some((s, d));
            sort_label(s, d)
        }),
        _ => None,
    };
    applied.map_or(Outcome::Free, Outcome::Applied)
}

/// The non-empty items of a comma-separated value (`quote,` while the next item is being typed), or `None` when
/// there are none (`,`).
fn list_items(value: &str) -> Option<Vec<&str>> {
    let items: Vec<&str> = value
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    (!items.is_empty()).then_some(items)
}

const KEYS: &[&str] = &[
    "kind",
    "by",
    "in",
    "collection",
    "source",
    "is",
    "has",
    "include",
    "status",
    "attribution",
    "before",
    "after",
    "since",
    "sort",
];

fn apply_is(q: &mut EntryQuery, v: &str, negated: bool) -> Option<String> {
    let label = match (v, negated) {
        ("inbox", false) => {
            q.inbox = true;
            "Inbox"
        }
        ("untagged", false) => {
            q.untagged = true;
            "Untagged"
        }
        ("flagged", false) => {
            q.flagged_only = true;
            "Flagged"
        }
        ("homeless", n) => {
            q.placement = if n {
                PlacementFilter::Placed
            } else {
                PlacementFilter::Homeless
            };
            "Homeless"
        }
        ("housed", n) => {
            q.placement = if n {
                PlacementFilter::Homeless
            } else {
                PlacementFilter::Placed
            };
            "Housed"
        }
        ("private", n) => {
            q.private = Some(!n);
            "Private"
        }
        ("starred", n) => {
            q.starred = Some(!n);
            "Starred"
        }
        ("archived", n) => {
            q.archived = if n {
                Visibility::Exclude
            } else {
                Visibility::Only
            };
            "Archived"
        }
        ("trashed", n) => {
            q.trashed = if n {
                Visibility::Exclude
            } else {
                Visibility::Only
            };
            "Trashed"
        }
        _ => return None,
    };
    Some(label.to_owned())
}

fn kind_name(k: EntryKind) -> &'static str {
    match k {
        EntryKind::Thought => "thought",
        EntryKind::Quote => "quote",
        EntryKind::Excerpt => "excerpt",
        EntryKind::Question => "question",
        EntryKind::Observation => "observation",
        EntryKind::Reference => "reference",
        EntryKind::Insight => "insight",
    }
}

fn parse_kind(v: &str) -> Option<EntryKind> {
    let v = v.trim();
    let find = |s: &str| EntryKind::ALL.into_iter().find(|k| kind_name(*k) == s);
    find(v).or_else(|| v.strip_suffix('s').and_then(find))
}

fn status_name(s: EntryStatus) -> &'static str {
    match s {
        EntryStatus::New => "new",
        EntryStatus::Enriching => "enriching",
        EntryStatus::Ready => "ready",
        EntryStatus::Partial => "partial",
        EntryStatus::Failed => "failed",
        EntryStatus::Waiting => "waiting",
    }
}

fn parse_status(v: &str) -> Option<EntryStatus> {
    let v = v.trim();
    EntryStatus::ALL.into_iter().find(|s| status_name(*s) == v)
}

fn attribution_name(a: AttributionStatus) -> &'static str {
    match a {
        AttributionStatus::Verified => "verified",
        AttributionStatus::AttributedOnly => "attributed_only",
        AttributionStatus::Misattributed => "misattributed",
        AttributionStatus::Disputed => "disputed",
        AttributionStatus::Conflict => "conflict",
        AttributionStatus::NotFound => "not_found",
    }
}

fn parse_attribution(v: &str) -> Option<AttributionStatus> {
    let v = v.replace(['-', ' '], "_");
    AttributionStatus::ALL
        .into_iter()
        .find(|a| attribution_name(*a) == v)
}

fn source_name(s: SourceId) -> &'static str {
    match s {
        SourceId::OpenAlex => "open_alex",
        SourceId::OpenAlexSemantic => "open_alex_semantic",
        SourceId::Wikipedia => "wikipedia",
        SourceId::Sep => "sep",
        SourceId::Iep => "iep",
        SourceId::Wikiquote => "wikiquote",
        SourceId::Wikidata => "wikidata",
        SourceId::OpenLibrary => "open_library",
        SourceId::Gutenberg => "gutenberg",
        SourceId::Crossref => "crossref",
        SourceId::SemanticScholar => "semantic_scholar",
        SourceId::Core => "core",
        SourceId::Doaj => "doaj",
        SourceId::Arxiv => "arxiv",
        SourceId::EuropePmc => "europe_pmc",
    }
}

fn source_label(s: SourceId) -> &'static str {
    match s {
        SourceId::OpenAlex => "OpenAlex",
        SourceId::OpenAlexSemantic => "OpenAlex (semantic)",
        SourceId::Wikipedia => "Wikipedia",
        SourceId::Sep => "SEP",
        SourceId::Iep => "IEP",
        SourceId::Wikiquote => "Wikiquote",
        SourceId::Wikidata => "Wikidata",
        SourceId::OpenLibrary => "Open Library",
        SourceId::Gutenberg => "Project Gutenberg",
        SourceId::Crossref => "Crossref",
        SourceId::SemanticScholar => "Semantic Scholar",
        SourceId::Core => "CORE",
        SourceId::Doaj => "DOAJ",
        SourceId::Arxiv => "arXiv",
        SourceId::EuropePmc => "Europe PMC",
    }
}

fn parse_source(v: &str) -> Option<SourceId> {
    let squash = |s: &str| {
        s.chars()
            .filter(|c| !matches!(c, '_' | '-' | ' '))
            .collect::<String>()
    };
    let v = squash(v);
    SourceId::ALL
        .into_iter()
        .find(|s| squash(source_name(*s)) == v)
}

/// The parsed value of `before:` / `after:`.
enum Bound {
    /// A calendar period `[start, end)` (UTC).
    Period { start: Timestamp, end: Timestamp },
    /// An RFC 3339 instant.
    Instant(Timestamp),
}

fn parse_bound(v: &str) -> Option<Bound> {
    if v.contains(['T', 't']) {
        return v.parse::<Timestamp>().ok().map(Bound::Instant);
    }
    let parts: Vec<&str> = v.split('-').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
        || parts[0].len() != 4
    {
        return None;
    }
    if parts.iter().skip(1).any(|p| p.len() > 2) {
        return None;
    }
    let year: i16 = parts[0].parse().ok()?;
    let num = |i: usize| -> Option<i8> { parts.get(i).map(|p| p.parse().ok()).unwrap_or(Some(1)) };
    let (month, day) = (num(1)?, num(2)?);
    let start = Date::new(year, month, day).ok()?;
    let end = match parts.len() {
        1 => Date::new(year.checked_add(1)?, 1, 1).ok()?,
        2 if month == 12 => Date::new(year.checked_add(1)?, 1, 1).ok()?,
        2 => Date::new(year, month + 1, 1).ok()?,
        3 => start.tomorrow().ok()?,
        _ => return None,
    };
    Some(Bound::Period {
        start: utc_midnight(start)?,
        end: utc_midnight(end)?,
    })
}

fn utc_midnight(d: Date) -> Option<Timestamp> {
    d.to_zoned_datetime(TimeZone::UTC)
        .ok()
        .map(|z| z.timestamp())
}

fn parse_since(v: &str, now: Timestamp) -> Option<Timestamp> {
    let lower = v.to_ascii_lowercase();
    if let Some(unit) = lower
        .chars()
        .last()
        .filter(|c| matches!(c, 'd' | 'w' | 'm' | 'y'))
    {
        let digits = &lower[..lower.len() - 1];
        if !digits.is_empty() && digits.len() <= 6 && digits.bytes().all(|b| b.is_ascii_digit()) {
            let n: i64 = digits.parse().ok()?;
            let span = match unit {
                'd' => Span::new().try_days(n),
                'w' => Span::new().try_weeks(n),
                'm' => Span::new().try_months(n),
                _ => Span::new().try_years(n),
            }
            .ok()?;
            let z: ZonedDateTime = now.to_zoned_datetime(TimeZone::UTC);
            return z.checked_sub(span).ok().map(|z| z.timestamp());
        }
    }
    match parse_bound(v)? {
        Bound::Period { start, .. } => Some(start),
        Bound::Instant(t) => Some(t),
    }
}

/// `(name, sort, default dir)` of each sort key; the first name of a sort is the one `render_query` writes (except
/// Created, which renders as `new`/`old`).
const SORT_KEYS: &[(&str, EntrySort, SortDir)] = &[
    ("new", EntrySort::Created, SortDir::Desc),
    ("old", EntrySort::Created, SortDir::Asc),
    ("created", EntrySort::Created, SortDir::Desc),
    ("touched", EntrySort::Updated, SortDir::Desc),
    ("updated", EntrySort::Updated, SortDir::Desc),
    ("relevance", EntrySort::Relevance, SortDir::Desc),
    ("title", EntrySort::Title, SortDir::Asc),
    ("kind", EntrySort::Kind, SortDir::Asc),
    ("tags", EntrySort::Tags, SortDir::Asc),
    ("author", EntrySort::Author, SortDir::Asc),
    ("sources", EntrySort::Sources, SortDir::Desc),
    ("used", EntrySort::Used, SortDir::Desc),
    ("status", EntrySort::Status, SortDir::Asc),
    ("stale", EntrySort::Stale, SortDir::Asc),
];

fn parse_sort(v: &str) -> Option<(EntrySort, SortDir)> {
    let (key, dir) = if let Some(k) = v.strip_suffix("-asc") {
        (k, Some(SortDir::Asc))
    } else if let Some(k) = v.strip_suffix("-desc") {
        (k, Some(SortDir::Desc))
    } else {
        (v, None)
    };
    let &(_, sort, default) = SORT_KEYS.iter().find(|(name, _, _)| *name == key)?;
    Some((sort, dir.unwrap_or(default)))
}

fn sort_name(s: EntrySort) -> &'static str {
    match s {
        EntrySort::Created => "new",
        EntrySort::Updated => "touched",
        EntrySort::Relevance => "relevance",
        EntrySort::Title => "title",
        EntrySort::Kind => "kind",
        EntrySort::Tags => "tags",
        EntrySort::Author => "author",
        EntrySort::Sources => "sources",
        EntrySort::Used => "used",
        EntrySort::Status => "status",
        EntrySort::Stale => "stale",
    }
}

/// The `sort:` term for a sort and direction: `new`, `old`, `title`, `title-desc`...
fn sort_term(s: EntrySort, d: SortDir) -> String {
    if s == EntrySort::Created {
        return if d == SortDir::Desc {
            "new".to_owned()
        } else {
            "old".to_owned()
        };
    }
    if d == s.default_dir() {
        sort_name(s).to_owned()
    } else {
        format!(
            "{}-{}",
            sort_name(s),
            if d == SortDir::Asc { "asc" } else { "desc" }
        )
    }
}

fn sort_label(s: EntrySort, d: SortDir) -> String {
    let name = match (s, d) {
        (EntrySort::Created, SortDir::Desc) => return "Sort: newest".to_owned(),
        (EntrySort::Created, SortDir::Asc) => return "Sort: oldest".to_owned(),
        (EntrySort::Updated, _) => "recently touched",
        (EntrySort::Used, _) => "most used",
        _ => sort_name(s),
    };
    if d == s.default_dir() {
        format!("Sort: {name}")
    } else {
        format!("Sort: {name}, reversed")
    }
}

/// Renders a query back to the query language. Round-trips through [`parse_query`] (including the sort direction);
/// used for smart collections.
///
/// Terms come in a fixed order with the free text last. `offset` and `limit` are paging, not part of the language,
/// and are not rendered. A query round-trips exactly when its `text` is what [`parse_query`] produces (free words and
/// phrases joined by single spaces, nothing that parses as a term) and its strings are non-empty and do not contain
/// both `"` and `”`. In particular `parse_query(render_query(q))` equals `q` for every `q` that `parse_query` returns
/// from a query in which no term contains both `"` and `”`.
///
/// Relative dates are not preserved: [`parse_query`] resolves `since:7d` against its `now`, and `EntryQuery` keeps
/// only the resulting instant, so the rendering is the fixed `since:<instant>`. A smart collection that should follow
/// the clock ("the last 7 days") must store the query text the user typed and parse it again with the current `now`
/// on every use, not store `render_query(parse_query(raw, now))`.
#[must_use]
pub fn render_query(q: &EntryQuery) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.extend(q.kinds.iter().map(|k| format!("kind:{}", kind_name(*k))));
    parts.extend(q.tags_all.iter().map(|t| format!("#{}", tag_value(t))));
    parts.extend(q.tags_none.iter().map(|t| format!("-#{}", tag_value(t))));
    if let Some(a) = &q.author {
        parts.push(format!("by:{}", quote_value(a)));
    }
    match &q.collection {
        Some(CollectionRef::Name(n)) => parts.push(format!("in:{}", quote_value(n))),
        Some(CollectionRef::Id(id)) => parts.push(format!("collection:{id}")),
        None => {}
    }
    if let Some(s) = q.source {
        parts.push(format!("source:{}", source_name(s)));
    }
    parts.extend(
        q.statuses
            .iter()
            .map(|s| format!("status:{}", status_name(*s))),
    );
    if let Some(a) = q.attribution {
        parts.push(format!("attribution:{}", attribution_name(a)));
    }
    match q.placement {
        PlacementFilter::Any => {}
        PlacementFilter::Homeless => parts.push("is:homeless".to_owned()),
        PlacementFilter::Placed => parts.push("is:housed".to_owned()),
    }
    for (flag, term) in [
        (q.inbox, "is:inbox"),
        (q.untagged, "is:untagged"),
        (q.flagged_only, "is:flagged"),
    ] {
        if flag {
            parts.push(term.to_owned());
        }
    }
    for (value, term) in [
        (q.private, "is:private"),
        (q.starred, "is:starred"),
        (q.has_sources, "has:sources"),
        (q.has_links, "has:links"),
    ] {
        match value {
            Some(true) => parts.push(term.to_owned()),
            Some(false) => parts.push(format!("-{term}")),
            None => {}
        }
    }
    for (vis, name) in [(q.archived, "archived"), (q.trashed, "trashed")] {
        match vis {
            Visibility::Exclude => {}
            Visibility::Include => parts.push(format!("include:{name}")),
            Visibility::Only => parts.push(format!("is:{name}")),
        }
    }
    if let Some((from, to)) = q.created {
        if from != Timestamp::MIN {
            parts.push(format!("since:{}", render_instant(from)));
        }
        // The fully open range still needs a term (`before:` the last instant), or it would parse back as `None`.
        if to != Timestamp::MAX || from == Timestamp::MIN {
            parts.push(format!("before:{}", render_instant(to)));
        }
    }
    let text = q.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
    if (q.sort, q.dir) != default_sort(text.is_some()) {
        parts.push(format!("sort:{}", sort_term(q.sort, q.dir)));
    }
    // Free text goes last: an unterminated quotation in it runs to the end of the query.
    if let Some(t) = text {
        parts.push(t.to_owned());
    }
    parts.join(" ")
}

/// A UTC midnight as `YYYY-MM-DD`, anything else as RFC 3339.
fn render_instant(t: Timestamp) -> String {
    let z = t.to_zoned_datetime(TimeZone::UTC);
    let midnight =
        z.hour() == 0 && z.minute() == 0 && z.second() == 0 && z.subsec_nanosecond() == 0;
    if midnight && (0..=9999).contains(&z.year()) {
        format!("{:04}-{:02}-{:02}", z.year(), z.month(), z.day())
    } else {
        t.to_string()
    }
}

/// Whether a bare value would not come back unchanged from the tokenizer and [`unquote`].
fn needs_quotes(v: &str) -> bool {
    v.is_empty()
        || v.chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\u{201C}' | '\u{201D}'))
}

fn quote_value(v: &str) -> String {
    if !needs_quotes(v) {
        v.to_owned()
    } else if !v.contains('"') {
        format!("\"{v}\"")
    } else {
        format!("\u{201C}{v}\u{201D}")
    }
}

/// A tag as written after `#`: bare, or quoted when it has spaces or quotes or is literally "private".
fn tag_value(t: &str) -> String {
    if t.eq_ignore_ascii_case("private") && !needs_quotes(t) {
        format!("\"{t}\"")
    } else {
        quote_value(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenizer_keeps_quoted_spaces() {
        let raw = r#"  foo "a b" by:"Marcus Aurelius" #"free will"  x"#;
        let toks: Vec<&str> = tokenize(raw).into_iter().map(|r| &raw[r]).collect();
        assert_eq!(
            toks,
            vec![
                "foo",
                "\"a b\"",
                "by:\"Marcus Aurelius\"",
                "#\"free will\"",
                "x"
            ]
        );
    }

    #[test]
    fn unterminated_quote_runs_to_end() {
        let raw = "by:\"Marcus Aur";
        assert_eq!(tokenize(raw), vec![0..raw.len()]);
        assert_eq!(unquote("\"Marcus Aur"), ("Marcus Aur", true));
    }

    #[test]
    fn period_bounds() {
        let Some(Bound::Period { start, end }) = parse_bound("2024") else {
            panic!("year")
        };
        assert_eq!(start.to_string(), "2024-01-01T00:00:00Z");
        assert_eq!(end.to_string(), "2025-01-01T00:00:00Z");
        let Some(Bound::Period { start, end }) = parse_bound("2024-12") else {
            panic!("month")
        };
        assert_eq!(start.to_string(), "2024-12-01T00:00:00Z");
        assert_eq!(end.to_string(), "2025-01-01T00:00:00Z");
        let Some(Bound::Period { start, end }) = parse_bound("2024-02-29") else {
            panic!("day")
        };
        assert_eq!(start.to_string(), "2024-02-29T00:00:00Z");
        assert_eq!(end.to_string(), "2024-03-01T00:00:00Z");
        assert!(parse_bound("2023-02-29").is_none());
        assert!(parse_bound("24").is_none());
        assert!(parse_bound("2024-13").is_none());
        assert!(parse_bound("2024-1-1x").is_none());
        assert!(parse_bound("9999").is_none());
    }
}
