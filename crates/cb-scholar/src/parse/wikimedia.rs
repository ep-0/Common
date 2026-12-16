//! Wikipedia, Wikiquote and Wikidata Action API responses (owned by scholar-core).
//!
//! Wikiquote layout facts this module relies on (checked against the live API, docs/research/api-samples/SHAPES.md):
//! author pages put sourced quotations under a level-2 `Quotes` (or `Sourced`) heading with works nested at levels 3
//! and 4, followed by `Disputed`, `Misattributed` and `Quotes about <subject>`; a quotation is a `*` line, its
//! translation (for non-English originals) a `**` line, and the reference the deepest following sub-line. Work
//! titles are italic (`''Title''`).

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use regex::{Captures, Regex};
use serde::Deserialize;
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

use super::{SNIPPET_CHARS, clean_text, collapse_ws, cut_snippet, decode_entities, json_error};
use crate::SourceError;

/// The heading class of the Wikiquote section that encloses a quotation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WikiquoteSection {
    Sourced,
    Attributed,
    Misattributed,
    Disputed,
    /// Any other heading (its text).
    Other(String),
}

/// The minimum sliding-window token similarity, in percent, for a quotation to count as found on a page (§8.6).
pub(crate) const MATCH_THRESHOLD_PCT: usize = 85;

/// Quotations longer than this many tokens are matched by their first `MAX_QUOTE_TOKENS` tokens.
const MAX_QUOTE_TOKENS: usize = 80;

/// The most window ends of one line whose windows are measured exactly (see [`best_window`]); bounds the work a
/// hostile, repetitive line can cause.
const MAX_REFINED_ENDS: usize = 64;

// ------------------------------------------------------------------------------------------------------------------
// Shared Action API shapes

#[derive(Deserialize)]
struct ApiError {
    code: Option<String>,
    info: Option<String>,
}

impl ApiError {
    fn to_error(&self, source: &str) -> SourceError {
        SourceError::Parse(format!(
            "{source}: {}: {}",
            self.code.as_deref().unwrap_or("error"),
            self.info.as_deref().unwrap_or("")
        ))
    }
}

// ------------------------------------------------------------------------------------------------------------------
// Wikipedia

/// `pages` is an array with `formatversion=2` and an object keyed by page id otherwise.
#[derive(Deserialize)]
#[serde(untagged)]
enum Pages {
    List(Vec<WpPage>),
    Map(HashMap<String, WpPage>),
}

impl Default for Pages {
    fn default() -> Self {
        Self::List(Vec::new())
    }
}

