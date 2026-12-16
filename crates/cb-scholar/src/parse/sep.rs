//! Stanford Encyclopedia of Philosophy search page HTML (owned by scholar-sources).
//!
//! The page (`/search/searcher.py?query=..`, also served at `/search/search`) has one `div.search_results` holding a
//! `div.search_total` line and one `div.result_listing` per hit:
//! `div.result_title > a.l` (the title; its `href` is a redirect `/search/r?entry=/entries/<slug>/&..`),
//! `div.result_snippet` (`<b>` highlights, `<b>...</b>` ellipsis markers and a Lucene score-explanation HTML comment),
//! `div.result_author` and `div.result_url` (the clean `https://plato.stanford.edu/entries/<slug>/`).
//!
//! SEP content is copyrighted: only the title, the canonical link, the author names (bibliographic facts) and a
//! snippet of at most 300 characters are kept; the raw HTML is never stored.

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use scraper::{ElementRef, Html, Selector};

use super::{SNIPPET_CHARS, collapse_ws, cut_snippet};
use crate::SourceError;

/// The canonical host of SEP entries (links are always built on it, whichever endpoint served the page).
const SEP_ROOT: &str = "https://plato.stanford.edu";
/// The venue of every SEP resource.
const VENUE: &str = "Stanford Encyclopedia of Philosophy";

/// Parses the SEP search results page (`/search/searcher.py`): title, snippet (at most 300 characters) and the
/// canonical `https://plato.stanford.edu/entries/<slug>/` link only, plus the entry's author names. Lucene score
/// comments are stripped.
///
/// A page without the results container (`div.search_results`) is not a search page (a maintenance or error page
/// served with HTTP 200) and is reported as [`SourceError::Parse`]; the real "no results" page has the container and
/// yields an empty list.
pub fn sep_search(html: &str) -> Result<Vec<Resource>, SourceError> {
    let doc = Html::parse_document(html);
    let results_sel = selector("div.search_results")?;
    let listing_sel = selector("div.result_listing")?;
    let title_sel = selector("div.result_title a")?;
    let snippet_sel = selector("div.result_snippet")?;
    let author_sel = selector("div.result_author")?;
    let url_sel = selector("div.result_url a")?;

    let Some(results) = doc.select(&results_sel).next() else {
        return Err(SourceError::Parse(
            "SEP: the page has no search results section".into(),
        ));
    };
    let mut out: Vec<Resource> = Vec::new();
    for listing in results.select(&listing_sel) {
        let title_link = listing.select(&title_sel).next();
        let title = title_link.map(text_of).unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        // The clean link text first, then the redirect's `entry=` parameter.
        let url = listing
            .select(&url_sel)
            .next()
            .and_then(|a| canonical_url(&text_of(a)))
            .or_else(|| {
                title_link
                    .and_then(|a| a.value().attr("href"))
                    .and_then(entry_from_redirect)
            });
        let Some(url) = url else {
            tracing::debug!(%title, "SEP result without an entry link; skipped");
            continue;
        };
        if out.iter().any(|r| r.url == url) {
            continue;
        }
        let Some(slug) = slug_of(&url) else {
            continue;
        };
        let snippet = listing
            .select(&snippet_sel)
            .next()
            .map(snippet_text)
            .filter(|s| !s.is_empty())
            .map(|s| cut_snippet(&s, SNIPPET_CHARS));
        let authors = listing
            .select(&author_sel)
            .next()
            .map(|a| split_authors(&text_of(a)))
            .unwrap_or_default();
        let rank = u32::try_from(out.len() + 1).unwrap_or(u32::MAX);
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Encyclopedia,
            title,
            authors,
            year: None,
            venue: Some(VENUE.to_owned()),
            doi: None,
            url,
            oa_url: None,
            snippet,
            citations: None,
            hits: vec![SourceHit {
                source: SourceId::Sep,
                native_id: slug,
                rank,
                query: String::new(),
            }],
        });
    }
    Ok(out)
}

fn selector(css: &str) -> Result<Selector, SourceError> {
    Selector::parse(css).map_err(|e| SourceError::Parse(format!("SEP: selector {css}: {e}")))
}

/// The text of an element (comments excluded), whitespace collapsed.
fn text_of(el: ElementRef<'_>) -> String {
    collapse_ws(&el.text().collect::<String>())
}

