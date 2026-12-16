//! Responses of the opt-in sources: Crossref, Semantic Scholar, CORE, DOAJ, arXiv and Europe PMC (owned by
//! scholar-sources). These signatures fill the `SNIP` of DESIGN §4.10 `parse`.
//!
//! Every parser keeps only http(s) links, prefers the DOI resolver (`https://doi.org/<doi>`) as the canonical URL,
//! strips HTML/JATS from abstracts and cuts snippets to 300 characters on a word boundary. Hits carry 1-based ranks in
//! response order and an empty `query` (the hub fills it in).
//!
//! Text fields may be markup (Crossref's JATS, Europe PMC's HTML) or plain text (Semantic Scholar, CORE, DOAJ, the
//! arXiv summary), and plain-text abstracts are full of `x<y` and `0<p<1`. So only real tags are treated as markup
//! ([`markup_text`]); any other `<` is literal text, and the arXiv summary (already decoded by the XML reader) is never
//! decoded again.
//!
//! JSON records are read one at a time and leniently ([`records`], [`lenient_vec`], [`lenient_count`]): a `null`
//! list, an out-of-range count or one odd record drops a field or that record, never the whole page.

use std::sync::LazyLock;

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use regex::Regex;
use serde::Deserialize;
use serde::de::{DeserializeOwned, Deserializer};
use serde_json::Value;

use super::{SNIPPET_CHARS, clean_text, collapse_ws, cut_snippet, decode_entities, json_error};
use crate::SourceError;
use crate::sources::crossref::normalize_doi;

// ------------------------------------------------------------------------------------------------------------------
// Text: markup or plain

/// A markup tag or comment at the start of the text: a known HTML, JATS or MathML element (namespaced JATS/MathML
/// names are all accepted) whose attributes, if any, are written `name="value"`. Anything else beginning with `<` is
/// literal text (`x<y`, `0<p<1`, `a<b and c>d`).
static TAG: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r#"(?is)^(?:<!--.*?-->|</?(?:(?:jats|mml|xlink|xhtml|html):[a-z][a-z0-9_.-]*|p|br|hr|i|b|u|s|em|strong|sub|sup|span|div|a|small|big|tt|code|pre|h[1-6]|ul|ol|li|dl|dt|dd|blockquote|q|cite|abbr|font|sc|italic|bold|title|sec|abstract|label|list|list-item|inline-formula|disp-formula|math|mi|mo|mn|ms|mtext|mrow|msub|msup|msubsup|mfrac|msqrt|table|tbody|thead|tr|td|th|img|section|figure|header)(?:\s+[a-z_:][a-z0-9_:.-]*\s*=\s*(?:"[^"<>]*"|'[^'<>]*'))*\s*/?>)"#,
    )
    .map_err(|e| tracing::error!(error = %e, "the markup tag pattern does not compile"))
    .ok()
});

/// Plain text of a field that may be HTML/JATS or plain text, whitespace collapsed.
///
/// With real tags in it ([`TAG`]), every other `<` is escaped first and the whole is converted as HTML (so `x<y`
/// inside a JATS abstract survives); without any, it is plain text: entities decoded once, nothing stripped.
pub(super) fn markup_text(raw: &str) -> String {
    if !raw.contains(['<', '&']) {
        return collapse_ws(raw);
    }
    let Some(tag) = TAG.as_ref() else {
        return clean_text(raw);
    };
    let mut escaped = String::with_capacity(raw.len() + 8);
    let mut has_tags = false;
    let mut rest = raw;
    while let Some(i) = rest.find('<') {
        escaped.push_str(&rest[..i]);
        let at = &rest[i..];
        if let Some(m) = tag.find(at) {
            has_tags = true;
            escaped.push_str(m.as_str());
            rest = &at[m.end()..];
        } else {
            escaped.push_str("&lt;");
            rest = &at[1..];
        }
    }
    escaped.push_str(rest);
    if has_tags || raw.contains('&') {
        // No tags but entities: the HTML converter decodes every named entity (`&eacute;`); literal `<` were escaped.
        clean_text(&escaped)
    } else {
        collapse_ws(&decode_entities(raw))
    }
}

// ------------------------------------------------------------------------------------------------------------------
// Lenient JSON

/// The records of a result list, each read on its own: a record that does not fit `T` is skipped (logged at debug),
/// so one odd record cannot fail a whole page. A missing or `null` list is empty; a list that is not an array is a
/// parse error (the response has another shape).
#[allow(dead_code)] // TODO(prototype): wire the lenient readers into the opt-in parsers.
fn records<T: DeserializeOwned>(source: &str, list: Option<Value>) -> Result<Vec<T>, SourceError> {
    match list {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items
            .into_iter()
            .filter_map(|item| match serde_json::from_value(item) {
                Ok(record) => Some(record),
                Err(e) => {
                    tracing::debug!(source, error = %e, "a scholarly record of an unexpected shape was skipped");
                    None
                }
            })
            .collect()),
        Some(_) => Err(SourceError::Parse(format!(
            "{source}: the result list is not an array"
        ))),
    }
}

/// A list read leniently (`#[serde(default, deserialize_with = "lenient_vec")]`): `null` is empty, an element that
/// does not fit `T` is dropped, and a lone value is a one-element list. serde's `default` alone covers only a missing
/// field, so an explicit `null` would fail the record.
#[allow(dead_code)] // TODO(prototype): wire the lenient readers into the opt-in parsers.
pub(super) fn lenient_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    Ok(match Value::deserialize(d)? {
        Value::Null => Vec::new(),
        Value::Array(items) => items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect(),
        one => serde_json::from_value(one).ok().into_iter().collect(),
    })
}

/// A count read leniently (`#[serde(default, deserialize_with = "lenient_count")]`): a non-negative integer
/// (saturated at `u32::MAX`) or a string of one; anything else (`null`, `-1`, `"n/a"`) is unknown.
#[allow(dead_code)] // TODO(prototype): wire the lenient readers into the opt-in parsers.
pub(super) fn lenient_count<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    let saturate = |c: u64| u32::try_from(c).unwrap_or(u32::MAX);
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n.as_u64().map(saturate),
        Value::String(s) => s.trim().parse::<u64>().ok().map(saturate),
        _ => None,
    })
}

// ------------------------------------------------------------------------------------------------------------------
// Shared helpers

/// `https://doi.org/<doi>`.
fn doi_url(doi: &str) -> String {
    format!("https://doi.org/{doi}")
}