#[derive(Deserialize)]
struct WpResponse {
    query: Option<WpQuery>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct WpQuery {
    #[serde(default)]
    pages: Pages,
}

#[derive(Deserialize)]
struct WpPage {
    pageid: Option<u64>,
    title: Option<String>,
    index: Option<u32>,
    extract: Option<String>,
    description: Option<String>,
    fullurl: Option<String>,
    canonicalurl: Option<String>,
    #[serde(default)]
    missing: serde_json::Value,
}

/// Parses a `generator=search` + `prop=extracts|info|description` response from the `lang` wiki. Pages are sorted by
/// their `index` (generator order is not preserved in `pages`).
pub fn wikipedia(json: &[u8], lang: &str) -> Result<Vec<Resource>, SourceError> {
    let resp: WpResponse = serde_json::from_slice(json).map_err(|e| json_error("Wikipedia", &e))?;
    if let Some(err) = resp.error {
        return Err(err.to_error("Wikipedia"));
    }
    let Some(query) = resp.query else {
        return Ok(Vec::new()); // a generator search without hits has no `query` object
    };
    let mut pages: Vec<WpPage> = match query.pages {
        Pages::List(v) => v,
        Pages::Map(m) => m.into_values().collect(),
    };
    pages.retain(|p| {
        matches!(
            p.missing,
            serde_json::Value::Null | serde_json::Value::Bool(false)
        )
    });
    pages.sort_by_key(|p| (p.index.unwrap_or(u32::MAX), p.pageid.unwrap_or(u64::MAX)));
    let lang = crate::sources::wiki_lang(lang);
    let mut out = Vec::with_capacity(pages.len());
    for p in pages {
        let Some(title) = p
            .title
            .as_deref()
            .map(collapse_ws)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let url = p
            .canonicalurl
            .or(p.fullurl)
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| {
                format!(
                    "https://{lang}.wikipedia.org/wiki/{}",
                    crate::sources::wiki_title_path(&title)
                )
            });
        let text = p
            .extract
            .as_deref()
            .map(clean_text)
            .filter(|t| !t.is_empty())
            .or_else(|| p.description.as_deref().map(clean_text))
            .filter(|t| !t.is_empty())
            .map(|t| cut_snippet(&t, SNIPPET_CHARS));
        let rank = u32::try_from(out.len() + 1).unwrap_or(u32::MAX);
        let native_id = p.pageid.map_or_else(|| title.clone(), |id| id.to_string());
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Encyclopedia,
            title,
            authors: Vec::new(),
            year: None,
            venue: Some("Wikipedia".to_owned()),
            doi: None,
            url,
            oa_url: None,
            snippet: text,
            citations: None,
            hits: vec![SourceHit {
                source: SourceId::Wikipedia,
                native_id,
                rank,
                query: String::new(),
            }],
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------
// Wikiquote search

#[derive(Deserialize)]
struct SearchResponse {
    query: Option<SearchQuery>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    search: Vec<SearchHit>,
}

#[derive(Deserialize)]
struct SearchHit {
    title: Option<String>,
    #[serde(default)]
    snippet: String,
}

/// Parses a Wikiquote `list=search` response into `(title, snippet, index)` triples. `list=search` has no `index`
/// field, so the index is the 1-based position in the response; snippets lose their `searchmatch` markup.
pub fn wikiquote_search(json: &[u8]) -> Result<Vec<(String, String, u32)>, SourceError> {
    let resp: SearchResponse =
        serde_json::from_slice(json).map_err(|e| json_error("Wikiquote", &e))?;
    if let Some(err) = resp.error {
        return Err(err.to_error("Wikiquote"));
    }
    let hits = resp.query.map(|q| q.search).unwrap_or_default();
    let mut out = Vec::with_capacity(hits.len());
    for h in hits {
        let Some(title) = h
            .title
            .as_deref()
            .map(collapse_ws)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let index = u32::try_from(out.len() + 1).unwrap_or(u32::MAX);
        out.push((title, clean_text(&h.snippet), index));
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------
// Wikidata search

#[derive(Deserialize)]
struct WdResponse {
    #[serde(default)]
    search: Vec<WdHit>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct WdHit {
    id: Option<String>,
    label: Option<String>,
    description: Option<String>,
    display: Option<WdDisplay>,
}

#[derive(Deserialize)]
struct WdDisplay {
    label: Option<WdText>,
    description: Option<WdText>,
}

#[derive(Deserialize)]
struct WdText {
    value: Option<String>,
}

/// Parses a Wikidata `wbsearchentities` response into `(qid, label, description)` triples, in response order.
/// Entries without a well-formed Q-ID are dropped; a missing label falls back to the display label, then the Q-ID.
pub fn wikidata_search(json: &[u8]) -> Result<Vec<(String, String, Option<String>)>, SourceError> {
    let resp: WdResponse = serde_json::from_slice(json).map_err(|e| json_error("Wikidata", &e))?;
    if let Some(err) = resp.error {
        return Err(err.to_error("Wikidata"));
    }
    let mut out = Vec::with_capacity(resp.search.len());
    for h in resp.search {
        let Some(id) = h.id.map(|i| i.trim().to_owned()).filter(|i| is_qid(i)) else {
            continue;
        };
        let display = h.display.as_ref();
        let label = h
            .label
            .or_else(|| {
                display
                    .and_then(|d| d.label.as_ref())
                    .and_then(|t| t.value.clone())
            })
            .map(|l| collapse_ws(&l))
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| id.clone());
        let description = h
            .description
            .or_else(|| {
                display
                    .and_then(|d| d.description.as_ref())
                    .and_then(|t| t.value.clone())
            })
            .map(|d| collapse_ws(&d))
            .filter(|d| !d.is_empty());
        out.push((id, label, description));
    }
    Ok(out)
}

/// `Q` followed by digits.
pub(crate) fn is_qid(s: &str) -> bool {
    s.len() > 1 && s.starts_with('Q') && s[1..].bytes().all(|b| b.is_ascii_digit())
}

// ------------------------------------------------------------------------------------------------------------------
// Wikiquote pages (action=parse)

/// One Wikiquote page as `action=parse&prop=sections|wikitext|properties` returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WikiquotePage {
    pub title: String,
    pub wikitext: String,
    pub sections: Vec<SectionInfo>,
    /// The page's Wikidata item (`properties.wikibase_item`).
    pub wikibase_item: Option<String>,
}

/// One entry of `parse.sections`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SectionInfo {
    pub level: u8,
    /// The heading text without markup.
    pub line: String,
    pub anchor: String,
}

#[derive(Deserialize)]
struct ParseResponse {
    parse: Option<ParseBody>,
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct ParseBody {
    title: Option<String>,
    wikitext: Option<serde_json::Value>,
    #[serde(default)]
    sections: Vec<RawSection>,
    properties: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawSection {
    level: Option<serde_json::Value>,
    line: Option<String>,
    anchor: Option<String>,
}

/// Parses an `action=parse` response (formatversion 1 or 2). `Ok(None)` when the page does not exist.
pub(crate) fn wikiquote_page(json: &[u8]) -> Result<Option<WikiquotePage>, SourceError> {
    let resp: ParseResponse =
        serde_json::from_slice(json).map_err(|e| json_error("Wikiquote", &e))?;
    if let Some(err) = resp.error {
        let code = err.code.as_deref().unwrap_or_default();
        if matches!(
            code,
            "missingtitle" | "invalidtitle" | "nosuchpageid" | "pagecannotexist"
        ) {
            return Ok(None);
        }
        return Err(err.to_error("Wikiquote"));
    }
    let Some(body) = resp.parse else {
        return Err(SourceError::Parse("Wikiquote: no parse result".into()));
    };
    let wikitext = match body.wikitext {
        Some(serde_json::Value::String(s)) => s,
        Some(serde_json::Value::Object(mut m)) => match m.remove("*") {
            Some(serde_json::Value::String(s)) => s,
            _ => return Err(SourceError::Parse("Wikiquote: no wikitext".into())),
        },
        _ => return Err(SourceError::Parse("Wikiquote: no wikitext".into())),
    };
    let sections = body
        .sections
        .into_iter()
        .filter_map(|s| {
            let level = match s.level? {
                serde_json::Value::String(l) => l.trim().parse::<u8>().ok()?,
                serde_json::Value::Number(n) => u8::try_from(n.as_u64()?).ok()?,
                _ => return None,
            };
            Some(SectionInfo {
                level,
                line: clean_text(s.line.as_deref().unwrap_or_default()),
                anchor: s.anchor.unwrap_or_default(),
            })
        })
        .collect();
    let wikibase_item = match body.properties {
        Some(serde_json::Value::Object(m)) => m
            .get("wikibase_item")
            .and_then(|v| v.as_str())
            .map(str::to_owned),
        Some(serde_json::Value::Array(items)) => items.iter().find_map(|p| {
            (p.get("name")?.as_str()? == "wikibase_item")
                .then(|| p.get("*")?.as_str().map(str::to_owned))
                .flatten()
        }),
        _ => None,
    }
    .filter(|q| is_qid(q));
    Ok(Some(WikiquotePage {
        title: body.title.map(|t| collapse_ws(&t)).unwrap_or_default(),
        wikitext,
        sections,
        wikibase_item,
    }))
}

// ------------------------------------------------------------------------------------------------------------------
// Locating a quotation on a page

/// Where a quotation sits on a Wikiquote page.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct QuoteLocation {
    pub section: WikiquoteSection,
    pub similarity: f32,
    /// The deepest sub-line under the matched line (the reference; `**` on simple pages, `***` under translations).
    pub citation_line: Option<String>,
    /// The headings between the level-2 category and the quotation, without markup, outermost first.
    pub headings: Vec<String>,
    /// The deepest italic heading span (Wikiquote writes work titles in italics), else an italic span of the
    /// citation line.
    pub work: Option<String>,
    /// The deepest enclosing heading (level, text without markup), for the section anchor.
    pub deepest_heading: Option<(u8, String)>,
}

/// Finds `quote` in a page's wikitext (sliding-window token similarity of at least 0.85) and returns the class of
/// the enclosing section heading, the similarity, and the `**` citation line under the quote, if any. `None` when the
/// quote is not on the page.
///
/// The class comes from the level-2 ancestor heading: `Quotes`/`Sourced` are [`WikiquoteSection::Sourced`],
/// `Attributed`/`Unsourced` [`WikiquoteSection::Attributed`], `Misattributed` and `Disputed` their own classes, and
/// anything else (including `Quotes about <subject>`, which holds quotations *by other people*) is
/// [`WikiquoteSection::Other`] with the heading text. The citation is the deepest sub-line under the matched line:
/// under a translated quotation the `**` line is the translation, and the reference is the `***` line.
#[must_use]
pub fn wikiquote_section_of(
    wikitext: &str,
    quote: &str,
) -> Option<(WikiquoteSection, f32, Option<String>)> {
    locate_quote(wikitext, quote).map(|l| (l.section, l.similarity, l.citation_line))
}

/// One line of wikitext, as far as quotation search cares.
#[derive(Clone, Copy, Debug)]
enum Item<'a> {
    Heading { level: u8, raw: &'a str },
    Bullet { depth: usize, raw: &'a str },
    Blank,
    Text,
}

static RE_HEADING: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"^(={1,6})\s*(.*?)\s*(={1,6})\s*(?:<!--.*?-->\s*)*$"));

/// Compiles a built-in pattern. The patterns are literals covered by the tests; should one ever fail to compile, it
/// is logged and treated as matching nothing, so this code never panics.
fn re(pattern: &str) -> Option<Regex> {
    match Regex::new(pattern) {
        Ok(r) => Some(r),
        Err(e) => {
            tracing::error!(error = %e, pattern, "a built-in regex failed to compile");
            None
        }
    }
}

/// `re.replace_all`, or the text unchanged when the pattern is unavailable.
fn replace_all<'t>(re: &Option<Regex>, text: &'t str, rep: impl regex::Replacer) -> Cow<'t, str> {
    match re {
        Some(r) => r.replace_all(text, rep),
        None => Cow::Borrowed(text),
    }
}

