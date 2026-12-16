//! Internet Encyclopedia of Philosophy WordPress REST responses (owned by scholar-sources).
//!
//! `/wp/v2/search` returns a bare array of `{id, title (a rendered string), url, type, subtype}` in rank order and no
//! excerpt; `/wp/v2/posts?include=..` returns `{id, link, title: {rendered}, excerpt: {rendered}, modified}`.
//! The excerpt is HTML that repeats the title at its start and ends with an
//! `<a class="more-link">Continue reading ..</a>`; both are removed.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use regex::Regex;
use serde::Deserialize;

use super::{SNIPPET_CHARS, clean_text, collapse_ws, cut_snippet, json_error};
use crate::SourceError;

/// The venue of every IEP resource.
const VENUE: &str = "Internet Encyclopedia of Philosophy";

#[derive(Deserialize)]
struct SearchHit {
    id: Option<u64>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default, rename = "type")]
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Post {
    id: Option<u64>,
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    title: Option<Rendered>,
    #[serde(default)]
    excerpt: Option<Excerpt>,
}

#[derive(Deserialize)]
struct Rendered {
    #[serde(default)]
    rendered: Option<String>,
}

#[derive(Deserialize)]
struct Excerpt {
    #[serde(default)]
    rendered: Option<String>,
    #[serde(default)]
    protected: bool,
}

/// Joins a `/wp/v2/search` response (ranking) with the `/wp/v2/posts?include=..` response (excerpts) for the same
/// IDs, keeping the search order.
///
/// Search hits without a post (the excerpt request found nothing, or was not made: pass `b"[]"`) are kept without a
/// snippet. Only `post` results are articles; other types (pages, terms) are dropped.
pub fn iep(json_search: &[u8], json_posts: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let search: Vec<SearchHit> =
        serde_json::from_slice(json_search).map_err(|e| json_error("IEP search", &e))?;
    let posts: Vec<Post> =
        serde_json::from_slice(json_posts).map_err(|e| json_error("IEP posts", &e))?;
    let by_id: HashMap<u64, Post> = posts
        .into_iter()
        .filter_map(|p| p.id.map(|id| (id, p)))
        .collect();

    let mut out: Vec<Resource> = Vec::with_capacity(search.len());
    let mut seen: HashSet<u64> = HashSet::new();
    for hit in search {
        let Some(id) = hit.id else { continue };
        if hit.kind.as_deref().is_some_and(|k| k != "post") || seen.contains(&id) {
            continue;
        }
        let post = by_id.get(&id);
        let title = hit
            .title
            .as_deref()
            .map(clean_text)
            .filter(|t| !t.is_empty())
            .or_else(|| {
                post.and_then(|p| p.title.as_ref())
                    .and_then(|t| t.rendered.as_deref())
                    .map(clean_text)
            })
            .filter(|t| !t.is_empty());
        let Some(title) = title else { continue };
        let url = post
            .and_then(|p| p.link.as_deref())
            .or(hit.url.as_deref())
            .map(str::trim)
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .map(str::to_owned);
        let Some(url) = url else { continue };
        seen.insert(id);
        let snippet = post
            .and_then(|p| p.excerpt.as_ref())
            .filter(|e| !e.protected)
            .and_then(|e| e.rendered.as_deref())
            .and_then(|html| excerpt_text(html, &title));
        let rank = u32::try_from(out.len() + 1).unwrap_or(u32::MAX);
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Encyclopedia,
            title,
            authors: Vec::new(),
            year: None,
            venue: Some(VENUE.to_owned()),
            doi: None,
            url,
            oa_url: None,
            snippet,
            citations: None,
            hits: vec![SourceHit {
                source: SourceId::Iep,
                native_id: id.to_string(),
                rank,
                query: String::new(),
            }],
        });
    }
    Ok(out)
}

/// `<a class="more-link">..</a>` (the "Continue reading" link, nested spans included).
static MORE_LINK: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(?is)<a\b[^>]*\bclass\s*=\s*["'][^"']*\bmore-link\b[^"']*["'][^>]*>.*?</a>"#).ok()
});

/// The plain excerpt: the more-link removed, HTML stripped, the repeated title at its start removed, cut to 300
/// characters on a word boundary. `None` when nothing is left.
fn excerpt_text(html: &str, title: &str) -> Option<String> {
    let without_link = match MORE_LINK.as_ref() {
        Some(re) => re.replace_all(html, " "),
        None => std::borrow::Cow::Borrowed(html),
    };
    let text = clean_text(&without_link);
    let text = strip_leading_title(&text, title);
    let text = collapse_ws(text.trim_start_matches([':', '.', '-', '\u{2013}', '\u{2014}']));
    (!text.is_empty()).then(|| cut_snippet(&text, SNIPPET_CHARS))
}

