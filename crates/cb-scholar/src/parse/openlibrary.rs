//! Open Library `search.json` responses (owned by scholar-sources).
//!
//! Shape: `{numFound, start, q, docs: [{key: "/works/OL..W", title, author_name[], first_publish_year,
//! edition_count, ebook_access, ia[], subject[]}]}`. Fields without a value are omitted, not null, so every field is
//! optional. `author_name` holds duplicates and merged strings with credentials
//! (`"Jane B. Burka, PhD, Lenora M. Yuen, PhD"`); they are split, cleaned and de-duplicated.

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use serde::Deserialize;

use super::{SNIPPET_CHARS, clean_text, collapse_ws, cut_snippet, json_error};
use crate::SourceError;

/// Open Library's site root (work URLs are built on it).
const OPENLIBRARY_ROOT: &str = "https://openlibrary.org";
/// At most this many subjects go into the snippet.
const MAX_SUBJECTS: usize = 8;

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    docs: Vec<Doc>,
}

#[derive(Deserialize)]
struct Doc {
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    subtitle: Option<String>,
    #[serde(default)]
    author_name: Vec<String>,
    #[serde(default)]
    first_publish_year: Option<i32>,
    #[serde(default)]
    ebook_access: Option<String>,
    #[serde(default)]
    ia: Vec<String>,
    #[serde(default)]
    subject: Vec<String>,
}

/// Parses an Open Library `search.json` response (title, author names, first publish year, work key, ebook access).
///
/// Each work becomes a [`ResourceKind::Book`] at `https://openlibrary.org/works/<id>`; public-domain scans
/// (`ebook_access: "public"`) get an Internet Archive `oa_url`; the first subjects make the snippet (Open Library has
/// no abstract in search results).
pub fn openlibrary(json: &[u8]) -> Result<Vec<Resource>, SourceError> {
    let resp: SearchResponse =
        serde_json::from_slice(json).map_err(|e| json_error("Open Library", &e))?;
    let mut out: Vec<Resource> = Vec::with_capacity(resp.docs.len());
    for doc in resp.docs {
        let Some(work) = doc.key.as_deref().and_then(work_id) else {
            continue;
        };
        if out
            .iter()
            .any(|r| r.hits.iter().any(|h| h.native_id == work))
        {
            continue;
        }
        let mut title = doc.title.as_deref().map(clean_text).unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        if let Some(sub) = doc
            .subtitle
            .as_deref()
            .map(clean_text)
            .filter(|s| !s.is_empty())
        {
            title = format!("{title}: {sub}");
        }
        let oa_url = if doc.ebook_access.as_deref() == Some("public") {
            doc.ia
                .iter()
                .map(|s| s.trim())
                .find(|s| is_ia_id(s))
                .map(|ia| format!("https://archive.org/details/{ia}"))
        } else {
            None
        };
        let rank = u32::try_from(out.len() + 1).unwrap_or(u32::MAX);
        out.push(Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Book,
            title,
            authors: clean_authors(&doc.author_name),
            year: doc
                .first_publish_year
                .filter(|y| (-3000..=2200).contains(y)),
            venue: None,
            doi: None,
            url: format!("{OPENLIBRARY_ROOT}/works/{work}"),
            oa_url,
            snippet: subjects_snippet(&doc.subject),
            citations: None,
            hits: vec![SourceHit {
                source: SourceId::OpenLibrary,
                native_id: work,
                rank,
                query: String::new(),
            }],
        });
    }
    Ok(out)
}

/// `/works/OL5604201W` -> `OL5604201W` (only well-formed work ids).
fn work_id(key: &str) -> Option<String> {
    let id = key.trim().strip_prefix("/works/")?;
    let ok = id.len() > 3
        && id.starts_with("OL")
        && id.ends_with('W')
        && id[2..id.len() - 1].bytes().all(|b| b.is_ascii_digit());
    ok.then(|| id.to_owned())
}

/// An Internet Archive identifier is safe to put in a URL path.
fn is_ia_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// `"Subjects: Procrastination; Popular psychology; .."` (the first few, de-duplicated case-insensitively). A plain
/// "Fiction" goes first wherever it stands: cb-rank tells novels from studies by it.
fn subjects_snippet(subjects: &[String]) -> Option<String> {
    let mut picked: Vec<String> = Vec::new();
    let is_fiction = |s: &&String| {
        let s = s.trim().to_lowercase();
        s == "fiction" || s.ends_with(" fiction") || s.starts_with("fiction,")
    };
    let fiction = subjects.iter().find(is_fiction);
    for s in fiction.into_iter().chain(subjects) {
        let s = collapse_ws(s);
        if s.is_empty() || picked.iter().any(|p| p.eq_ignore_ascii_case(&s)) {
            continue;
        }
        picked.push(s);
        if picked.len() == MAX_SUBJECTS {
            break;
        }
    }
    (!picked.is_empty())
        .then(|| cut_snippet(&format!("Subjects: {}", picked.join("; ")), SNIPPET_CHARS))
}

/// Academic and professional credentials that Open Library appends to names (compared lowercase without dots).
const CREDENTIALS: &[&str] = &[
    "phd", "md", "psyd", "edd", "dphil", "ma", "msc", "ms", "mba", "mfa", "mph", "lcsw", "lpc",
    "lmft", "mft", "rn", "np", "jd", "llb", "llm", "esq", "dds", "dmd", "do", "facp", "frcp",
    "bsc", "ba",
];

fn is_credential(part: &str) -> bool {
    let key: String = part
        .chars()
        .filter(|c| !matches!(c, '.' | ' '))
        .flat_map(char::to_lowercase)
        .collect();
    CREDENTIALS.contains(&key.as_str())
}