fn classify_line(line: &str) -> Item<'_> {
    let t = line.trim_end();
    if t.trim().is_empty() {
        return Item::Blank;
    }
    if t.starts_with('=')
        && let Some(c) = RE_HEADING.as_ref().and_then(|r| r.captures(t))
    {
        let open = c.get(1).map_or(0, |m| m.len());
        let close = c.get(3).map_or(0, |m| m.len());
        let level = open.min(close);
        if (1..=6).contains(&level)
            && let Some(raw) = c.get(2)
        {
            return Item::Heading {
                level: u8::try_from(level).unwrap_or(6),
                raw: raw.as_str(),
            };
        }
    }
    let prefix = t.len() - t.trim_start_matches(['*', '#', ':']).len();
    if prefix > 0 {
        return Item::Bullet {
            depth: prefix,
            raw: t[prefix..].trim(),
        };
    }
    Item::Text
}

/// The best-matching bullet line so far while scanning a page.
struct LineMatch<'a> {
    /// Index of the line in the page's items.
    line: usize,
    similarity: f32,
    /// The enclosing headings (level, raw text), outermost first.
    headings: Vec<(u8, &'a str)>,
}

/// Finds a quotation on a page; see [`wikiquote_section_of`].
pub(crate) fn locate_quote(wikitext: &str, quote: &str) -> Option<QuoteLocation> {
    let mut q = match_tokens(quote);
    q.truncate(MAX_QUOTE_TOKENS);
    if q.is_empty() {
        return None;
    }
    let need = (MATCH_THRESHOLD_PCT * q.len()).div_ceil(100);
    let qcount = counts(&q);
    let items: Vec<Item<'_>> = wikitext.lines().map(classify_line).collect();
    let mut path: Vec<(u8, &str)> = Vec::new();
    let mut best: Option<LineMatch<'_>> = None;
    for (i, item) in items.iter().enumerate() {
        match *item {
            Item::Heading { level, raw } => {
                while path.last().is_some_and(|&(l, _)| l >= level) {
                    path.pop();
                }
                path.push((level, raw));
            }
            Item::Bullet { raw, .. } => {
                let toks = match_tokens(&clean_wikitext(raw));
                if overlap(&qcount, &toks) < need {
                    continue;
                }
                if let Some(sim) = best_window(&q, &toks)
                    && best.as_ref().is_none_or(|b| sim > b.similarity)
                {
                    best = Some(LineMatch {
                        line: i,
                        similarity: sim,
                        headings: path.clone(),
                    });
                    // Nothing beats an exact match, and the first line with the best similarity wins.
                    if sim >= 1.0 {
                        break;
                    }
                }
            }
            Item::Blank | Item::Text => {}
        }
    }
    let LineMatch {
        line: idx,
        similarity,
        headings: path,
    } = best?;
    let citation_line = citation_after(&items, idx);
    // The category is the level-2 ancestor (or the shallowest heading on pages without level-2 headings).
    let cat_pos = path
        .iter()
        .position(|&(l, _)| l == 2)
        .or_else(|| (!path.is_empty()).then_some(0));
    let (section, below): (WikiquoteSection, &[(u8, &str)]) = match cat_pos {
        Some(p) => (classify_section(&clean_wikitext(path[p].1)), &path[p + 1..]),
        None => (WikiquoteSection::Other(String::new()), &path[..]),
    };
    let headings: Vec<String> = below
        .iter()
        .map(|&(_, raw)| clean_wikitext(raw))
        .filter(|h| !h.is_empty())
        .collect();
    let work = below
        .iter()
        .rev()
        .find_map(|&(_, raw)| italic_span(raw))
        .or_else(|| {
            items.get(idx + 1..).and_then(|rest| {
                // An italic title in the reference line ("[[Montaigne]], ''Essays'', II:32").
                let depth = match items[idx] {
                    Item::Bullet { depth, .. } => depth,
                    _ => 0,
                };
                rest.iter()
                    .take_while(|it| matches!(it, Item::Bullet { depth: d, .. } if *d > depth))
                    .find_map(|it| match it {
                        Item::Bullet { raw, .. } => italic_span(raw),
                        _ => None,
                    })
            })
        });
    let deepest_heading = path.last().map(|&(l, raw)| (l, clean_wikitext(raw)));
    Some(QuoteLocation {
        section,
        similarity,
        citation_line,
        headings,
        work,
        deepest_heading,
    })
}