/// `text` without a leading copy of `title` (compared case-insensitively, with curly quotes folded).
fn strip_leading_title<'t>(text: &'t str, title: &str) -> &'t str {
    let fold = |c: char| match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201C}' | '\u{201D}' => '"',
        c => c,
    };
    let mut t = title.chars().map(fold).flat_map(char::to_lowercase);
    let mut end = 0;
    for (i, c) in text.char_indices() {
        let Some(want) = t.next() else {
            break;
        };
        let got: Vec<char> = fold(c).to_lowercase().collect();
        if got.len() != 1 || got[0] != want {
            return text;
        }
        end = i + c.len_utf8();
    }
    if t.next().is_some() {
        return text;
    }
    // Only a whole-word match counts ("Stoicism" must not eat the start of "Stoicisms").
    match text[end..].chars().next() {
        None => "",
        Some(c) if c.is_alphanumeric() => text,
        Some(_) => text[end..].trim_start(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rel: &str) -> Vec<u8> {
        cb_testkit::fixture(rel)
    }

    #[test]
    fn search_joined_with_excerpts_keeps_the_search_order() {
        let hits = iep(
            &fixture("scholar/iep/search_weakness_of_will.json"),
            &fixture("scholar/iep/posts_include_excerpts.json"),
        )
        .unwrap();
        let ids: Vec<&str> = hits.iter().map(|r| r.hits[0].native_id.as_str()).collect();
        assert_eq!(ids, ["36870", "35492", "34576", "34456", "25093"]);
        let first = &hits[0];
        assert_eq!(first.title, "History of Utilitarianism");
        assert_eq!(first.url, "https://iep.utm.edu/history-of-utilitarianism/");
        assert_eq!(first.kind, ResourceKind::Encyclopedia);
        assert_eq!(first.venue.as_deref(), Some(VENUE));
        assert_eq!(first.hits[0].source, SourceId::Iep);
        assert_eq!(first.hits[0].rank, 1);
        assert_eq!(hits[4].hits[0].rank, 5);
        let s = first.snippet.as_deref().unwrap();
        // The repeated title and the "Continue reading" link are gone; entities and U+00A0 are decoded.
        assert!(
            s.starts_with("The term \u{201C}utilitarianism\u{201D} is most-commonly used"),
            "{s}"
        );
        assert!(!s.contains("Continue reading"), "{s}");
        assert!(!s.contains('<') && !s.contains("&hellip;"), "{s}");
        assert!(s.ends_with('\u{2026}'), "{s}");
        // "Plato: The Laws The Laws is Plato's ..." loses only the leading title.
        let laws = hits[4].snippet.as_deref().unwrap();
        assert!(
            laws.starts_with("The Laws is Plato\u{2019}s last"),
            "{laws}"
        );
        // A title that does not repeat exactly is left alone.
        let spinoza = hits[1].snippet.as_deref().unwrap();
        assert!(
            spinoza.starts_with("Spinoza: Free Will and Freedom Baruch"),
            "{spinoza}"
        );
        for r in &hits {
            assert!(r.snippet.as_deref().unwrap().chars().count() <= SNIPPET_CHARS);
        }
    }

    #[test]
    fn hits_without_posts_have_no_snippet() {
        let hits = iep(&fixture("scholar/iep/search_procrastination.json"), b"[]").unwrap();
        let titles: Vec<&str> = hits.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Critical Thinking",
                "Philodemus of Gadara",
                "Derrida, Jacques"
            ]
        );
        assert!(hits.iter().all(|r| r.snippet.is_none()));
        assert_eq!(hits[2].url, "https://iep.utm.edu/jacques-derrida/");
    }

    #[test]
    fn empty_and_malformed() {
        assert!(
            iep(
                &fixture("scholar/iep/empty.json"),
                &fixture("scholar/iep/empty.json")
            )
            .unwrap()
            .is_empty()
        );
        assert!(matches!(
            iep(b"[{\"id\": 1, \"title\": \"Trunc", b"[]"),
            Err(SourceError::Parse(_))
        ));
        assert!(matches!(
            iep(b"[]", b"{\"code\": \"rest_invalid\"}"),
            Err(SourceError::Parse(_))
        ));
        // A WordPress error object instead of the search array.
        assert!(matches!(
            iep(b"{\"code\":\"rest_no_route\"}", b"[]"),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn pages_entities_and_protected_excerpts() {
        let search = br#"[
            {"id": 1, "title": "Plato&#8217;s Ethics", "url": "https://iep.utm.edu/plat-eth/", "type": "post"},
            {"id": 2, "title": "About the IEP", "url": "https://iep.utm.edu/about/", "type": "page"},
            {"id": 3, "title": "Hidden", "url": "https://iep.utm.edu/hidden/", "type": "post"},
            {"id": 1, "title": "Plato&#8217;s Ethics", "url": "https://iep.utm.edu/plat-eth/", "type": "post"},
            {"id": 4, "title": "No URL"}
        ]"#;
        let posts = br#"[
            {"id": 3, "link": "https://iep.utm.edu/hidden/", "excerpt": {"rendered": "<p>secret</p>", "protected": true}}
        ]"#;
        let hits = iep(search, posts).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "Plato\u{2019}s Ethics");
        assert_eq!(hits[1].title, "Hidden");
        assert!(hits[1].snippet.is_none());
        assert_eq!(hits[1].hits[0].rank, 2);
    }

    #[test]
    fn leading_titles() {
        assert_eq!(
            strip_leading_title("Stoicism Stoicism is", "Stoicism"),
            "Stoicism is"
        );
        assert_eq!(
            strip_leading_title("Stoicisms are", "Stoicism"),
            "Stoicisms are"
        );
        assert_eq!(
            strip_leading_title("Plato\u{2019}s Laws x", "Plato's Laws"),
            "x"
        );
        assert_eq!(strip_leading_title("Short", "Shorter title"), "Short");
        assert_eq!(strip_leading_title("Same", "same"), "");
    }
}