/// `s` trimmed when it is an absolute http(s) URL (anything else, e.g. `javascript:`, is dropped); `http://` links of
/// hosts known to serve https are upgraded.
fn web_url(s: &str) -> Option<String> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://"))
        || s.contains(char::is_whitespace)
    {
        return None;
    }
    for host in [
        "arxiv.org/",
        "export.arxiv.org/",
        "europepmc.org/",
        "doaj.org/",
        "core.ac.uk/",
    ] {
        if let Some(rest) = lower.strip_prefix("http://")
            && rest.starts_with(host)
        {
            return Some(format!("https://{}", &s["http://".len()..]));
        }
    }
    Some(s.to_owned())
}

/// A year from a JSON number or string (`2011`, `"2011"`, `"2011-05"`), within a sane range.
fn year_of(v: &Value) -> Option<i32> {
    match v {
        Value::Number(n) => n
            .as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .filter(|y| (1000..=2200).contains(y)),
        Value::String(s) => year_from_str(s),
        _ => None,
    }
}

/// The year at the start of a date string (`"2026-05-12T17:00:00Z"` -> 2026).
fn year_from_str(s: &str) -> Option<i32> {
    let y = s.trim().get(..4)?.parse::<i32>().ok()?;
    (1000..=2200).contains(&y).then_some(y)
}

/// A JSON scalar as a string id (`12`, `"W12"`).
fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        _ => None,
    }
}

/// A cleaned ([`markup_text`]), non-empty string.
fn text(s: Option<&str>) -> Option<String> {
    s.map(markup_text).filter(|t| !t.is_empty())
}

/// An abstract's snippet ([`markup_text`], cut to 300 characters): a leading "Abstract" heading (JATS
/// `<jats:title>Abstract</jats:title>`) dropped.
fn abstract_snippet(raw: Option<&str>) -> Option<String> {
    let mut raw = raw?.to_owned();
    // JATS block elements are unknown to the HTML converter, which would run their texts together.
    for end in ["</jats:title>", "</jats:p>", "</jats:sec>"] {
        raw = raw.replace(end, &format!("{end} "));
    }
    let cleaned = markup_text(&raw);
    let rest = [
        "Abstract:",
        "Abstract.",
        "ABSTRACT:",
        "Abstract",
        "ABSTRACT",
    ]
    .iter()
    .find_map(|p| {
        cleaned
            .strip_prefix(p)
            .filter(|r| r.is_empty() || r.starts_with(' '))
    })
    .unwrap_or(&cleaned)
    .trim();
    // Already plain text: cut only (a second cleaning pass would read a decoded `<` as markup).
    (!rest.is_empty()).then(|| cut_snippet(rest, SNIPPET_CHARS))
}

/// Author names cleaned and de-duplicated (order kept).
fn names<'a>(raw: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in raw {
        let n = markup_text(n);
        if !n.is_empty() && !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn rank_of(len: usize) -> u32 {
    u32::try_from(len + 1).unwrap_or(u32::MAX)
}

fn one_hit(source: SourceId, native_id: String, rank: u32) -> Vec<SourceHit> {
    vec![SourceHit {
        source,
        native_id,
        rank,
        query: String::new(),
    }]
}

// ------------------------------------------------------------------------------------------------------------------
// Crossref

#[derive(Deserialize)]
struct CrossrefEnvelope {
    #[serde(default, rename = "message-type")]
    message_type: Option<String>,
    #[serde(default)]
    message: Option<Value>,
}

#[derive(Deserialize)]
struct CrossrefWork {
    #[serde(default, rename = "DOI")]
    doi: Option<String>,
    #[serde(default)]
    title: Vec<String>,
    #[serde(default)]
    subtitle: Vec<String>,
    #[serde(default)]
    author: Vec<CrossrefAuthor>,
    #[serde(default)]
    issued: Option<Value>,
    #[serde(default, rename = "abstract")]
    abstract_text: Option<String>,
    #[serde(default, rename = "URL")]
    url: Option<String>,
    #[serde(default, rename = "container-title")]
    container_title: Vec<String>,
    #[serde(default, rename = "is-referenced-by-count")]
    cited_by: Option<u32>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    license: Vec<CrossrefLicense>,
}