/// The snippet text: comments dropped (they are not text nodes), `...` markers turned into an ellipsis with spaces
/// around it so the words on either side do not run together.
fn snippet_text(el: ElementRef<'_>) -> String {
    let raw: String = el.text().collect();
    let spaced = raw.replace("...", " \u{2026} ");
    let text = collapse_ws(&spaced);
    let text = text.trim_start_matches(['\u{2026}', ' ']);
    collapse_ws(&text.replace(" \u{2026} \u{2026}", " \u{2026}"))
}

/// `https://plato.stanford.edu/entries/<slug>/` (also `http://`, `www.` and archive mirrors normalized to the main
/// site), or `None` when `raw` is not an SEP entry URL.
fn canonical_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let rest = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    let host = host.to_ascii_lowercase();
    if host != "plato.stanford.edu" && host != "www.plato.stanford.edu" {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let entry = path.find("entries/").map(|i| &path[i..])?;
    entry_url(entry)
}

/// The entry URL from a search redirect `href` (`/search/r?entry=/entries/<slug>/&page=1..`).
fn entry_from_redirect(href: &str) -> Option<String> {
    let (_, query) = href.split_once('?')?;
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k == "entry" {
            entry_url(v.trim_start_matches('/'))
        } else {
            None
        }
    })
}

/// `entries/<slug>/[rest]` -> the canonical URL; the slug must be a plain path segment.
fn entry_url(entry_path: &str) -> Option<String> {
    let rest = entry_path.strip_prefix("entries/")?;
    let (slug, tail) = rest.split_once('/').unwrap_or((rest, ""));
    if !is_slug(slug) {
        return None;
    }
    let tail = tail.trim();
    let tail_ok = tail
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        && !tail.split('/').any(|seg| seg == "." || seg == "..");
    Some(if tail.is_empty() || !tail_ok {
        format!("{SEP_ROOT}/entries/{slug}/")
    } else {
        format!("{SEP_ROOT}/entries/{slug}/{tail}")
    })
}

fn is_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !s.starts_with('.')
}

/// The entry slug of a canonical URL (`.../entries/<slug>/...`).
fn slug_of(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("/entries/")?;
    let slug = rest.split('/').next()?;
    is_slug(slug).then(|| slug.to_owned())
}

