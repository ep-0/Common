//! OpenAlex `/works` responses (owned by scholar-core).

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use serde::Deserialize;

use super::{clean_text, json_error, snippet};
use crate::SourceError;

#[derive(Deserialize)]
struct Works {
    #[serde(default)]
    results: Vec<Work>,
}

#[derive(Deserialize)]
struct Work {
    id: Option<String>,
    doi: Option<String>,
    display_name: Option<String>,
    title: Option<String>,
    publication_year: Option<i32>,
    cited_by_count: Option<u32>,
    #[serde(default)]
    authorships: Vec<Authorship>,
    primary_location: Option<Location>,
    open_access: Option<OpenAccess>,
    abstract_inverted_index: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Authorship {
    author: Option<Author>,
    raw_author_name: Option<String>,
}

#[derive(Deserialize)]
struct Author {
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct Location {
    landing_page_url: Option<String>,
    pdf_url: Option<String>,
    is_oa: Option<bool>,
    source: Option<LocationSource>,
}

#[derive(Deserialize)]
struct LocationSource {
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct OpenAccess {
    oa_url: Option<String>,
}

/// Parses an OpenAlex `/works` search (keyword or `search.semantic`) response. Abstracts are rebuilt from
/// `abstract_inverted_index`; the DOI is kept without its `https://doi.org/` prefix.
///
/// Hits are attributed to `SourceId::OpenAlex` with 1-based ranks in response order; the semantic source re-labels
/// them. `relevance_score` is ignored on purpose: keyword and semantic scores are on incompatible scales.
pub fn openalex(json: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let works: Works = serde_json::from_slice(json).map_err(|e| json_error("OpenAlex", &e))?;
    let mut out = Vec::with_capacity(works.results.len());
    for w in works.results {
        let title = w
            .display_name
            .as_deref()
            .or(w.title.as_deref())
            .map(clean_text)
            .unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let openalex_id = w.id.as_deref().map(str::trim).unwrap_or_default();
        let native_id = openalex_id
            .rsplit('/')
            .next()
            .unwrap_or(openalex_id)
            .to_owned();
        let doi = w.doi.as_deref().and_then(strip_doi);
        let landing = w
            .primary_location
            .as_ref()
            .and_then(|l| l.landing_page_url.clone())
            .filter(|u| !u.trim().is_empty());
        let url = doi
            .as_ref()
            .map(|d| format!("https://doi.org/{d}"))
            .or(landing)
            .or_else(|| (!openalex_id.is_empty()).then(|| openalex_id.to_owned()))
            .unwrap_or_default();
        let oa_url = w
            .open_access
            .as_ref()
            .and_then(|o| o.oa_url.clone())
            .or_else(|| {
                w.primary_location
                    .as_ref()
                    .filter(|l| l.is_oa == Some(true))
                    .and_then(|l| l.pdf_url.clone().or_else(|| l.landing_page_url.clone()))
            })
            .filter(|u| !u.trim().is_empty());
        let authors: Vec<String> = w
            .authorships
            .iter()
            .filter_map(|a| {
                a.author
                    .as_ref()
                    .and_then(|au| au.display_name.as_deref())
                    .or(a.raw_author_name.as_deref())
                    .map(clean_text)
                    .filter(|n| !n.is_empty())
            })
            .collect();
        let venue = w
            .primary_location
            .as_ref()
            .and_then(|l| l.source.as_ref())
            .and_then(|s| s.display_name.as_deref())
            .map(clean_text)
            .filter(|v| !v.is_empty());
        let abstract_text = w
            .abstract_inverted_index
            .as_ref()
            .map(rebuild_abstract)
            .unwrap_or_default();
        let rank = u32::try_from(out.len() + 1).unwrap_or(u32::MAX);
        out.push(Resource {
            id: ResourceId::new(),
            kind: kind_of(w.kind.as_deref()),
            title,
            authors,
            year: w.publication_year,
            venue,
            doi,
            url,
            oa_url,
            snippet: snippet(&abstract_text),
            citations: w.cited_by_count,
            hits: vec![SourceHit {
                source: SourceId::OpenAlex,
                native_id,
                rank,
                query: String::new(),
            }],
        });
    }
    Ok(out)
}

/// `https://doi.org/10.1/x` -> `10.1/x` (also `doi:` and `http://dx.doi.org/` forms).
fn strip_doi(raw: &str) -> Option<String> {
    let s = raw.trim();
    let lower = s.to_ascii_lowercase();
    let cut = [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ]
    .iter()
    .find(|p| lower.starts_with(*p))
    .map_or(0, |p| p.len());
    let doi = s[cut..].trim();
    doi.starts_with("10.").then(|| doi.to_owned())
}

/// OpenAlex work types (`article`, `book`, `book-chapter`, ...).
fn kind_of(t: Option<&str>) -> ResourceKind {
    match t.unwrap_or_default() {
        "book" | "monograph" | "edited-book" | "reference-book" => ResourceKind::Book,
        "reference-entry" => ResourceKind::Reference,
        _ => ResourceKind::Paper,
    }
}

/// Rebuilds an abstract from OpenAlex's `abstract_inverted_index` (word -> positions) by placing each word at its
/// positions.
#[must_use]
pub fn rebuild_abstract(inv: &serde_json::Map<String, serde_json::Value>) -> String {
    let mut placed: Vec<(u64, &str)> = Vec::new();
    for (word, positions) in inv {
        let Some(positions) = positions.as_array() else {
            continue;
        };
        for p in positions {
            if let Some(p) = p.as_u64() {
                placed.push((p, word.as_str()));
            }
        }
    }
    placed.sort_by_key(|&(p, _)| p);
    placed.dedup_by_key(|&mut (p, _)| p);
    let joined = placed.iter().map(|&(_, w)| w).collect::<Vec<_>>().join(" ");
    clean_text(&joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rel: &str) -> Vec<u8> {
        cb_testkit::fixture(rel)
    }

    #[test]
    fn keyword_fixture() {
        let hits = openalex(&fixture(
            "scholar/openalex/works_search_procrastination.json",
        ))
        .unwrap();
        assert_eq!(hits.len(), 8);
        let first = &hits[0];
        assert_eq!(
            first.title,
            "Bedtime procrastination: introducing a new area of procrastination"
        );
        assert_eq!(first.doi.as_deref(), Some("10.3389/fpsyg.2014.00611"));
        assert_eq!(first.url, "https://doi.org/10.3389/fpsyg.2014.00611");
        assert_eq!(first.year, Some(2014));
        assert_eq!(first.citations, Some(539));
        assert_eq!(first.venue.as_deref(), Some("Frontiers in Psychology"));
        assert_eq!(
            first.authors.first().map(String::as_str),
            Some("Floor M. Kroese")
        );
        assert_eq!(
            first.oa_url.as_deref(),
            Some("https://www.frontiersin.org/articles/10.3389/fpsyg.2014.00611/pdf")
        );
        assert_eq!(first.kind, ResourceKind::Paper);
        let snippet = first.snippet.as_deref().unwrap();
        assert!(
            snippet.starts_with("BACKGROUND: Procrastination is a prevalent"),
            "{snippet}"
        );
        assert!(snippet.chars().count() <= 300);
        assert_eq!(first.hits.len(), 1);
        assert_eq!(first.hits[0].source, SourceId::OpenAlex);
        assert_eq!(first.hits[0].native_id, "W2134293068");
        assert_eq!(first.hits[0].rank, 1);
        assert_eq!(hits[7].hits[0].rank, 8);
        // A closed-access paper has no OA URL.
        let closed = hits
            .iter()
            .find(|h| h.title.starts_with("Rethinking Procrastination"))
            .unwrap();
        assert_eq!(closed.oa_url, None);
    }

    #[test]
    fn semantic_fixture_has_sparse_fields() {
        let hits = openalex(&fixture("scholar/openalex/works_semantic_putting_off.json")).unwrap();
        assert_eq!(hits.len(), 8);
        assert!(hits[0].doi.is_none());
        assert!(hits[0].url.starts_with("https://openalex.org/W"));
        assert!(hits[0].snippet.is_none());
        assert_eq!(hits[2].doi.as_deref(), Some("10.1093/analys/56.2.85"));
    }

    #[test]
    fn empty_and_malformed() {
        assert!(
            openalex(&fixture("scholar/openalex/works_empty.json"))
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            openalex(b"{\"results\": [{\"id\": \"W1\", \"display_name\": \"Trunc"),
            Err(SourceError::Parse(_))
        ));
        assert!(openalex(b"{}").unwrap().is_empty());
    }

    #[test]
    fn abstract_rebuild_orders_words_by_position() {
        let inv: serde_json::Map<String, serde_json::Value> = serde_json::from_str(
            r#"{"is": [1, 4], "Virtue": [0], "knowledge": [2], "virtue": [3], "teachable.": [5]}"#,
        )
        .unwrap();
        assert_eq!(
            rebuild_abstract(&inv),
            "Virtue is knowledge virtue is teachable."
        );
        assert_eq!(rebuild_abstract(&serde_json::Map::new()), "");
    }

    #[test]
    fn doi_prefixes() {
        assert_eq!(strip_doi("https://doi.org/10.1/X"), Some("10.1/X".into()));
        assert_eq!(strip_doi("doi:10.2/y"), Some("10.2/y".into()));
        assert_eq!(strip_doi("not a doi"), None);
    }
}
