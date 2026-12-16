//! FakeScholar's routing: the URL layout of each source under the fake server, the fixture manifests
//! (`testdata/scholar/manifest.json` and the opt-in sources' `testdata/scholar/optin/manifest.json`) and query
//! matching.
//!
//! A manifest is `{"routes": [..]}`; each route is
//! `{"source", "path", "lang"?, "query"?, "status"?, "headers"?, "content_type"?, "file" | "body", "notes"?}`:
//! `source` is a `SourceId` in its serde form (`open_alex`, `wikiquote`, ...); `path` is the path below the source's
//! base URL (`/works`, `/search.json`; `""` for the MediaWiki `api.php` endpoints; a trailing `*` matches any rest);
//! `lang` restricts Wikipedia and Wikiquote routes to one language; `query` lists the parameters a request must
//! carry (a subset match after normalization: `+` and `%XX` decoded, `_` read as a space, case, surrounding and
//! repeated whitespace ignored, `|`-separated lists compared as sets; `"*"` = present with any value); `headers`
//! values may use `{base}`, the source's base URL on the fake server; `file` is relative to the manifest's
//! directory. The first matching route wins, so catch-all routes go last.
//!
//! A body (file or inline) may echo the request: each `{query.<name>}` becomes the decoded value of the request's
//! first `<name>` parameter (empty when absent), escaped for the body's content type (inside a JSON string, or as
//! HTML/XML text). A `|` list is echoed as one string, so an echoing catch-all fits single-value lookups (Wikidata
//! `wbgetentities` with one id).

use std::collections::BTreeMap;
use std::path::Path;

use bytes::Bytes;
use cb_types::SourceId;
use serde::Deserialize;

/// Where each source lives under the fake server, mirroring the shape of its production endpoint
/// (`cb_scholar::Endpoints`): `{lang}` stays a template for Wikipedia and Wikiquote. Gutenberg is a local index, so
/// it has no URL.
pub(super) const MOUNTS: [(SourceId, &str); 14] = [
    (SourceId::OpenAlex, "/openalex"),
    (SourceId::OpenAlexSemantic, "/openalex"),
    (SourceId::Wikipedia, "/wikipedia/{lang}/w/api.php"),
    (SourceId::Sep, "/sep"),
    (SourceId::Iep, "/iep/wp-json/wp/v2"),
    (SourceId::Wikiquote, "/wikiquote/{lang}/w/api.php"),
    (SourceId::Wikidata, "/wikidata/w/api.php"),
    (SourceId::OpenLibrary, "/openlibrary"),
    (SourceId::Crossref, "/crossref"),
    (SourceId::SemanticScholar, "/semantic_scholar/graph/v1"),
    (SourceId::Core, "/core/v3"),
    (SourceId::Doaj, "/doaj/api"),
    (SourceId::Arxiv, "/arxiv/api/query"),
    (SourceId::EuropePmc, "/europepmc/webservices/rest"),
];

/// The parameter that turns an OpenAlex `/works` request into a semantic search.
const SEMANTIC_PARAM: &str = "search.semantic";

/// A request located under a source's base URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Located {
    pub source: SourceId,
    pub lang: Option<String>,
    /// The path below the source's base URL.
    pub rel: String,
    /// The source's base URL path with the language filled in (for `{base}` in headers).
    pub base_path: String,
}

/// Finds the source a request path and query belong to.
pub(super) fn locate(path: &str, query: &[(String, String)]) -> Option<Located> {
    for (source, mount) in MOUNTS {
        if source == SourceId::OpenAlexSemantic {
            continue;
        }
        let found = match mount.split_once("{lang}") {
            Some((before, after)) => path.strip_prefix(before).and_then(|rest| {
                let (lang, rest) = rest.split_once('/')?;
                let tail = format!("/{rest}");
                let rel = strip_mount(&tail, after)?;
                (!lang.is_empty())
                    .then(|| (Some(lang.to_owned()), rel, format!("{before}{lang}{after}")))
            }),
            None => strip_mount(path, mount).map(|rel| (None, rel, mount.to_owned())),
        };
        if let Some((lang, rel, base_path)) = found {
            let source =
                if source == SourceId::OpenAlex && query.iter().any(|(k, _)| k == SEMANTIC_PARAM) {
                    SourceId::OpenAlexSemantic
                } else {
                    source
                };
            return Some(Located {
                source,
                lang,
                rel,
                base_path,
            });
        }
    }
    None
}

/// `path` below `mount` (a whole path segment boundary), or `None`.
fn strip_mount(path: &str, mount: &str) -> Option<String> {
    let rest = path.strip_prefix(mount)?;
    (rest.is_empty() || rest.starts_with('/')).then(|| rest.to_owned())
}

/// Splits a raw query string into decoded `(key, value)` pairs.
pub(super) fn parse_query(raw: &str) -> Vec<(String, String)> {
    raw.split('&')
        .filter(|p| !p.is_empty())
        .map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(k), decode(v))
        })
        .collect()
}