#[derive(Deserialize)]
struct CrossrefAuthor {
    #[serde(default)]
    given: Option<String>,
    #[serde(default)]
    family: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct CrossrefLicense {
    #[serde(default, rename = "URL")]
    url: Option<String>,
}

/// Parses a Crossref `/works?query.bibliographic=..` response (JATS abstracts stripped). A single-DOI lookup
/// (`/works/<doi>`, `"message-type": "work"`) is accepted too and yields one resource.
///
/// Works carrying a Creative Commons license get the DOI link as `oa_url`.
pub fn crossref(json: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let env: CrossrefEnvelope =
        serde_json::from_slice(json).map_err(|e| json_error("Crossref", &e))?;
    let works: Vec<CrossrefWork> = match env.message {
        Some(Value::Object(mut msg)) => match msg.remove("items") {
            Some(items) => serde_json::from_value(items).map_err(|e| json_error("Crossref", &e))?,
            None if env.message_type.as_deref() == Some("work") || msg.contains_key("DOI") => {
                vec![
                    serde_json::from_value(Value::Object(msg))
                        .map_err(|e| json_error("Crossref", &e))?,
                ]
            }
            None => Vec::new(),
        },
        Some(Value::Null) | None => Vec::new(),
        Some(_) => {
            return Err(SourceError::Parse(
                "Crossref: the message is not an object".into(),
            ));
        }
    };
    let mut out: Vec<Resource> = Vec::with_capacity(works.len());
    for w in works {
        let Some(mut title) = text(w.title.first().map(String::as_str)) else {
            continue;
        };
        if let Some(sub) = text(w.subtitle.first().map(String::as_str)) {
            title = format!("{title}: {sub}");
        }
        let doi = w.doi.as_deref().and_then(normalize_doi);
        let url = doi
            .as_deref()
            .map(doi_url)
            .or_else(|| w.url.as_deref().and_then(web_url));
        let Some(url) = url else { continue };
        if doi.is_some() && out.iter().any(|r| r.doi == doi) {
            continue;
        }
        let raw_authors: Vec<String> = w
            .author
            .iter()
            .filter_map(
                |a| match (a.given.as_deref(), a.family.as_deref(), a.name.as_deref()) {
                    (_, _, Some(n)) if !n.trim().is_empty() => Some(n.to_owned()),
                    (Some(g), Some(f), _) => Some(format!("{g} {f}")),
                    (None, Some(f), _) => Some(f.to_owned()),
                    _ => None,
                },
            )
            .collect();
        let authors = names(raw_authors.iter().map(String::as_str));
        let open = w
            .license
            .iter()
            .filter_map(|l| l.url.as_deref())
            .any(|u| u.to_ascii_lowercase().contains("creativecommons.org"));
        let kind = match w.kind.as_deref().unwrap_or_default() {
            "book" | "monograph" | "edited-book" | "reference-book" => ResourceKind::Book,
            "reference-entry" => ResourceKind::Reference,
            _ => ResourceKind::Paper,
        };
        let rank = rank_of(out.len());
        let native_id = doi.clone().unwrap_or_else(|| url.clone());
        out.push(Resource {
            id: ResourceId::new(),
            kind,
            title,
            authors,
            year: w.issued.as_ref().and_then(crossref_year),
            venue: text(w.container_title.first().map(String::as_str)),
            oa_url: (open && doi.is_some()).then(|| url.clone()),
            doi,
            url,
            snippet: abstract_snippet(w.abstract_text.as_deref()),
            citations: w.cited_by,
            hits: one_hit(SourceId::Crossref, native_id, rank),
        });
    }
    Ok(out)
}

/// `issued: {"date-parts": [[2001, 5, 3]]}` -> 2001 (`[[null]]` -> none).
fn crossref_year(issued: &Value) -> Option<i32> {
    year_of(issued.get("date-parts")?.get(0)?.get(0)?)
}

// ------------------------------------------------------------------------------------------------------------------
// Semantic Scholar

#[derive(Deserialize)]
struct S2Response {
    #[serde(default)]
    data: Vec<S2Paper>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct S2Paper {
    #[serde(default)]
    paper_id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    authors: Vec<S2Author>,
    #[serde(default)]
    year: Option<Value>,
    #[serde(default, rename = "abstract")]
    abstract_text: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    external_ids: Option<serde_json::Map<String, Value>>,
    #[serde(default)]
    citation_count: Option<u32>,
    #[serde(default)]
    open_access_pdf: Option<S2Pdf>,
    #[serde(default)]
    venue: Option<String>,
    #[serde(default)]
    journal: Option<S2Journal>,
    #[serde(default)]
    publication_types: Option<Vec<String>>,
    #[serde(default)]
    tldr: Option<S2Tldr>,
}

#[derive(Deserialize)]
struct S2Author {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct S2Pdf {
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
struct S2Journal {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct S2Tldr {
    #[serde(default)]
    text: Option<String>,
}

/// Parses a Semantic Scholar `/paper/search` (or `/paper/search/bulk`) response.
///
/// The snippet is the abstract, else the TLDR; the open-access PDF becomes `oa_url`.
pub fn semantic_scholar(json: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let resp: S2Response =
        serde_json::from_slice(json).map_err(|e| json_error("Semantic Scholar", &e))?;
    let mut out: Vec<Resource> = Vec::with_capacity(resp.data.len());
    for p in resp.data {
        let Some(title) = text(p.title.as_deref()) else {
            continue;
        };
        let paper_id = p
            .paper_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()));
        let doi = p
            .external_ids
            .as_ref()
            .and_then(|m| m.get("DOI"))
            .and_then(Value::as_str)
            .and_then(normalize_doi);
        let url = doi
            .as_deref()
            .map(doi_url)
            .or_else(|| p.url.as_deref().and_then(web_url))
            .or_else(|| paper_id.map(|id| format!("https://www.semanticscholar.org/paper/{id}")));
        let Some(url) = url else { continue };
        let kind = if p
            .publication_types
            .as_deref()
            .is_some_and(|t| t.iter().any(|t| t == "Book"))
        {
            ResourceKind::Book
        } else {
            ResourceKind::Paper
        };
        let snippet = abstract_snippet(p.abstract_text.as_deref())
            .or_else(|| abstract_snippet(p.tldr.as_ref().and_then(|t| t.text.as_deref())));
        let rank = rank_of(out.len());
        let native_id = paper_id.map_or_else(|| url.clone(), str::to_owned);
        out.push(Resource {
            id: ResourceId::new(),
            kind,
            title,
            authors: names(p.authors.iter().filter_map(|a| a.name.as_deref())),
            year: p.year.as_ref().and_then(year_of),
            venue: text(p.venue.as_deref())
                .or_else(|| text(p.journal.as_ref().and_then(|j| j.name.as_deref()))),
            doi,
            url,
            oa_url: p
                .open_access_pdf
                .as_ref()
                .and_then(|o| o.url.as_deref())
                .and_then(web_url),
            snippet,
            citations: p.citation_count,
            hits: one_hit(SourceId::SemanticScholar, native_id, rank),
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------
// CORE

#[derive(Deserialize)]
struct CoreResponse {
    #[serde(default)]
    results: Vec<CoreWork>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoreWork {
    #[serde(default)]
    id: Option<Value>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    authors: Vec<CoreAuthor>,
    #[serde(default)]
    year_published: Option<Value>,
    #[serde(default, rename = "abstract")]
    abstract_text: Option<String>,
    #[serde(default)]
    doi: Option<String>,
    #[serde(default)]
    download_url: Option<String>,
    #[serde(default)]
    links: Vec<CoreLink>,
    #[serde(default)]
    citation_count: Option<u32>,
    #[serde(default)]
    publisher: Option<String>,
    #[serde(default)]
    journals: Vec<CoreJournal>,
}

#[derive(Deserialize)]
struct CoreAuthor {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct CoreLink {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
struct CoreJournal {
    #[serde(default)]
    title: Option<String>,
}

/// Parses a CORE v3 `/search/works/` response.
///
/// The repository's PDF (`downloadUrl`) becomes `oa_url`; CORE's citation counts are usually an unfilled 0, so 0 is
/// read as unknown.
pub fn core(json: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let resp: CoreResponse = serde_json::from_slice(json).map_err(|e| json_error("CORE", &e))?;
    let mut out: Vec<Resource> = Vec::with_capacity(resp.results.len());
    for w in resp.results {
        let Some(title) = text(w.title.as_deref()) else {
            continue;
        };
        let core_id = w.id.as_ref().and_then(id_of);
        let doi = w.doi.as_deref().and_then(normalize_doi);
        let link = |kind: &str| {
            w.links
                .iter()
                .filter(|l| l.kind.as_deref() == Some(kind))
                .find_map(|l| l.url.as_deref().and_then(web_url))
        };
        let url = doi
            .as_deref()
            .map(doi_url)
            .or_else(|| link("display"))
            .or_else(|| {
                core_id
                    .as_deref()
                    .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
                    .map(|id| format!("https://core.ac.uk/works/{id}"))
            });
        let Some(url) = url else { continue };
        let oa_url = w
            .download_url
            .as_deref()
            .and_then(web_url)
            .or_else(|| link("download"));
        let rank = rank_of(out.len());
        let native_id = core_id.unwrap_or_else(|| url.clone());
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Paper,
            title,
            authors: names(w.authors.iter().filter_map(|a| a.name.as_deref())),
            year: w.year_published.as_ref().and_then(year_of),
            venue: text(w.journals.first().and_then(|j| j.title.as_deref()))
                .or_else(|| text(w.publisher.as_deref())),
            doi,
            url,
            oa_url,
            snippet: abstract_snippet(w.abstract_text.as_deref()),
            citations: w.citation_count.filter(|&c| c > 0),
            hits: one_hit(SourceId::Core, native_id, rank),
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------
// DOAJ

#[derive(Deserialize)]
struct DoajResponse {
    #[serde(default)]
    results: Vec<DoajArticle>,
}

#[derive(Deserialize)]
struct DoajArticle {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    bibjson: Option<DoajBib>,
}

#[derive(Deserialize)]
struct DoajBib {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    author: Vec<DoajAuthor>,
    #[serde(default)]
    year: Option<Value>,
    #[serde(default, rename = "abstract")]
    abstract_text: Option<String>,
    #[serde(default)]
    identifier: Vec<DoajIdentifier>,
    #[serde(default)]
    link: Vec<DoajLink>,
    #[serde(default)]
    journal: Option<DoajJournal>,
}

#[derive(Deserialize)]
struct DoajAuthor {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct DoajIdentifier {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    id: Option<String>,
}

#[derive(Deserialize)]
struct DoajLink {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

#[derive(Deserialize)]
struct DoajJournal {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    publisher: Option<String>,
}

/// Parses a DOAJ `/search/articles/..` response. Every DOAJ article is open access: its full-text link (else the DOI
/// link) becomes `oa_url`.
pub fn doaj(json: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let resp: DoajResponse = serde_json::from_slice(json).map_err(|e| json_error("DOAJ", &e))?;
    let mut out: Vec<Resource> = Vec::with_capacity(resp.results.len());
    for a in resp.results {
        let Some(bib) = a.bibjson else { continue };
        let Some(title) = text(bib.title.as_deref()) else {
            continue;
        };
        let doi = bib
            .identifier
            .iter()
            .filter(|i| {
                i.kind
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case("doi"))
            })
            .find_map(|i| i.id.as_deref().and_then(normalize_doi));
        let fulltext = bib
            .link
            .iter()
            .filter(|l| {
                l.kind
                    .as_deref()
                    .is_some_and(|k| k.eq_ignore_ascii_case("fulltext"))
            })
            .find_map(|l| l.url.as_deref().and_then(web_url));
        let doaj_id =
            a.id.as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()));
        let url = doi
            .as_deref()
            .map(doi_url)
            .or_else(|| fulltext.clone())
            .or_else(|| doaj_id.map(|id| format!("https://doaj.org/article/{id}")));
        let Some(url) = url else { continue };
        let oa_url = fulltext.or_else(|| doi.as_deref().map(doi_url));
        let rank = rank_of(out.len());
        let native_id = doaj_id.map_or_else(|| url.clone(), str::to_owned);
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Paper,
            title,
            authors: names(bib.author.iter().filter_map(|a| a.name.as_deref())),
            year: bib.year.as_ref().and_then(year_of),
            venue: bib
                .journal
                .as_ref()
                .and_then(|j| text(j.title.as_deref()).or_else(|| text(j.publisher.as_deref()))),
            doi,
            url,
            oa_url,
            snippet: abstract_snippet(bib.abstract_text.as_deref()),
            citations: None,
            hits: one_hit(SourceId::Doaj, native_id, rank),
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------
// arXiv (Atom XML)

/// Parses an arXiv API Atom XML feed.
///
/// The feed must be well-formed (a truncated body is a [`SourceError::Parse`]); arXiv's error feed (an entry whose id
/// is `.../api/errors#..`) is reported as a parse error carrying arXiv's message. Every arXiv paper is open access:
/// the PDF link (else the abstract page) becomes `oa_url`.
pub fn arxiv(atom: &str) -> Result<Vec<Resource>, SourceError> {
    let root = xml::parse(atom).map_err(|e| SourceError::Parse(format!("arXiv: {e}")))?;
    if root.local() != "feed" {
        return Err(SourceError::Parse(format!(
            "arXiv: expected an Atom feed, got <{}>",
            root.name
        )));
    }
    let mut out: Vec<Resource> = Vec::new();
    for entry in root.children_named("entry") {
        let id = entry.child_text("id").unwrap_or_default();
        if id.contains("/api/errors") {
            let msg = entry
                .child_text("summary")
                .or_else(|| entry.child_text("title"))
                .unwrap_or_else(|| "unknown error".to_owned());
            return Err(SourceError::Parse(format!("arXiv: {msg}")));
        }
        let Some(abs) = web_url(&id).filter(|u| u.contains("/abs/")) else {
            continue;
        };
        let Some(title) = entry.child_text("title").filter(|t| !t.is_empty()) else {
            continue;
        };
        let native_id = arxiv_id(&abs);
        let pdf = entry
            .children_named("link")
            .filter(|l| l.attr("title") == Some("pdf") || l.attr("type") == Some("application/pdf"))
            .find_map(|l| l.attr("href").and_then(web_url));
        let year = entry
            .child_text("published")
            .as_deref()
            .and_then(year_from_str);
        let authors = entry
            .children_named("author")
            .filter_map(|a| a.child_text("name"))
            .collect::<Vec<_>>();
        let rank = rank_of(out.len());
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Paper,
            title,
            authors: names(authors.iter().map(String::as_str)),
            year,
            venue: entry
                .child_text("journal_ref")
                .filter(|j| !j.is_empty())
                .or_else(|| Some("arXiv".to_owned())),
            doi: entry.child_text("doi").as_deref().and_then(normalize_doi),
            oa_url: Some(pdf.unwrap_or_else(|| abs.clone())),
            url: abs,
            snippet: entry.child_text("summary").as_deref().and_then(|t| abstract_snippet(Some(t))),
            citations: None,
            hits: one_hit(SourceId::Arxiv, native_id, rank),
        });
    }
    Ok(out)
}

/// `https://arxiv.org/abs/2605.11483v1` -> `2605.11483` (old-style `abs/math/0211159v2` -> `math/0211159`).
fn arxiv_id(abs_url: &str) -> String {
    let id = abs_url
        .split_once("/abs/")
        .map_or(abs_url, |(_, id)| id)
        .trim_end_matches('/');
    match id.rfind('v') {
        Some(i) if i > 0 && id[i + 1..].bytes().all(|b| b.is_ascii_digit()) && i + 1 < id.len() => {
            id[..i].to_owned()
        }
        _ => id.to_owned(),
    }
}

/// A minimal, strict XML reader for Atom feeds: elements, attributes, text, entities, CDATA; comments, processing
/// instructions and doctypes skipped. Mismatched or unclosed tags are errors (no recovery), so a truncated feed is
/// never mistaken for a short one. No external entities are ever resolved.
mod xml {
    use super::decode_entities;

    /// Nesting deeper than this is refused (Atom needs 3 or 4 levels).
    const MAX_DEPTH: usize = 64;

    #[derive(Debug, Default)]
    pub(super) struct Node {
        /// The qualified name as written (`arxiv:doi`).
        pub name: String,
        pub attrs: Vec<(String, String)>,
        pub children: Vec<Node>,
        /// The element's own text (entities decoded), concatenated.
        pub text: String,
    }

    impl Node {
        /// The name without its namespace prefix.
        pub fn local(&self) -> &str {
            self.name.rsplit(':').next().unwrap_or(&self.name)
        }

        pub fn children_named<'a>(&'a self, local: &'a str) -> impl Iterator<Item = &'a Node> {
            self.children.iter().filter(move |c| c.local() == local)
        }

        /// The whitespace-collapsed text of the first child named `local`.
        pub fn child_text(&self, local: &str) -> Option<String> {
            self.children_named(local)
                .next()
                .map(|c| super::collapse_ws(&c.text))
        }

        pub fn attr(&self, name: &str) -> Option<&str> {
            self.attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        }
    }

    pub(super) fn parse(src: &str) -> Result<Node, String> {
        let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
        let mut stack: Vec<Node> = Vec::new();
        let mut root: Option<Node> = None;
        let mut rest = src;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("<?") {
                rest = skip_past(after, "?>")?;
            } else if let Some(after) = rest.strip_prefix("<!--") {
                rest = skip_past(after, "-->")?;
            } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
                let end = after.find("]]>").ok_or("unterminated CDATA section")?;
                match stack.last_mut() {
                    Some(top) => top.text.push_str(&after[..end]),
                    None => return Err("text outside the root element".into()),
                }
                rest = &after[end + 3..];
            } else if let Some(after) = rest.strip_prefix("<!") {
                rest = skip_past(after, ">")?;
            } else if let Some(after) = rest.strip_prefix("</") {
                let end = after.find('>').ok_or("unterminated end tag")?;
                let name = after[..end].trim();
                let node = stack.pop().ok_or_else(|| format!("unexpected </{name}>"))?;
                if node.name != name {
                    return Err(format!("</{name}> closes <{}>", node.name));
                }
                attach(&mut stack, &mut root, node)?;
                rest = &after[end + 1..];
            } else if let Some(after) = rest.strip_prefix('<') {
                let (node, self_closing, tail) = start_tag(after)?;
                if self_closing {
                    attach(&mut stack, &mut root, node)?;
                } else {
                    if stack.len() >= MAX_DEPTH {
                        return Err("the document is nested too deeply".into());
                    }
                    stack.push(node);
                }
                rest = tail;
            } else {
                let end = rest.find('<').unwrap_or(rest.len());
                let raw = &rest[..end];
                match stack.last_mut() {
                    Some(top) => top.text.push_str(&decode_entities(raw)),
                    None if raw.trim().is_empty() => {}
                    None => return Err("text outside the root element".into()),
                }
                rest = &rest[end..];
            }
        }
        if let Some(open) = stack.last() {
            return Err(format!("the document ends inside <{}>", open.name));
        }
        root.ok_or_else(|| "the document has no root element".into())
    }

    fn skip_past<'s>(s: &'s str, end: &str) -> Result<&'s str, String> {
        s.find(end)
            .map(|i| &s[i + end.len()..])
            .ok_or_else(|| format!("missing `{end}`"))
    }

    fn attach(stack: &mut [Node], root: &mut Option<Node>, node: Node) -> Result<(), String> {
        match stack.last_mut() {
            Some(parent) => parent.children.push(node),
            None if root.is_none() => *root = Some(node),
            None => return Err(format!("a second root element <{}>", node.name)),
        }
        Ok(())
    }

    fn is_name_char(c: char) -> bool {
        c.is_alphanumeric() || matches!(c, ':' | '_' | '-' | '.')
    }

    /// Parses `name attr="v" ...>` (after the `<`): the node, whether it was `/>`, and the rest after `>`.
    fn start_tag(s: &str) -> Result<(Node, bool, &str), String> {
        let name_end = s.find(|c: char| !is_name_char(c)).unwrap_or(s.len());
        let name = &s[..name_end];
        if name.is_empty() {
            return Err("a tag without a name".into());
        }
        let mut node = Node {
            name: name.to_owned(),
            ..Node::default()
        };
        let mut rest = &s[name_end..];
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("/>") {
                return Ok((node, true, after));
            }
            if let Some(after) = rest.strip_prefix('>') {
                return Ok((node, false, after));
            }
            let key_end = rest.find(|c: char| !is_name_char(c)).unwrap_or(rest.len());
            if key_end == 0 {
                return Err(format!("a malformed <{}> tag", node.name));
            }
            let key = &rest[..key_end];
            rest = rest[key_end..].trim_start();
            rest = rest
                .strip_prefix('=')
                .ok_or_else(|| format!("attribute {key} has no value"))?
                .trim_start();
            let quote = rest
                .chars()
                .next()
                .filter(|q| matches!(q, '"' | '\''))
                .ok_or_else(|| format!("attribute {key} is not quoted"))?;
            let body = &rest[1..];
            let end = body
                .find(quote)
                .ok_or_else(|| format!("attribute {key} is not closed"))?;
            node.attrs
                .push((key.to_owned(), decode_entities(&body[..end])));
            rest = &body[end + 1..];
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------
// Europe PMC

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpmcResponse {
    #[serde(default)]
    result_list: Option<EpmcResultList>,
}

#[derive(Deserialize)]
struct EpmcResultList {
    #[serde(default)]
    result: Vec<EpmcResult>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpmcResult {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    pmid: Option<String>,
    #[serde(default)]
    pmcid: Option<String>,
    #[serde(default)]
    doi: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    author_string: Option<String>,
    #[serde(default)]
    author_list: Option<EpmcAuthorList>,
    #[serde(default)]
    journal_info: Option<EpmcJournalInfo>,
    #[serde(default)]
    journal_title: Option<String>,
    #[serde(default)]
    pub_year: Option<Value>,
    #[serde(default)]
    abstract_text: Option<String>,
    #[serde(default)]
    is_open_access: Option<String>,
    #[serde(default)]
    cited_by_count: Option<u32>,
    #[serde(default)]
    full_text_url_list: Option<EpmcFullTextList>,
}

#[derive(Deserialize)]
struct EpmcAuthorList {
    #[serde(default)]
    author: Vec<EpmcAuthor>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpmcAuthor {
    #[serde(default)]
    full_name: Option<String>,
    #[serde(default)]
    collective_name: Option<String>,
}

#[derive(Deserialize)]
struct EpmcJournalInfo {
    #[serde(default)]
    journal: Option<EpmcJournal>,
}

#[derive(Deserialize)]
struct EpmcJournal {
    #[serde(default)]
    title: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpmcFullTextList {
    #[serde(default)]
    full_text_url: Vec<EpmcFullText>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EpmcFullText {
    #[serde(default)]
    availability_code: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

/// Parses a Europe PMC `/search?format=json` response (`resultType=core` or `lite`).
///
/// Open-access articles (`isOpenAccess: "Y"`) get their free full text (else their PMC page) as `oa_url`.
pub fn europepmc(json: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let resp: EpmcResponse =
        serde_json::from_slice(json).map_err(|e| json_error("Europe PMC", &e))?;
    let results = resp.result_list.map(|l| l.result).unwrap_or_default();
    let mut out: Vec<Resource> = Vec::with_capacity(results.len());
    for r in results {
        let Some(title) = text(r.title.as_deref())
            .map(|t| t.trim_end_matches('.').trim_end().to_owned())
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let safe = |s: Option<&str>| {
            s.map(str::trim)
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
                .map(str::to_owned)
        };
        let pmid = safe(r.pmid.as_deref());
        let pmcid = safe(r.pmcid.as_deref());
        let source = safe(r.source.as_deref());
        let id = safe(r.id.as_deref());
        let doi = r.doi.as_deref().and_then(normalize_doi);
        let url = doi
            .as_deref()
            .map(doi_url)
            .or_else(|| {
                pmid.as_ref()
                    .map(|p| format!("https://europepmc.org/article/MED/{p}"))
            })
            .or_else(|| match (&source, &id) {
                (Some(s), Some(i)) => Some(format!("https://europepmc.org/article/{s}/{i}")),
                _ => None,
            });
        let Some(url) = url else { continue };
        let open = r.is_open_access.as_deref() == Some("Y");
        let oa_url = if open {
            r.full_text_url_list
                .as_ref()
                .and_then(|l| {
                    l.full_text_url
                        .iter()
                        .filter(|f| f.availability_code.as_deref() == Some("OA"))
                        .find_map(|f| f.url.as_deref().and_then(web_url))
                })
                .or_else(|| {
                    pmcid
                        .as_ref()
                        .map(|p| format!("https://europepmc.org/article/PMC/{p}"))
                })
        } else {
            None
        };
        let listed: Vec<&str> = r
            .author_list
            .as_ref()
            .map(|l| {
                l.author
                    .iter()
                    .filter_map(|a| a.full_name.as_deref().or(a.collective_name.as_deref()))
                    .collect()
            })
            .unwrap_or_default();
        let authors = if listed.is_empty() {
            names(
                r.author_string
                    .as_deref()
                    .unwrap_or_default()
                    .split(", ")
                    .map(|n| n.trim().trim_end_matches('.')),
            )
        } else {
            names(listed)
        };
        let rank = rank_of(out.len());
        let native_id = match (&source, &id) {
            (Some(s), Some(i)) => format!("{s}:{i}"),
            _ => url.clone(),
        };
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Paper,
            title,
            authors,
            year: r.pub_year.as_ref().and_then(year_of),
            venue: text(
                r.journal_info
                    .as_ref()
                    .and_then(|j| j.journal.as_ref())
                    .and_then(|j| j.title.as_deref()),
            )
            .or_else(|| text(r.journal_title.as_deref())),
            doi,
            url,
            oa_url,
            snippet: abstract_snippet(r.abstract_text.as_deref()),
            citations: r.cited_by_count,
            hits: one_hit(SourceId::EuropePmc, native_id, rank),
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::SNIPPET_CHARS;

    fn fixture(rel: &str) -> Vec<u8> {
        cb_testkit::fixture(rel)
    }

    fn assert_snippets_bounded(hits: &[Resource]) {
        for r in hits {
            if let Some(s) = &r.snippet {
                assert!(s.chars().count() <= SNIPPET_CHARS, "{s}");
                assert!(!s.contains('<'), "{s}");
            }
            assert!(r.url.starts_with("https://") || r.url.starts_with("http://"));
            assert_eq!(r.hits.len(), 1);
            assert!(r.hits[0].query.is_empty());
        }
        for (i, r) in hits.iter().enumerate() {
            assert_eq!(r.hits[0].rank, u32::try_from(i + 1).unwrap());
        }
    }

    #[test]
    fn urls_and_years() {
        assert_eq!(web_url("javascript:alert(1)"), None);
        assert_eq!(
            web_url(" http://arxiv.org/abs/1 "),
            Some("https://arxiv.org/abs/1".into())
        );
        assert_eq!(
            web_url("http://example.org/x"),
            Some("http://example.org/x".into())
        );
        assert_eq!(web_url("https://a b"), None);
        assert_eq!(year_of(&Value::from("2011")), Some(2011));
        assert_eq!(year_of(&Value::from("2026-05-12T17:00:00Z")), Some(2026));
        assert_eq!(year_of(&Value::from(2001)), Some(2001));
        assert_eq!(year_of(&Value::from("n.d.")), None);
        assert_eq!(year_of(&Value::Null), None);
        assert_eq!(year_of(&Value::from(99_999)), None);
    }

    #[test]
    fn crossref_fixture() {
        let hits = crossref(&fixture(
            "scholar/optin/crossref/works_stoicism_virtue.json",
        ))
        .unwrap();
        assert_eq!(hits.len(), 4);
        assert_snippets_bounded(&hits);
        let first = &hits[0];
        assert_eq!(first.title, "6. Virtue");
        assert_eq!(first.doi.as_deref(), Some("10.1515/9781400822447-007"));
        assert_eq!(first.url, "https://doi.org/10.1515/9781400822447-007");
        assert_eq!(first.venue.as_deref(), Some("A New Stoicism"));
        assert_eq!(first.authors, ["Lawrence C. Becker"]);
        assert_eq!(first.year, Some(1998));
        assert_eq!(first.citations, Some(0));
        assert_eq!(first.kind, ResourceKind::Paper);
        assert_eq!(first.oa_url, None);
        assert_eq!(first.hits[0].source, SourceId::Crossref);
        assert_eq!(first.hits[0].native_id, "10.1515/9781400822447-007");
        // A JATS abstract is stripped, "Abstract" heading included; a CC license makes it open access.
        let article = &hits[2];
        let s = article.snippet.as_deref().unwrap();
        assert!(s.starts_with("This synthetic abstract"), "{s}");
        assert_eq!(article.oa_url.as_deref(), Some(article.url.as_str()));
        assert_eq!(article.title, "Stoic Virtue: A Reappraisal");
        assert_eq!(article.year, None, "date-parts [[null]]");
        // A book type, and a work with only an organisation name as author.
        let book = &hits[3];
        assert_eq!(book.kind, ResourceKind::Book);
        assert_eq!(book.authors, ["Stoic Studies Group"]);
    }

    #[test]
    fn crossref_single_work_and_errors() {
        let one = crossref(&fixture("scholar/optin/crossref/work_doi.json")).unwrap();
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].doi.as_deref(), Some("10.1515/9781400822447-007"));
        assert!(
            crossref(&fixture("scholar/optin/crossref/works_empty.json"))
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            crossref(b"{\"message\": {\"items\": [{\"DOI"),
            Err(SourceError::Parse(_))
        ));
        assert!(crossref(b"{}").unwrap().is_empty());
    }

    #[test]
    fn semantic_scholar_fixture() {
        let hits = semantic_scholar(&fixture(
            "scholar/optin/semantic_scholar/paper_search_stoicism_virtue.json",
        ))
        .unwrap();
        assert_eq!(hits.len(), 3);
        assert_snippets_bounded(&hits);
        let first = &hits[0];
        assert_eq!(
            first.title,
            "Economic Sentiments: Adam Smith, Condorcet, and the Enlightenment"
        );
        assert_eq!(first.year, Some(2001));
        assert_eq!(first.citations, Some(398));
        assert_eq!(first.authors, ["Emma Rothschild"]);
        assert_eq!(first.hits[0].source, SourceId::SemanticScholar);
        assert_eq!(first.kind, ResourceKind::Book);
        // No DOI: the Semantic Scholar page is the URL; no abstract: no snippet.
        assert!(
            first
                .url
                .starts_with("https://www.semanticscholar.org/paper/")
        );
        assert_eq!(first.snippet, None);
        let second = &hits[1];
        assert_eq!(second.doi.as_deref(), Some("10.5555/S2.0002"));
        assert_eq!(second.url, "https://doi.org/10.5555/S2.0002");
        assert_eq!(
            second.oa_url.as_deref(),
            Some("https://example.org/oa/virtue.pdf")
        );
        assert_eq!(second.venue.as_deref(), Some("Synthetic Philosophy Review"));
        assert_eq!(second.authors, ["A. Example", "B. Example"]);
        // The TLDR stands in for a missing abstract.
        assert!(
            hits[2]
                .snippet
                .as_deref()
                .unwrap()
                .starts_with("A synthetic TLDR")
        );
        assert!(
            semantic_scholar(b"{\"total\": 0, \"offset\": 0}")
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            semantic_scholar(b"{\"data\": [{"),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn core_fixture() {
        let hits = core(&fixture(
            "scholar/optin/core/search_works_stoicism_virtue.json",
        ))
        .unwrap();
        assert_eq!(hits.len(), 2);
        assert_snippets_bounded(&hits);
        let first = &hits[0];
        assert_eq!(first.title, "Virtue ethics and social psychology");
        assert_eq!(first.authors, ["Lunt, P."]);
        assert_eq!(first.year, Some(2005));
        assert_eq!(
            first.oa_url.as_deref(),
            Some("https://core.ac.uk/download/334119.pdf")
        );
        assert_eq!(first.url, "https://core.ac.uk/works/334119");
        assert_eq!(
            first.venue.as_deref(),
            Some("Brunel University Research Archive")
        );
        assert_eq!(first.citations, None, "CORE's 0 means unknown");
        assert_eq!(first.hits[0].native_id, "334119");
        assert_eq!(first.hits[0].source, SourceId::Core);
        let second = &hits[1];
        assert_eq!(second.doi.as_deref(), Some("10.5555/core.0002"));
        assert_eq!(second.url, "https://doi.org/10.5555/core.0002");
        assert_eq!(second.citations, Some(3));
        assert!(
            core(b"{\"totalHits\": 0, \"results\": []}")
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            core(b"{\"results\": [{\"id\": 1"),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn doaj_fixture() {
        let hits = doaj(&fixture(
            "scholar/optin/doaj/search_articles_stoicism_virtue.json",
        ))
        .unwrap();
        assert_eq!(hits.len(), 2);
        assert_snippets_bounded(&hits);
        let first = &hits[0];
        assert_eq!(
            first.title,
            "Sénèque, le stoïcisme et la monarchie absolue dans le De clementia"
        );
        assert_eq!(first.authors, ["G. Salamon"]);
        assert_eq!(first.year, Some(2011));
        assert_eq!(first.doi.as_deref(), Some("10.4000/aitia.161"));
        assert_eq!(first.url, "https://doi.org/10.4000/aitia.161");
        assert_eq!(
            first.oa_url.as_deref(),
            Some("https://journals.openedition.org/aitia/161")
        );
        assert_eq!(first.venue.as_deref(), Some("Aitia"));
        assert_eq!(first.hits[0].source, SourceId::Doaj);
        // No DOI and no full-text link: the DOAJ record is the URL and the DOI-less article has no oa_url.
        let second = &hits[1];
        assert_eq!(second.doi, None);
        assert!(second.url.starts_with("https://doaj.org/article/"));
        assert_eq!(second.oa_url, None);
        assert!(doaj(b"{\"total\": 0, \"results\": []}").unwrap().is_empty());
        assert!(matches!(
            doaj(b"{\"results\": [{"),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn arxiv_fixture() {
        let atom =
            String::from_utf8(fixture("scholar/optin/arxiv/query_stoicism_virtue.xml")).unwrap();
        let hits = arxiv(&atom).unwrap();
        assert_eq!(hits.len(), 2);
        assert_snippets_bounded(&hits);
        let first = &hits[0];
        assert_eq!(
            first.title,
            "StoicLLM: Preference Optimization for Philosophical Alignment in Small Language Models"
        );
        assert_eq!(first.url, "https://arxiv.org/abs/2605.11483v1");
        assert_eq!(
            first.oa_url.as_deref(),
            Some("https://arxiv.org/pdf/2605.11483v1")
        );
        assert_eq!(first.year, Some(2026));
        assert_eq!(first.authors, ["A. Researcher", "B. Researcher"]);
        assert_eq!(first.venue.as_deref(), Some("arXiv"));
        assert_eq!(first.hits[0].native_id, "2605.11483");
        assert_eq!(first.hits[0].source, SourceId::Arxiv);
        let s = first.snippet.as_deref().unwrap();
        assert!(s.starts_with("A synthetic abstract & summary"), "{s}");
        let second = &hits[1];
        assert_eq!(second.doi.as_deref(), Some("10.5555/arxiv.0002"));
        assert_eq!(
            second.venue.as_deref(),
            Some("J. Synthetic Ethics 1 (2020) 1-10")
        );
        assert_eq!(second.hits[0].native_id, "math/0211159");
        assert!(
            arxiv(&String::from_utf8(fixture("scholar/optin/arxiv/query_empty.xml")).unwrap())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn arxiv_malformed_and_error_feeds() {
        // FakeScholar's Malformed body: truncated Atom.
        let truncated = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><feed xmlns=\"http://www.w3.org/2005/Atom\"><entry><title>Trunc";
        assert!(matches!(arxiv(truncated), Err(SourceError::Parse(_))));
        assert!(matches!(arxiv(""), Err(SourceError::Parse(_))));
        assert!(matches!(
            arxiv("<feed><entry></feed>"),
            Err(SourceError::Parse(_))
        ));
        assert!(matches!(
            arxiv("<html><body>Oops</body></html>"),
            Err(SourceError::Parse(_))
        ));
        assert!(matches!(
            arxiv("<feed></feed><feed></feed>"),
            Err(SourceError::Parse(_))
        ));
        assert!(matches!(
            arxiv("<feed a=b></feed>"),
            Err(SourceError::Parse(_))
        ));
        let error_feed = String::from_utf8(fixture("scholar/optin/arxiv/query_error.xml")).unwrap();
        match arxiv(&error_feed) {
            Err(SourceError::Parse(msg)) => assert!(msg.contains("malformed"), "{msg}"),
            other => panic!("{other:?}"),
        }
        let deep = format!("{}{}", "<a>".repeat(100), "</a>".repeat(100));
        assert!(matches!(arxiv(&deep), Err(SourceError::Parse(_))));
    }

    #[test]
    fn xml_reader() {
        let root = xml::parse(
            "\u{FEFF}<?xml version=\"1.0\"?><!-- c --><!DOCTYPE x><r a='1 &amp; 2'><b>x &lt; y<![CDATA[ <raw> ]]></b><c/></r>",
        )
        .unwrap();
        assert_eq!(root.name, "r");
        assert_eq!(root.attr("a"), Some("1 & 2"));
        assert_eq!(root.children.len(), 2);
        assert_eq!(root.children[0].text, "x < y <raw> ");
        assert_eq!(root.child_text("c").as_deref(), Some(""));
        assert!(xml::parse("text<r/>").is_err());
        assert!(xml::parse("<r>").is_err());
        assert!(xml::parse("<r></s>").is_err());
        assert!(xml::parse("</r>").is_err());
        assert!(xml::parse("<r><![CDATA[x</r>").is_err());
        assert!(xml::parse("<>").is_err());
    }

    #[test]
    fn arxiv_ids() {
        assert_eq!(
            arxiv_id("https://arxiv.org/abs/2605.11483v12"),
            "2605.11483"
        );
        assert_eq!(arxiv_id("https://arxiv.org/abs/2605.11483"), "2605.11483");
        assert_eq!(
            arxiv_id("https://arxiv.org/abs/math/0211159v2"),
            "math/0211159"
        );
        assert_eq!(
            arxiv_id("https://arxiv.org/abs/solv-int/9901001"),
            "solv-int/9901001"
        );
    }

    #[test]
    fn europepmc_fixture() {
        let hits = europepmc(&fixture(
            "scholar/optin/europepmc/search_stoicism_virtue.json",
        ))
        .unwrap();
        assert_eq!(hits.len(), 3);
        assert_snippets_bounded(&hits);
        let first = &hits[0];
        assert_eq!(
            first.title,
            "The Least of My Brethren: What Charity Demands"
        );
        assert_eq!(first.doi.as_deref(), Some("10.1177/00243639261456070"));
        assert_eq!(first.url, "https://doi.org/10.1177/00243639261456070");
        assert_eq!(first.authors, ["Huynh K"]);
        assert_eq!(first.year, Some(2026));
        assert_eq!(first.venue.as_deref(), Some("The Linacre quarterly"));
        assert_eq!(first.oa_url, None);
        assert_eq!(first.citations, Some(0));
        assert_eq!(first.hits[0].native_id, "MED:41000001");
        assert_eq!(first.hits[0].source, SourceId::EuropePmc);
        let s = first.snippet.as_deref().unwrap();
        assert!(s.starts_with("A synthetic abstract"), "{s}");
        // Open access with a full-text link.
        let second = &hits[1];
        assert_eq!(
            second.oa_url.as_deref(),
            Some("https://europepmc.org/articles/PMC9999999")
        );
        assert_eq!(second.authors, ["Doe J", "Roe R"]);
        // No DOI: the Europe PMC article page; open access without a link: the PMC page.
        let third = &hits[2];
        assert_eq!(third.url, "https://europepmc.org/article/MED/41000003");
        assert_eq!(
            third.oa_url.as_deref(),
            Some("https://europepmc.org/article/PMC/PMC8888888")
        );
        assert!(
            europepmc(b"{\"hitCount\": 0, \"resultList\": {\"result\": []}}")
                .unwrap()
                .is_empty()
        );
        assert!(europepmc(b"{\"hitCount\": 0}").unwrap().is_empty());
        assert!(matches!(
            europepmc(b"{\"resultList\": {\"result\": [{"),
            Err(SourceError::Parse(_))
        ));
    }
}