/// The deepest sub-line directly under line `idx` (the first one at the greatest depth), cleaned.
fn citation_after(items: &[Item<'_>], idx: usize) -> Option<String> {
    let Item::Bullet { depth, .. } = items[idx] else {
        return None;
    };
    let mut best: Option<(usize, &str)> = None;
    for item in &items[idx + 1..] {
        match *item {
            Item::Bullet { depth: d, raw } if d > depth => {
                if best.is_none_or(|(bd, _)| d > bd) {
                    best = Some((d, raw));
                }
            }
            Item::Blank => {}
            Item::Bullet { .. } | Item::Heading { .. } | Item::Text => break,
        }
    }
    best.map(|(_, raw)| clean_wikitext(raw))
        .filter(|c| !c.is_empty())
}

/// The heading class of a level-2 heading's text.
fn classify_section(text: &str) -> WikiquoteSection {
    let t = text.trim().to_lowercase();
    if t.starts_with("quotes about")
        || t.starts_with("quotations about")
        || t.starts_with("about ")
        || t.starts_with("said about")
    {
        return WikiquoteSection::Other(text.trim().to_owned());
    }
    if t.contains("misattribut") || t.contains("misquot") {
        return WikiquoteSection::Misattributed;
    }
    if t.contains("disputed") || t.contains("dubious") || t.contains("doubtful") {
        return WikiquoteSection::Disputed;
    }
    if t.contains("attributed") || t.contains("unsourced") || t.contains("unverified") {
        return WikiquoteSection::Attributed;
    }
    if t == "quotes"
        || t == "quotations"
        || t == "sourced"
        || t == "sayings"
        || t.starts_with("sourced ")
        || t.starts_with("quotes from")
        || t.starts_with("quotes by")
        || t.starts_with("verified")
    {
        return WikiquoteSection::Sourced;
    }
    WikiquoteSection::Other(text.trim().to_owned())
}

static RE_ITALIC: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"''(.+?)''"));

/// The first italic span of a wikitext fragment (not bold), cleaned.
fn italic_span(raw: &str) -> Option<String> {
    RE_ITALIC
        .iter()
        .flat_map(|r| r.captures_iter(raw))
        .find_map(|c| {
            let inner = c.get(1)?.as_str();
            if inner.starts_with('\'') || inner.ends_with('\'') {
                return None;
            }
            let text = clean_wikitext(inner);
            (!text.is_empty()).then_some(text)
        })
}

// ------------------------------------------------------------------------------------------------------------------
// Page facts

/// What a page is about, as far as attribution goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PageFacts {
    /// An author page: the lead gives life dates, or the page has a `Quotes about ...` section.
    pub is_person: bool,
    /// The author an author page is about: its title without a `(disambiguation)` suffix.
    pub subject: Option<String>,
    /// For other pages (works, themes): the author the page credits, from a `Work (Author)` title or a lead
    /// "by [[Author]]".
    pub credited: Option<String>,
    /// The lead text without markup (at most 600 characters).
    pub lead: String,
}

static RE_PARENS: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"\(([^()]{2,120})\)"));
static RE_BY_LINK: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"\bby\s+'*\[\[(?:w:)?([^\]|#]+)(?:\|([^\]]+))?\]\]"));

/// Classifies a page from its title and wikitext.
pub(crate) fn page_facts(title: &str, wikitext: &str) -> PageFacts {
    let lead_raw: String = wikitext
        .lines()
        .take_while(|l| !matches!(classify_line(l), Item::Heading { .. }))
        .collect::<Vec<_>>()
        .join("\n");
    let lead_clean = clean_wikitext(&lead_raw);
    let lead: String = lead_clean.chars().take(600).collect();
    let has_life_dates = RE_PARENS
        .iter()
        .flat_map(|r| r.captures_iter(&lead))
        .take(3)
        .any(|c| c.get(1).is_some_and(|m| looks_like_life_dates(m.as_str())));
    let has_about = wikitext.lines().any(|l| match classify_line(l) {
        Item::Heading { level: 2, raw } => matches!(
            classify_section(&clean_wikitext(raw)),
            WikiquoteSection::Other(h) if h.to_lowercase().starts_with("quotes about")
                || h.to_lowercase().starts_with("about ")
        ),
        _ => false,
    });
    let is_person = has_life_dates || has_about;
    let (base, paren) = split_title(title);
    let subject = is_person.then(|| base.to_owned()).filter(|s| !s.is_empty());
    let credited = if is_person {
        None
    } else {
        paren
            .filter(|p| looks_like_name(p))
            .map(str::to_owned)
            .or_else(|| {
                RE_BY_LINK
                    .as_ref()
                    .and_then(|r| r.captures(&lead_raw))
                    .and_then(|c| {
                        let shown = c.get(2).or_else(|| c.get(1))?.as_str();
                        let name = clean_wikitext(shown);
                        looks_like_name(&name).then_some(name)
                    })
            })
    };
    PageFacts {
        is_person,
        subject,
        credited,
        lead,
    }
}

/// `"Apology (Plato)"` -> `("Apology", Some("Plato"))`.
fn split_title(title: &str) -> (&str, Option<&str>) {
    let t = title.trim();
    if let Some(stripped) = t.strip_suffix(')')
        && let Some(open) = stripped.rfind(" (")
    {
        return (stripped[..open].trim(), Some(stripped[open + 2..].trim()));
    }
    (t, None)
}

/// A parenthetical such as `c. 4 BC – A.D. 65`, `1878–1965` or `born 1946`.
fn looks_like_life_dates(s: &str) -> bool {
    let lower = s.to_lowercase();
    let numbers = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|run| (1..=4).contains(&run.len()))
        .count();
    let born = lower.starts_with("born") || lower.starts_with("b. ");
    let ranged = s.contains(['\u{2013}', '\u{2014}', '-']) || lower.contains(" to ");
    (born && numbers >= 1) || (ranged && numbers >= 2)
}

/// One to five words, starting with an uppercase letter.
fn looks_like_name(s: &str) -> bool {
    let words = s.split_whitespace().count();
    (1..=5).contains(&words) && s.chars().next().is_some_and(char::is_uppercase)
}

// ------------------------------------------------------------------------------------------------------------------
// Tokens and similarity

/// Tokens for quotation matching: NFKD-folded (diacritics dropped), lowercase, apostrophes removed, split on anything
/// that is not a letter or digit.
pub(crate) fn match_tokens(s: &str) -> Vec<String> {
    let folded: String = s
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .filter(|c| !matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '\u{02BC}'))
        .flat_map(char::to_lowercase)
        .collect();
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

fn counts(tokens: &[String]) -> HashMap<&str, usize> {
    let mut m = HashMap::new();
    for t in tokens {
        *m.entry(t.as_str()).or_insert(0) += 1;
    }
    m
}