/// `application/x-www-form-urlencoded` decoding: `+` is a space, `%XX` a byte; invalid UTF-8 is replaced.
pub(super) fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h << 4 | l);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// The comparison form of a query value (see the module docs).
pub(super) fn normalize(value: &str) -> String {
    let mut parts: Vec<String> = value
        .split('|')
        .map(|p| {
            p.replace('_', " ")
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    parts.sort();
    parts.join("|")
}

/// One manifest entry as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RouteSpec {
    source: SourceId,
    #[serde(default)]
    path: String,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    query: BTreeMap<String, String>,
    #[serde(default)]
    status: Option<u16>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    content_type: Option<String>,
    #[serde(default)]
    file: Option<String>,
    #[serde(default)]
    body: Option<String>,
    /// Documentation for fixture readers; ignored.
    #[serde(default, rename = "notes")]
    _notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    /// Documentation; ignored.
    #[serde(default, rename = "_comment")]
    _comment: Option<String>,
    routes: Vec<RouteSpec>,
}

/// A loaded route.
#[derive(Clone, Debug)]
pub(super) struct Route {
    pub source: SourceId,
    pub path: String,
    pub lang: Option<String>,
    /// `(key, normalized value or "*")`.
    pub query: Vec<(String, String)>,
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub content_type: String,
    pub body: Bytes,
    /// The body contains `{query.<name>}` placeholders (see [`Route::body_for`]).
    pub template: bool,
}

/// The placeholder prefix of a templated body.
const QUERY_PLACEHOLDER: &str = "{query.";

impl Route {
    /// The body for a request with `query`: `body` itself, or with every `{query.<name>}` replaced by the request's
    /// first `<name>` value (empty when absent), escaped for the content type.
    pub(super) fn body_for(&self, query: &[(String, String)]) -> Bytes {
        if !self.template {
            return self.body.clone();
        }
        let text = String::from_utf8_lossy(&self.body);
        let mut out = String::with_capacity(text.len());
        let mut rest: &str = &text;
        while let Some(at) = rest.find(QUERY_PLACEHOLDER) {
            out.push_str(&rest[..at]);
            let after = &rest[at + QUERY_PLACEHOLDER.len()..];
            let Some(end) = after.find('}') else {
                out.push_str(&rest[at..]);
                rest = "";
                break;
            };
            let name = &after[..end];
            let value = query
                .iter()
                .find(|(k, _)| k == name)
                .map_or("", |(_, v)| v.as_str());
            out.push_str(&escape_for(&self.content_type, value));
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Bytes::from(out)
    }
}

/// `value` escaped for a body of `content_type`: inside a JSON string, as HTML/XML text, or raw.
fn escape_for(content_type: &str, value: &str) -> String {
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("json") {
        let quoted = serde_json::Value::String(value.to_owned()).to_string();
        quoted[1..quoted.len() - 1].to_owned()
    } else if ct.contains("html") || ct.contains("xml") {
        let mut out = String::with_capacity(value.len());
        for c in value.chars() {
            match c {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                c => out.push(c),
            }
        }
        out
    } else {
        value.to_owned()
    }
}

impl Route {
    fn matches(&self, at: &Located, query: &[(String, String)]) -> bool {
        if self.source != at.source {
            return false;
        }
        if let (Some(want), Some(lang)) = (&self.lang, &at.lang)
            && !want.eq_ignore_ascii_case(lang)
        {
            return false;
        }
        let path_ok = match self.path.strip_suffix('*') {
            Some(prefix) => at.rel.starts_with(prefix),
            None => self.path == at.rel,
        };
        path_ok
            && self.query.iter().all(|(key, want)| {
                query
                    .iter()
                    .filter(|(k, _)| k == key)
                    .any(|(_, v)| want == "*" || normalize(v) == *want)
            })
    }
}

/// The first route that matches.
pub(super) fn find<'a>(
    routes: &'a [Route],
    at: &Located,
    query: &[(String, String)],
) -> Option<&'a Route> {
    routes.iter().find(|r| r.matches(at, query))
}

/// The content type a fixture file is served with when its route names none.
fn content_type_for(file: &str) -> &'static str {
    match Path::new(file).extension().and_then(|e| e.to_str()) {
        Some("json") => "application/json; charset=utf-8",
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("xml" | "atom") => "application/atom+xml; charset=utf-8",
        _ => "text/plain; charset=utf-8",
    }
}