/// `"Andrew Brennan and Norva Y. S. Lo"` -> both names; `"A, B, and C"` -> three.
fn split_authors(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in raw.split(',').flat_map(|p| p.split(" and ")) {
        let name = collapse_ws(part.trim().trim_start_matches("and "));
        if !name.is_empty() && !out.iter().any(|n| n == &name) {
            out.push(name);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rel: &str) -> String {
        String::from_utf8(cb_testkit::fixture(rel)).unwrap()
    }

    #[test]
    fn recorded_page() {
        let hits = sep_search(&fixture("scholar/sep/search_procrastination.html")).unwrap();
        let titles: Vec<&str> = hits.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Dynamic Choice",
                "Ethics of Artificial Intelligence and Robotics",
                "Mexican Existentialism",
                "Charles Sanders Peirce",
                "Weighing Reasons",
                "Environmental Ethics",
                "Game Theory",
            ]
        );
        let first = &hits[0];
        assert_eq!(
            first.url,
            "https://plato.stanford.edu/entries/dynamic-choice/"
        );
        assert_eq!(first.kind, ResourceKind::Encyclopedia);
        assert_eq!(first.venue.as_deref(), Some(VENUE));
        assert_eq!(first.authors, ["Chrisoula Andreou"]);
        assert_eq!(first.year, None);
        assert_eq!(first.doi, None);
        assert_eq!(first.hits.len(), 1);
        assert_eq!(first.hits[0].source, SourceId::Sep);
        assert_eq!(first.hits[0].native_id, "dynamic-choice");
        assert_eq!(first.hits[0].rank, 1);
        assert!(first.hits[0].query.is_empty());
        assert_eq!(hits[6].hits[0].rank, 7);
        assert_eq!(hits[5].authors, ["Andrew Brennan", "Norva Y. S. Lo"]);
        assert_eq!(hits[2].authors, ["Carlos Sánchez"]);
        let snippet = first.snippet.as_deref().unwrap();
        assert!(
            snippet.starts_with("discussion of procrastination, most of the philosophical work"),
            "{snippet}"
        );
        // Ellipsis markers keep the words apart.
        assert!(snippet.contains("already \u{2026} Structure"), "{snippet}");
        for r in &hits {
            let s = r.snippet.as_deref().unwrap();
            assert!(s.chars().count() <= SNIPPET_CHARS, "{}", s.chars().count());
            // The Lucene score comments are gone.
            assert!(!s.contains("MATCH") && !s.contains("queryNorm"), "{s}");
            assert!(!s.contains('<') && !s.contains("<b>"), "{s}");
        }
    }

    #[test]
    fn empty_page_is_an_empty_list() {
        assert!(
            sep_search(&fixture("scholar/sep/search_empty.html"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_page_of_the_wrong_shape_is_a_parse_error() {
        let maintenance = "<!DOCTYPE html><html><head><title>Temporarily Unavailable</title></head>\
                           <body><h1>Temporarily Unavailable</h1></body></html>";
        assert!(matches!(
            sep_search(maintenance),
            Err(SourceError::Parse(_))
        ));
        assert!(matches!(sep_search(""), Err(SourceError::Parse(_))));
    }

    #[test]
    fn long_snippets_are_cut_to_300_characters() {
        let long = "procrastination is the thief of time ".repeat(30);
        let html = format!(
            "<div class=\"search_results\"><div class=\"result_listing\">\
             <div class=\"result_title\"><a class=l href=\"/search/r?entry=/entries/akrasia/&rank=0\">Akrasia</a></div>\
             <div class=\"result_snippet\">{long}<!-- 1.0 = (MATCH) --></div></div></div>"
        );
        let hits = sep_search(&html).unwrap();
        assert_eq!(hits.len(), 1);
        // No result_url: the link comes from the redirect's entry parameter.
        assert_eq!(hits[0].url, "https://plato.stanford.edu/entries/akrasia/");
        let s = hits[0].snippet.as_deref().unwrap();
        assert!(s.chars().count() <= 300);
        assert!(s.ends_with('\u{2026}'));
        assert!(hits[0].authors.is_empty());
    }

    #[test]
    fn listings_without_a_usable_link_are_skipped_and_duplicates_dropped() {
        let html = "<div class=\"search_results\">\
            <div class=\"result_listing\"><div class=\"result_title\"><a href=\"/elsewhere\">No link</a></div></div>\
            <div class=\"result_listing\"><div class=\"result_title\"><a href=\"x\"></a></div></div>\
            <div class=\"result_listing\"><div class=\"result_title\"><a href=\"/search/r?entry=/entries/../evil/\">Bad</a></div></div>\
            <div class=\"result_listing\"><div class=\"result_title\"><a>Stoicism</a></div>\
              <div class=\"result_url\"><a>http://plato.stanford.edu/entries/stoicism/</a></div></div>\
            <div class=\"result_listing\"><div class=\"result_title\"><a>Stoicism again</a></div>\
              <div class=\"result_url\"><a>https://plato.stanford.edu/entries/stoicism/</a></div></div>\
            <div class=\"result_listing\"><div class=\"result_title\"><a>Notes</a></div>\
              <div class=\"result_url\"><a>https://plato.stanford.edu/entries/stoicism/notes.html</a></div></div>\
            </div>";
        let hits = sep_search(html).unwrap();
        let urls: Vec<&str> = hits.iter().map(|r| r.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://plato.stanford.edu/entries/stoicism/",
                "https://plato.stanford.edu/entries/stoicism/notes.html"
            ]
        );
        assert_eq!(hits[1].hits[0].native_id, "stoicism");
        assert_eq!(hits[1].hits[0].rank, 2);
        assert!(hits[0].snippet.is_none());
    }

    #[test]
    fn url_helpers() {
        assert_eq!(
            entry_from_redirect(
                "https://plato.stanford.edu/search/r?entry=/entries/peirce/&page=1&rank=3"
            ),
            Some("https://plato.stanford.edu/entries/peirce/".to_owned())
        );
        assert_eq!(entry_from_redirect("/search/r?page=1"), None);
        assert_eq!(canonical_url("https://example.com/entries/x/"), None);
        assert_eq!(
            canonical_url("https://plato.stanford.edu/archives/fall2024/entries/x/"),
            Some("https://plato.stanford.edu/entries/x/".to_owned())
        );
        assert_eq!(split_authors("A, B, and C"), ["A", "B", "C"]);
        assert_eq!(split_authors("  "), Vec::<String>::new());
    }
}