/// Cleans `author_name`: credentials dropped, merged `"A, PhD, B, PhD"` strings split, inverted `"Surname, Given"`
/// names kept whole, and names de-duplicated on (first word, last word), so `"Judith L. Johnson"` and
/// `"Judith Johnson"` count once (the first spelling wins).
fn clean_authors(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    for entry in raw {
        let entry = clean_text(entry);
        let parts: Vec<&str> = entry
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty() && !is_credential(p))
            .collect();
        let names: Vec<String> = if parts.len() > 1 && parts.iter().all(|p| p.contains(' ')) {
            parts.iter().map(|p| (*p).to_owned()).collect()
        } else {
            vec![parts.join(", ")]
        };
        for name in names {
            let name = collapse_ws(&name);
            if name.is_empty() {
                continue;
            }
            let key = name_key(&name);
            if keys.contains(&key) {
                continue;
            }
            keys.push(key);
            out.push(name);
        }
    }
    out
}

/// `"William George McCown"` -> `"william|mccown"`; `"McCown, William G."` -> `"william|mccown"`.
fn name_key(name: &str) -> String {
    let (first, last) = match name.split_once(',') {
        Some((surname, given)) => (
            given.split_whitespace().next().unwrap_or_default(),
            surname.split_whitespace().last().unwrap_or_default(),
        ),
        None => {
            let words: Vec<&str> = name.split_whitespace().collect();
            (
                words.first().copied().unwrap_or_default(),
                words.last().copied().unwrap_or_default(),
            )
        }
    };
    let fold = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    format!("{}|{}", fold(first), fold(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rel: &str) -> Vec<u8> {
        cb_testkit::fixture(rel)
    }

    #[test]
    fn recorded_fixture() {
        let hits =
            openlibrary(&fixture("scholar/openlibrary/search_procrastination.json")).unwrap();
        assert_eq!(hits.len(), 5);
        let first = &hits[0];
        assert_eq!(first.title, "Do It Today");
        assert_eq!(first.authors, ["Darius Foroux"]);
        assert_eq!(first.year, Some(2018));
        assert_eq!(first.url, "https://openlibrary.org/works/OL28774087W");
        assert_eq!(first.kind, ResourceKind::Book);
        assert_eq!(first.oa_url, None);
        assert_eq!(first.snippet, None, "no subjects on this doc");
        assert_eq!(first.hits[0].source, SourceId::OpenLibrary);
        assert_eq!(first.hits[0].native_id, "OL28774087W");
        assert_eq!(first.hits[0].rank, 1);

        let burka = &hits[1];
        assert_eq!(burka.title, "Procrastination");
        assert_eq!(burka.year, Some(1983));
        assert_eq!(
            burka.authors,
            ["Jane B. Burka", "Lenora M. Yuen", "Sandra Burr"]
        );
        // "printdisabled" is not open access.
        assert_eq!(burka.oa_url, None);
        let s = burka.snippet.as_deref().unwrap();
        assert!(
            s.starts_with("Subjects: Procrastination; Popular psychology; Self-Help"),
            "{s}"
        );
        assert!(s.chars().count() <= SNIPPET_CHARS);

        let frog = &hits[2];
        assert!(frog.title.starts_with("Eat That Frog!"));
        assert_eq!(frog.authors, ["Brian Tracy"]);
        // Borrowable is not open access either.
        assert_eq!(frog.oa_url, None);

        let ferrari = &hits[4];
        assert_eq!(
            ferrari.authors,
            [
                "Joseph R. Ferrari",
                "Judith Johnson",
                "William George McCown"
            ]
        );
        assert_eq!(ferrari.hits[0].rank, 5);
    }

    #[test]
    fn public_scans_are_open_access() {
        let json = br#"{"docs": [
            {"key": "/works/OL1W", "title": "Meditations", "subtitle": "A new translation",
             "author_name": ["Marcus Aurelius", "Aurelius, Marcus"], "first_publish_year": 180,
             "ebook_access": "public", "ia": ["../evil", "meditations00marc"]},
            {"key": "/books/OL2M", "title": "An edition, not a work"},
            {"key": "/works/OL3W"},
            {"key": "/works/OL1W", "title": "Duplicate"}
        ]}"#;
        let hits = openlibrary(json).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Meditations: A new translation");
        assert_eq!(hits[0].authors, ["Marcus Aurelius"]);
        assert_eq!(
            hits[0].oa_url.as_deref(),
            Some("https://archive.org/details/meditations00marc")
        );
        assert_eq!(hits[0].year, Some(180));
    }

    #[test]
    fn empty_and_malformed() {
        assert!(
            openlibrary(&fixture("scholar/openlibrary/search_empty.json"))
                .unwrap()
                .is_empty()
        );
        assert!(openlibrary(b"{}").unwrap().is_empty());
        assert!(matches!(
            openlibrary(b"{\"docs\": [{\"key\": \"/works/OL1W\", \"title\": \"Trunc"),
            Err(SourceError::Parse(_))
        ));
    }

    #[test]
    fn author_cleaning() {
        let names =
            |raw: &[&str]| clean_authors(&raw.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(names(&["Smith, John"]), ["Smith, John"]);
        assert_eq!(names(&["Smith, John", "John Smith"]), ["Smith, John"]);
        assert_eq!(names(&["A. Author, Ph.D."]), ["A. Author"]);
        assert_eq!(names(&["  ", "PhD"]), Vec::<String>::new());
        assert_eq!(work_id("/works/OL12W"), Some("OL12W".to_owned()));
        assert_eq!(work_id("/works/OLxW"), None);
        assert_eq!(work_id("/authors/OL1A"), None);
    }
}