/// Multiset intersection size of the quotation's tokens and `line`.
fn overlap(q: &HashMap<&str, usize>, line: &[String]) -> usize {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut n = 0;
    for t in line {
        if let Some(&max) = q.get(t.as_str()) {
            let c = seen.entry(t.as_str()).or_insert(0);
            if *c < max {
                *c += 1;
                n += 1;
            }
        }
    }
    n
}

/// The best similarity (`1 - word_levenshtein / max(len)`) of `q` against any window of `line` whose length can reach
/// the threshold, if it reaches the threshold.
///
/// One pass of Sellers' semi-global edit distance (O(|q| x |line|)) gives, for every end position, the smallest
/// distance of `q` to any window ending there. A window of length `m` at distance `d` passes when
/// `d <= 15% x max(n, m)`, and `m <= n + d`, so only ends whose smallest distance `d` has `85 d <= 15 n` can hold a
/// passing window, and no window ending there does better than `d / (n + d)`. Those ends are then measured exactly
/// (one edit-distance table per end gives every window length at once), lowest distance first, until the bound shows
/// that no remaining end can win, at most [`MAX_REFINED_ENDS`] of them. An exact occurrence ends the search at once.
fn best_window(q: &[String], line: &[String]) -> Option<f32> {
    let n = q.len();
    if n == 0 || line.is_empty() {
        return None;
    }
    let slack = 100 - MATCH_THRESHOLD_PCT;
    let max_d = (slack * n) / MATCH_THRESHOLD_PCT;
    // d >= |n - m| and d <= 15% of max(n, m) bound the useful window lengths.
    let min_m = (MATCH_THRESHOLD_PCT * n).div_ceil(100).max(1);
    let max_m = (100 * n) / MATCH_THRESHOLD_PCT;
    // Sellers: col[i] = the smallest distance of q[..i] to a window ending at the current position.
    let mut col: Vec<usize> = (0..=n).collect();
    let mut next = vec![0; n + 1];
    // Candidate ends, by their smallest distance (the first few of each).
    let mut ends: Vec<Vec<usize>> = vec![Vec::new(); max_d + 1];
    for (j, word) in line.iter().enumerate() {
        next[0] = 0;
        for (i, qw) in q.iter().enumerate() {
            let sub = col[i] + usize::from(qw != word);
            next[i + 1] = sub.min(col[i + 1] + 1).min(next[i] + 1);
        }
        std::mem::swap(&mut col, &mut next);
        let d = col[n];
        if d == 0 {
            return Some(1.0);
        }
        if let Some(bucket) = ends.get_mut(d)
            && bucket.len() < MAX_REFINED_ENDS
        {
            bucket.push(j);
        }
    }
    let mut best: Option<(usize, usize)> = None; // (distance, max_len) of the best window
    let mut refined = 0;
    'by_distance: for (d, bucket) in ends.iter().enumerate() {
        // No window ending at these ends does better than d / (n + d).
        if best.is_some_and(|(bd, bl)| d * bl >= bd * (n + d)) {
            break;
        }
        for &end in bucket {
            if refined == MAX_REFINED_ENDS {
                break 'by_distance;
            }
            refined += 1;
            let dist = distances_ending_at(q, line, end, max_m);
            for (m, &dm) in dist.iter().enumerate().skip(min_m) {
                let max_len = n.max(m);
                if 100 * (max_len - dm.min(max_len)) >= MATCH_THRESHOLD_PCT * max_len
                    && best.is_none_or(|(bd, bl)| dm * bl < bd * max_len)
                {
                    best = Some((dm, max_len));
                }
            }
        }
    }
    best.map(|(d, max_len)| 1.0 - d as f32 / max_len as f32)
}

/// `out[m]` is the word-level Levenshtein distance between `q` and the window of `line` of length `m` that ends at
/// index `end` (inclusive), for every `m` up to `max_m` (and up to the start of the line). Both sequences are read
/// backwards, so the prefixes of the reversed window are exactly the windows ending at `end`.
fn distances_ending_at(q: &[String], line: &[String], end: usize, max_m: usize) -> Vec<usize> {
    let start = (end + 1).saturating_sub(max_m);
    let window = line.get(start..=end).unwrap_or_default();
    let mut prev: Vec<usize> = (0..=window.len()).collect();
    let mut cur = vec![0; window.len() + 1];
    for (i, x) in q.iter().rev().enumerate() {
        cur[0] = i + 1;
        for (k, y) in window.iter().rev().enumerate() {
            let sub = prev[k] + usize::from(x != y);
            cur[k + 1] = sub.min(prev[k + 1] + 1).min(cur[k] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev
}

// ------------------------------------------------------------------------------------------------------------------
// Wikitext to text

static RE_COMMENT: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"(?s)<!--.*?-->"));
static RE_REF: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"(?is)<ref[^>]*/>|<ref[^>]*>.*?</ref>"));
static RE_W_TEMPLATE: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"\{\{\s*w\s*\|([^{}|]*)(?:\|([^{}|]*))?\}\}"));
static RE_TEMPLATE: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"\{\{[^{}]*\}\}"));
static RE_LINK: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"\[\[([^\[\]]*)\]\]"));
static RE_EXTLINK: LazyLock<Option<Regex>> =
    LazyLock::new(|| re(r"\[(?:https?:)?//[^\s\]]+(?:\s+([^\]]*))?\]"));
static RE_BR: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"(?i)<br\s*/?>"));
static RE_TAG: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"</?[a-zA-Z][^>]*>"));
static RE_BOLD_ITALIC: LazyLock<Option<Regex>> = LazyLock::new(|| re(r"'{2,}"));

/// Plain text of a wikitext fragment: comments, `<ref>`s and templates removed (`{{w|X}}` keeps X), links replaced by
/// their labels (file and category links dropped), bold and italic quotes removed, tags stripped, entities decoded,
/// whitespace collapsed.
pub(crate) fn clean_wikitext(s: &str) -> String {
    let s = replace_all(&RE_COMMENT, s, "");
    let s = replace_all(&RE_REF, &s, "");
    let mut s = replace_all(&RE_W_TEMPLATE, &s, |c: &Captures<'_>| {
        c.get(2)
            .or_else(|| c.get(1))
            .map_or_else(String::new, |m| m.as_str().to_owned())
    })
    .into_owned();
    for _ in 0..5 {
        let next = replace_all(&RE_TEMPLATE, &s, "");
        if next == s {
            break;
        }
        s = next.into_owned();
    }
    for _ in 0..6 {
        let next = replace_all(&RE_LINK, &s, |c: &Captures<'_>| {
            link_label(c.get(1).map_or("", |m| m.as_str()))
        });
        if next == s {
            break;
        }
        s = next.into_owned();
    }
    let s = replace_all(&RE_EXTLINK, &s, "${1}");
    let s = replace_all(&RE_BR, &s, " ");
    let s = replace_all(&RE_TAG, &s, "");
    let s = replace_all(&RE_BOLD_ITALIC, &s, "");
    collapse_ws(&decode_entities(&s))
}