/// Loads a manifest and every file it names. Errors name the manifest and the broken route.
pub(super) async fn load_manifest(manifest: &Path) -> Result<Vec<Route>, String> {
    let raw = tokio::fs::read(manifest)
        .await
        .map_err(|e| format!("{}: {e}", manifest.display()))?;
    let parsed: Manifest =
        serde_json::from_slice(&raw).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let dir = manifest.parent().unwrap_or_else(|| Path::new("."));
    let mut routes = Vec::with_capacity(parsed.routes.len());
    for (i, spec) in parsed.routes.into_iter().enumerate() {
        let (body, default_type) = match (&spec.file, spec.body) {
            (Some(file), None) => {
                let path = dir.join(file);
                let bytes = tokio::fs::read(&path).await.map_err(|e| {
                    format!("{} route {i}: {}: {e}", manifest.display(), path.display())
                })?;
                (Bytes::from(bytes), content_type_for(file))
            }
            (None, Some(body)) => (Bytes::from(body), "application/json; charset=utf-8"),
            _ => {
                return Err(format!(
                    "{} route {i}: exactly one of `file` and `body` is required",
                    manifest.display()
                ));
            }
        };
        let template = body
            .windows(QUERY_PLACEHOLDER.len())
            .any(|w| w == QUERY_PLACEHOLDER.as_bytes());
        routes.push(Route {
            template,
            source: spec.source,
            path: spec.path,
            lang: spec.lang,
            query: spec
                .query
                .into_iter()
                .map(|(k, v)| {
                    let v = if v == "*" { v } else { normalize(&v) };
                    (k, v)
                })
                .collect(),
            status: spec.status.unwrap_or(200),
            headers: spec.headers.into_iter().collect(),
            content_type: spec.content_type.unwrap_or_else(|| default_type.to_owned()),
            body,
        });
    }
    Ok(routes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(raw: &str) -> Vec<(String, String)> {
        parse_query(raw)
    }

    #[test]
    fn requests_are_located_by_mount() {
        let at = locate("/openalex/works", &q("search=x")).unwrap();
        assert_eq!(
            (at.source, at.rel.as_str(), at.lang),
            (SourceId::OpenAlex, "/works", None)
        );
        let at = locate("/openalex/works", &q("search.semantic=x")).unwrap();
        assert_eq!(at.source, SourceId::OpenAlexSemantic);
        let at = locate("/wikipedia/de/w/api.php", &[]).unwrap();
        assert_eq!(at.source, SourceId::Wikipedia);
        assert_eq!(at.lang.as_deref(), Some("de"));
        assert_eq!(at.rel, "");
        assert_eq!(at.base_path, "/wikipedia/de/w/api.php");
        let at = locate("/iep/wp-json/wp/v2/posts", &[]).unwrap();
        assert_eq!((at.source, at.rel.as_str()), (SourceId::Iep, "/posts"));
        assert_eq!(
            locate("/openlibrary/search.json", &[]).unwrap().source,
            SourceId::OpenLibrary
        );
        assert!(locate("/openalexx/works", &[]).is_none());
        assert!(locate("/wikipedia//w/api.php", &[]).is_none());
        assert!(locate("/nothing", &[]).is_none());
    }

    #[test]
    fn queries_decode_and_normalize() {
        assert_eq!(
            q("srsearch=%22suffer+more%22&prop=sections%7Cwikitext&x"),
            vec![
                ("srsearch".to_owned(), "\"suffer more\"".to_owned()),
                ("prop".to_owned(), "sections|wikitext".to_owned()),
                ("x".to_owned(), String::new()),
            ]
        );
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz%4"), "%zz%4");
        assert_eq!(decode("caf%C3%A9"), "café");
        assert_eq!(normalize("  Seneca_the   Younger "), "seneca the younger");
        assert_eq!(
            normalize("wikitext|Sections|properties"),
            "properties|sections|wikitext"
        );
    }

    fn templated(content_type: &str, body: &str) -> Route {
        Route {
            source: SourceId::Wikidata,
            path: String::new(),
            lang: None,
            query: Vec::new(),
            status: 200,
            headers: Vec::new(),
            content_type: content_type.to_owned(),
            body: Bytes::from(body.to_owned()),
            template: body.contains(QUERY_PLACEHOLDER),
        }
    }

    #[test]
    fn templated_bodies_echo_escaped_query_values() {
        let json = templated(
            "application/json; charset=utf-8",
            r#"{"entities":{"{query.ids}":{"id":"{query.ids}","missing":""}},"q":"{query.q}"}"#,
        );
        let body = json.body_for(&q("ids=Q42&q=%22a%22+%5Cb"));
        let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["entities"]["Q42"]["id"], "Q42");
        assert_eq!(v["q"], "\"a\" \\b");
        // Absent parameters echo as empty strings.
        let v: serde_json::Value = serde_json::from_slice(&json.body_for(&[])).unwrap();
        assert_eq!(v["entities"][""]["missing"], "");

        let html = templated("text/html", "<p>{query.query}</p>{query.unclosed");
        assert_eq!(
            html.body_for(&q("query=%3Cb%3E%26")),
            Bytes::from_static(b"<p>&lt;b&gt;&amp;</p>{query.unclosed")
        );
        let plain = templated("application/json", "static {\"x\": 1}");
        assert!(!plain.template);
        assert_eq!(plain.body_for(&q("x=1")), plain.body);
    }
}