/// The text a `[[...]]` link shows.
fn link_label(inner: &str) -> String {
    let inner = inner.trim().trim_start_matches(':');
    let lower = inner.to_ascii_lowercase();
    if ["file:", "image:", "category:", "media:"]
        .iter()
        .any(|p| lower.starts_with(p))
    {
        return String::new();
    }
    if let Some((_, label)) = inner.split_once('|') {
        return label.to_owned();
    }
    // An unpiped interwiki link ("w:Stoicism") shows its target without the prefix.
    match inner.split_once(':') {
        Some((prefix, rest))
            if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_lowercase()) =>
        {
            rest.to_owned()
        }
        _ => inner.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rel: &str) -> Vec<u8> {
        cb_testkit::fixture(rel)
    }

    fn seneca() -> WikiquotePage {
        wikiquote_page(&fixture("scholar/wikiquote/parse_seneca_the_younger.json"))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn regexes_compile() {
        for re in [
            &RE_HEADING,
            &RE_ITALIC,
            &RE_PARENS,
            &RE_BY_LINK,
            &RE_COMMENT,
            &RE_REF,
            &RE_W_TEMPLATE,
            &RE_TEMPLATE,
            &RE_LINK,
            &RE_EXTLINK,
            &RE_BR,
            &RE_TAG,
            &RE_BOLD_ITALIC,
        ] {
            assert!(re.is_some());
        }
    }

    #[test]
    fn wikipedia_pages_are_sorted_by_index() {
        let hits = wikipedia(
            &fixture("scholar/wikipedia/en_search_procrastination.json"),
            "en",
        )
        .unwrap();
        let titles: Vec<&str> = hits.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Procrastination",
                "Bedtime procrastination",
                "National Procrastination Week",
                "The Procrastinator",
                "Stop Procrastinating"
            ]
        );
        let ranks: Vec<u32> = hits.iter().map(|r| r.hits[0].rank).collect();
        assert_eq!(ranks, [1, 2, 3, 4, 5]);
        let first = &hits[0];
        assert_eq!(first.url, "https://en.wikipedia.org/wiki/Procrastination");
        assert_eq!(first.kind, ResourceKind::Encyclopedia);
        assert_eq!(first.hits[0].source, SourceId::Wikipedia);
        assert_eq!(first.hits[0].native_id, "149973");
        assert!(
            first
                .snippet
                .as_deref()
                .unwrap()
                .starts_with("Procrastination is an avoidance coping behavior")
        );
        assert!(
            hits.iter()
                .all(|h| h.snippet.as_ref().unwrap().chars().count() <= 300)
        );
    }

    #[test]
    fn wikipedia_empty_error_and_formatversion_1() {
        assert!(
            wikipedia(&fixture("scholar/wikipedia/search_empty.json"), "en")
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            wikipedia(br#"{"error":{"code":"badvalue","info":"bad"}}"#, "en"),
            Err(SourceError::Parse(_))
        ));
        assert!(matches!(
            wikipedia(b"not json", "en"),
            Err(SourceError::Parse(_))
        ));
        let v1 = br#"{"query":{"pages":{"12":{"pageid":12,"title":"B","index":2},
            "7":{"pageid":7,"title":"A","index":1,"extract":"A is a letter."},
            "-1":{"title":"Gone","missing":""}}}}"#;
        let hits = wikipedia(v1, "de").unwrap();
        let titles: Vec<&str> = hits.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["A", "B"]);
        assert_eq!(hits[1].url, "https://de.wikipedia.org/wiki/B");
    }

    #[test]
    fn wikiquote_search_fixtures() {
        let hits =
            wikiquote_search(&fixture("scholar/wikiquote/search_phrase_imagination.json")).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "Seneca the Younger");
        assert_eq!(hits[0].2, 1);
        assert!(
            hits[0]
                .1
                .contains("suffer more often in imagination than in reality")
        );
        assert!(!hits[0].1.contains("searchmatch"));
        let hits = wikiquote_search(&fixture("scholar/wikiquote/search_seneca.json")).unwrap();
        let titles: Vec<&str> = hits.iter().map(|h| h.0.as_str()).collect();
        assert_eq!(
            titles[..3],
            ["Seneca", "Seneca the Younger", "Seneca the Elder"]
        );
        assert_eq!(
            hits.iter().map(|h| h.2).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
        assert!(
            hits[0].1.starts_with("Seneca can refer to"),
            "{}",
            hits[0].1
        );
        assert!(
            wikiquote_search(&fixture("scholar/wikiquote/search_empty.json"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn wikidata_search_fixtures() {
        let hits =
            wikidata_search(&fixture("scholar/wikidata/wbsearchentities_seneca.json")).unwrap();
        assert_eq!(hits.len(), 5);
        assert_eq!(hits[0].0, "Q2054");
        assert_eq!(hits[0].1, "Seneca");
        assert!(
            hits[0]
                .2
                .as_deref()
                .unwrap()
                .starts_with("Roman Stoic philosopher, statesman and dramatist")
        );
        assert_eq!(hits[1].2.as_deref(), Some("male given name"));
        assert!(
            wikidata_search(&fixture("scholar/wikidata/wbsearchentities_empty.json"))
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            wikidata_search(b"[1,"),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn parse_page_fixture() {
        let page = seneca();
        assert_eq!(page.title, "Seneca the Younger");
        assert_eq!(page.wikibase_item.as_deref(), Some("Q2054"));
        assert!(page.wikitext.len() > 100_000);
        assert_eq!(page.sections[0].level, 2);
        assert_eq!(page.sections[0].line, "Quotes");
        assert!(
            page.sections
                .iter()
                .any(|s| s.line == "Letter XIII: On Groundless Fears"
                    && s.anchor == "Letter_XIII:_On_Groundless_Fears")
        );
        // Without `properties` there is no Q-ID.
        let no_props = wikiquote_page(&fixture(
            "scholar/wikiquote/parse_sections_wikitext_seneca_the_younger.json",
        ))
        .unwrap()
        .unwrap();
        assert_eq!(no_props.wikibase_item, None);
        // A missing page is not an error.
        assert_eq!(
            wikiquote_page(&fixture("scholar/wikiquote/parse_missingtitle.json")).unwrap(),
            None
        );
        // formatversion=1 shapes.
        let v1 = br#"{"parse":{"title":"T","wikitext":{"*":"== Quotes ==\n* Hi."},"sections":[{"level":"2","line":"Quotes","anchor":"Quotes"}],
            "properties":[{"name":"wikibase_item","*":"Q42"}]}}"#;
        let p = wikiquote_page(v1).unwrap().unwrap();
        assert_eq!(p.wikitext, "== Quotes ==\n* Hi.");
        assert_eq!(p.wikibase_item.as_deref(), Some("Q42"));
        assert!(matches!(
            wikiquote_page(br#"{"error":{"code":"internal_api_error","info":"x"}}"#),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn sourced_translation_quote_is_found_with_its_work() {
        let page = seneca();
        let loc = locate_quote(
            &page.wikitext,
            "We suffer more often in imagination than in reality.",
        )
        .unwrap();
        assert_eq!(loc.section, WikiquoteSection::Sourced);
        assert!(loc.similarity >= 0.99, "{}", loc.similarity);
        // The matched line is the `**` translation; nothing deeper follows it.
        assert_eq!(loc.citation_line, None);
        assert_eq!(
            loc.headings,
            [
                "Epistulae Morales ad Lucilium (Moral Letters to Lucilius)",
                "Letter XIII: On Groundless Fears"
            ]
        );
        assert_eq!(loc.work.as_deref(), Some("Epistulae Morales ad Lucilium"));
        assert_eq!(
            loc.deepest_heading,
            Some((4, "Letter XIII: On Groundless Fears".to_owned()))
        );
        let (section, sim, cite) = wikiquote_section_of(
            &page.wikitext,
            "we suffer more often in imagination than in reality",
        )
        .unwrap();
        assert_eq!(section, WikiquoteSection::Sourced);
        assert!(sim > 0.99);
        assert_eq!(cite, None);
    }

    #[test]
    fn latin_original_gets_the_deepest_reference_line() {
        let page = seneca();
        let loc = locate_quote(
            &page.wikitext,
            "sic vive cum hominibus tamquam deus videat, si loquere cum deo tamquam homines audiant",
        )
        .unwrap();
        assert_eq!(loc.section, WikiquoteSection::Sourced);
        assert_eq!(loc.citation_line.as_deref(), Some("Line 5."));
        assert_eq!(
            loc.headings.last().map(String::as_str),
            Some("Letter X: On living to oneself")
        );
    }

    #[test]
    fn top_level_quote_cites_its_reference() {
        let page = seneca();
        let (section, _, cite) = wikiquote_section_of(
            &page.wikitext,
            "To be angry with a man is to hate him; to hate him is to wish him harm",
        )
        .unwrap();
        assert_eq!(section, WikiquoteSection::Sourced);
        assert_eq!(
            cite.as_deref(),
            Some("Seneca, On Anger (De Ira) 2.34.5 (translated by John W. Basore)")
        );
    }

    #[test]
    fn misattributed_disputed_and_about_sections() {
        let page = seneca();
        let (s, _, cite) =
            wikiquote_section_of(&page.wikitext, "If you wish to be loved, love.").unwrap();
        assert_eq!(s, WikiquoteSection::Misattributed);
        assert!(cite.unwrap().contains("attributes it to Hecato"));
        let (s, _, _) = wikiquote_section_of(
            &page.wikitext,
            "Luck is what happens when preparation meets opportunity.",
        )
        .unwrap();
        assert_eq!(s, WikiquoteSection::Disputed);
        let (s, _, cite) = wikiquote_section_of(
            &page.wikitext,
            "Caligula used to say that Seneca, who was very popular just then, composed mere school exercises",
        )
        .unwrap();
        assert_eq!(s, WikiquoteSection::Other("Quotes about Seneca".into()));
        assert_eq!(cite.as_deref(), Some("Suetonius, Caligula, 53."));
    }

    #[test]
    fn paraphrases_and_absent_quotes() {
        let page = seneca();
        // One word changed in a nine-word quotation: 8/9 = 0.89 >= 0.85.
        let (s, sim, _) = wikiquote_section_of(
            &page.wikitext,
            "We suffer more often in imagination than in fact.",
        )
        .unwrap();
        assert_eq!(s, WikiquoteSection::Sourced);
        assert!((0.85..0.95).contains(&sim), "{sim}");
        // A loose paraphrase is not a match.
        assert_eq!(
            wikiquote_section_of(
                &page.wikitext,
                "Our imagination makes us suffer more than real life does."
            ),
            None
        );
        assert_eq!(
            wikiquote_section_of(&page.wikitext, "The unexamined life is not worth living."),
            None
        );
        assert_eq!(wikiquote_section_of(&page.wikitext, "  "), None);
    }

    #[test]
    fn curly_quotes_and_markup_do_not_matter() {
        let page = seneca();
        // The wikitext has '''bold''' and [[links]] inside this quotation.
        let (s, sim, _) = wikiquote_section_of(
            &page.wikitext,
            "\u{201C}The best ideas are common property.\u{201D}",
        )
        .unwrap();
        assert_eq!(s, WikiquoteSection::Sourced);
        assert!(sim > 0.99);
    }

    #[test]
    fn section_classes() {
        assert_eq!(classify_section("Quotes"), WikiquoteSection::Sourced);
        assert_eq!(classify_section("Sourced"), WikiquoteSection::Sourced);
        assert_eq!(classify_section("Attributed"), WikiquoteSection::Attributed);
        assert_eq!(classify_section("Unsourced"), WikiquoteSection::Attributed);
        assert_eq!(
            classify_section("Misattributed"),
            WikiquoteSection::Misattributed
        );
        assert_eq!(classify_section("Disputed"), WikiquoteSection::Disputed);
        assert_eq!(
            classify_section("Quotes about Seneca"),
            WikiquoteSection::Other("Quotes about Seneca".into())
        );
        assert_eq!(
            classify_section("External links"),
            WikiquoteSection::Other("External links".into())
        );
    }

    #[test]
    fn page_facts_tell_authors_from_works() {
        let page = seneca();
        let f = page_facts(&page.title, &page.wikitext);
        assert!(f.is_person);
        assert_eq!(f.subject.as_deref(), Some("Seneca the Younger"));
        assert!(
            f.lead.starts_with("Lucius Annaeus Seneca (c. 4 BC"),
            "{}",
            f.lead
        );
        let work = page_facts(
            "Apology (Plato)",
            "'''''Apology''''' is a dialogue by [[Plato]] of the speech of [[Socrates]].\n== Quotes ==\n* x",
        );
        assert!(!work.is_person);
        assert_eq!(work.subject, None);
        assert_eq!(work.credited.as_deref(), Some("Plato"));
        let theme = page_facts(
            "Gifts",
            "'''[[w:Gift|Gifts]]''' are given.\n== Quotes ==\n* x\n** [[Seneca the Younger]], De Beneficiis",
        );
        assert!(!theme.is_person);
        assert_eq!(theme.credited, None);
        let poet = page_facts(
            "Ann Example (poet)",
            "'''Ann Example''' (born 1946) is a poet.\n== Quotes ==",
        );
        assert!(poet.is_person);
        assert_eq!(poet.subject.as_deref(), Some("Ann Example"));
    }

    #[test]
    fn wikitext_cleaning() {
        assert_eq!(
            clean_wikitext(
                "'''[[w:Seneca the Younger|Lucius Annaeus Seneca]]''' (c. [[4 BC]] – A.D. [[65]])"
            ),
            "Lucius Annaeus Seneca (c. 4 BC – A.D. 65)"
        );
        assert_eq!(
            clean_wikitext("[[File:X.jpg|thumb|right|[[Time]] discovers [[truth]].]]Text"),
            "Text"
        );
        assert_eq!(
            clean_wikitext("See {{w|Stoicism}} and {{w|Zeno of Citium|Zeno}}{{cite|a=b}}."),
            "See Stoicism and Zeno."
        );
        assert_eq!(
            clean_wikitext(
                "[https://example.org/x ''Letters to Lucilius'', letter 91] <ref>note</ref>a<br/>b &amp; c"
            ),
            "Letters to Lucilius, letter 91 a b & c"
        );
        assert_eq!(
            clean_wikitext("[[w:Stoicism]] <!-- hidden -->ok"),
            "Stoicism ok"
        );
    }

    #[test]
    fn tokens_fold_case_diacritics_and_apostrophes() {
        assert_eq!(
            match_tokens("Don\u{2019}t — Épictète's “Enchiridion”, 1.5"),
            ["dont", "epictetes", "enchiridion", "1", "5"]
        );
    }

    #[test]
    fn window_similarity() {
        let t = |s: &str| match_tokens(s);
        assert_eq!(best_window(&t("a b c"), &t("x a b c y")), Some(1.0));
        assert_eq!(
            best_window(&t("a b c d e f g h i j"), &t("a b c d e f g h i z")),
            Some(0.9)
        );
        assert_eq!(
            best_window(&t("a b c d e f g h i j"), &t("a b c d e f g h y z")),
            None
        );
        // An inserted word costs one edit.
        let sim = best_window(&t("a b c d e f g h i j"), &t("a b c d e X f g h i j")).unwrap();
        assert!((sim - 10.0 / 11.0).abs() < 1e-6, "{sim}");
        // Windows ending at "c" of "x a c": "c", "a c", "x a c".
        assert_eq!(
            distances_ending_at(&t("a b c"), &t("x a c"), 2, 3),
            [3, 2, 1, 2]
        );
        assert_eq!(
            distances_ending_at(&t("a b c"), &t("x a c"), 2, 2),
            [3, 2, 1]
        );
    }

    /// The old exhaustive search: every window length, every position.
    fn exhaustive(q: &[String], line: &[String]) -> Option<f32> {
        let n = q.len();
        let min_m = (MATCH_THRESHOLD_PCT * n).div_ceil(100).max(1);
        let max_m = (100 * n) / MATCH_THRESHOLD_PCT;
        let mut best: Option<(usize, usize)> = None;
        for m in min_m..=max_m.min(line.len()) {
            for end in m - 1..line.len() {
                let d = distances_ending_at(q, line, end, m)[m];
                let max_len = n.max(m);
                if 100 * (max_len - d.min(max_len)) >= MATCH_THRESHOLD_PCT * max_len
                    && best.is_none_or(|(bd, bl)| d * bl < bd * max_len)
                {
                    best = Some((d, max_len));
                }
            }
        }
        best.map(|(d, max_len)| 1.0 - d as f32 / max_len as f32)
    }

    #[test]
    fn the_fast_window_search_agrees_with_the_exhaustive_one() {
        // A small deterministic generator over a five-word vocabulary, so near matches are common.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let words = ["a", "b", "c", "d", "e"];
        for _ in 0..400 {
            let n = 1 + usize::try_from(next() % 24).unwrap();
            let q: Vec<String> = (0..n)
                .map(|_| words[usize::try_from(next() % 5).unwrap()].to_owned())
                .collect();
            let mut line: Vec<String> = Vec::new();
            for _ in 0..1 + next() % 4 {
                // Pieces of the quote with random edits, separated by noise.
                for w in &q {
                    match next() % 10 {
                        0 => {}
                        1 => line.push("z".to_owned()),
                        2 => {
                            line.push(w.clone());
                            line.push("y".to_owned());
                        }
                        _ => line.push(w.clone()),
                    }
                }
                for _ in 0..next() % 5 {
                    line.push(words[usize::try_from(next() % 5).unwrap()].to_owned());
                }
            }
            assert_eq!(
                best_window(&q, &line),
                exhaustive(&q, &line),
                "q = {q:?}, line = {line:?}"
            );
        }
    }

    #[test]
    fn a_long_repetitive_line_is_searched_quickly() {
        // The quotation repeated with one word changed each time: no exact match, near matches everywhere.
        let q: Vec<String> = (0..80).map(|i| format!("w{i}")).collect();
        let mut line = Vec::new();
        for rep in 0..2_000 {
            for (i, w) in q.iter().enumerate() {
                line.push(if i == rep % 80 {
                    "x".to_owned()
                } else {
                    w.clone()
                });
            }
        }
        let t0 = std::time::Instant::now();
        let sim = best_window(&q, &line).unwrap();
        assert!((sim - (1.0 - 1.0 / 80.0)).abs() < 1e-6, "{sim}");
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            t0.elapsed()
        );
    }
}
