//! Every scholarly source, one module each (DESIGN §4.10, §8.6).
//!
//! Frozen by scaffold so scholar-core and scholar-sources can work in parallel. Every module exposes
//! `pub fn source() -> Arc<dyn Source>` (openalex.rs also exposes `pub fn semantic_source() -> Arc<dyn Source>` for
//! `SourceId::OpenAlexSemantic`), except gutenberg.rs: `pub fn source(index: Arc<dyn GutenbergIndex>) -> Arc<dyn
//! Source>`. Scaffold's stubs return a source whose `search()` answers `Err(SourceError::Disabled)` (not `todo!()`),
//! so hub tests run before scholar-sources lands.
//!
//! This module also holds the small HTTP helpers the scholar-core sources share (`get`, `Retry-After` parsing, the
//! `{lang}` template and wiki page URLs). They are crate-private.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use reqwest::header::{ACCEPT, HeaderMap, RETRY_AFTER, USER_AGENT};

use crate::breaker::MAX_RETRY_AFTER;
use crate::{GutenbergIndex, Source, SourceCtx, SourceError};

pub mod arxiv;
pub mod core;
pub mod crossref;
pub mod doaj;
pub mod europepmc;
pub mod gutenberg;
pub mod iep;
pub mod openalex;
pub mod openlibrary;
pub mod semantic_scholar;
pub mod sep;
pub mod wikidata;
pub mod wikipedia;
pub mod wikiquote;

/// Complete from scaffold on (owned by scholar-core afterwards): one entry per module above, in `SourceId` order.
/// The Gutenberg source is present only when a catalog index is given.
#[must_use]
pub fn registry(gutenberg: Option<Arc<dyn GutenbergIndex>>) -> Vec<Arc<dyn Source>> {
    let mut all = vec![
        openalex::source(),
        openalex::semantic_source(),
        wikipedia::source(),
        sep::source(),
        iep::source(),
        wikiquote::source(),
        wikidata::source(),
        openlibrary::source(),
    ];
    if let Some(index) = gutenberg {
        all.push(gutenberg::source(index));
    }
    all.extend([
        crossref::source(),
        semantic_scholar::source(),
        core::source(),
        doaj::source(),
        arxiv::source(),
        europepmc::source(),
    ]);
    all
}

/// Responses larger than this are refused (the largest recorded page, a Wikiquote author page, is about 130 KB).
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

/// A successful (2xx) response.
#[derive(Debug)]
pub(crate) struct Fetched {
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// Sends one GET with the context's client and User-Agent, and maps the answer to [`SourceError`]s:
/// HTTP 429 (and 503 with `Retry-After`) become [`SourceError::RateLimited`] with the parsed `Retry-After`; any other
/// non-2xx status becomes [`SourceError::Http`]; transport failures become [`SourceError::Timeout`] (the source did not
/// answer). Bodies over 8 MiB are refused. The hub applies the per-source timeout around the whole call.
pub(crate) async fn get(
    cx: &SourceCtx,
    url: &str,
    query: &[(&str, &str)],
    accept: &str,
) -> Result<Fetched, SourceError> {
    get_with(cx, url, query, accept, MAX_BODY_BYTES, |_| None).await
}

/// [`get`] with its own body cap, and a hook that may turn a 429 (or a 503 with `Retry-After`) into another error
/// from the response headers (OpenAlex reports a spent budget that way).
pub(crate) async fn get_with(
    cx: &SourceCtx,
    url: &str,
    query: &[(&str, &str)],
    accept: &str,
    max_bytes: usize,
    on_limited: impl FnOnce(&HeaderMap) -> Option<SourceError>,
) -> Result<Fetched, SourceError> {
    let mut resp = cx
        .http
        .get(url)
        .query(query)
        .header(USER_AGENT, cx.user_agent.as_str())
        .header(ACCEPT, accept)
        .send()
        .await
        .map_err(map_transport)?;
    let status = resp.status();
    if status.as_u16() == 429
        || (status.as_u16() == 503 && resp.headers().contains_key(RETRY_AFTER))
    {
        if let Some(e) = on_limited(resp.headers()) {
            return Err(e);
        }
        let retry_after = resp
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| parse_retry_after(v, SystemTime::now()));
        return Err(SourceError::RateLimited { retry_after });
    }
    if !status.is_success() {
        return Err(SourceError::Http(status.as_u16()));
    }
    if resp
        .content_length()
        .is_some_and(|n| n > u64::try_from(max_bytes).unwrap_or(u64::MAX))
    {
        return Err(SourceError::Parse("the response is too large".into()));
    }
    let headers = resp.headers().clone();
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(map_transport)? {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return Err(SourceError::Parse("the response is too large".into()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Fetched { headers, body })
}

/// Transport errors. There is no `Network` variant in the frozen [`SourceError`], so a source that cannot be reached
/// reads as "did not answer in time" (`Timeout`); undecodable bodies are `Parse`.
///
/// The URL is dropped from the error first: it carries the query text and, for OpenAlex, the user's `api_key`, and
/// neither may reach a log or an error message.
fn map_transport(e: reqwest::Error) -> SourceError {
    let e = e.without_url();
    if let Some(status) = e.status() {
        return SourceError::Http(status.as_u16());
    }
    if e.is_decode() || e.is_body() {
        return SourceError::Parse(format!("the response could not be read: {e}"));
    }
    if e.is_builder() {
        return SourceError::Parse(format!("the request could not be built: {e}"));
    }
    tracing::debug!(error = %e, "scholarly request failed in transport");
    SourceError::Timeout
}

/// Parses a `Retry-After` value: delay seconds, or an HTTP-date converted once against `now`
/// (`date - now`, zero when the date has passed), capped at a day (`MAX_RETRY_AFTER`; a number too large to parse is
/// capped too). `None` when the value is neither.
pub(crate) fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    if v.bytes().all(|b| b.is_ascii_digit()) {
        let delay = v
            .parse::<u64>()
            .map_or(MAX_RETRY_AFTER, Duration::from_secs);
        return Some(delay.min(MAX_RETRY_AFTER));
    }
    static PARSER: jiff::fmt::rfc2822::DateTimeParser = jiff::fmt::rfc2822::DateTimeParser::new();
    let at = PARSER.parse_timestamp(v).ok()?;
    let now = jiff::Timestamp::try_from(now).ok()?;
    let secs = now.duration_until(at).as_secs_f64();
    Some(if secs.is_finite() && secs > 0.0 {
        Duration::from_secs_f64(secs.min(MAX_RETRY_AFTER.as_secs_f64()))
    } else {
        Duration::ZERO
    })
}

/// The `f64` value of a response header, if present and numeric.
pub(crate) fn header_f64(headers: &HeaderMap, name: &str) -> Option<f64> {
    headers
        .get(name)?
        .to_str()
        .ok()?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// The wiki language of a `SourceQuery::lang` (or `Analysis::language`): the primary subtag, lowercase ASCII letters,
/// 2 or 3 of them; anything else (it may come from model output) falls back to `"en"`, so a crafted value can never
/// change the host of a `{lang}`-templated endpoint.
pub(crate) fn wiki_lang(lang: &str) -> String {
    let primary = lang
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if (2..=3).contains(&primary.len()) && primary.bytes().all(|b| b.is_ascii_lowercase()) {
        primary
    } else {
        "en".to_owned()
    }
}

/// Fills the `{lang}` template of an endpoint with a sanitized language.
pub(crate) fn templated(endpoint: &str, lang: &str) -> String {
    endpoint.replace("{lang}", &wiki_lang(lang))
}

/// The article URL of `title` on the wiki whose Action API is `api` (`https://en.wikiquote.org/w/api.php` ->
/// `https://en.wikiquote.org/wiki/Seneca_the_Younger`).
pub(crate) fn wiki_page_url(api: &str, title: &str) -> String {
    let api = api.trim_end_matches('/');
    let root = api
        .strip_suffix("/w/api.php")
        .or_else(|| api.strip_suffix("/api.php"))
        .unwrap_or(api);
    format!("{root}/wiki/{}", wiki_title_path(title))
}

/// A page title as MediaWiki writes it in a path: spaces as `_`, and characters that would end or corrupt the path
/// percent-encoded.
pub(crate) fn wiki_title_path(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.trim().chars() {
        match c {
            ' ' => out.push('_'),
            '?' | '#' | '%' | '"' | '<' | '>' | '[' | ']' | '{' | '}' | '|' | '\\' | '^' | '`' => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Percent-encodes a URL path segment or query component (RFC 3986 unreserved characters are kept).
pub(crate) fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cb_types::{GutenbergRow, Secrets, SourceId};
    use futures::FutureExt as _;
    use futures::future::{self, BoxFuture};

    use super::*;
    use crate::{Endpoints, QueryKind, SourceCtx, SourceError, SourceQuery};

    struct NoCatalog;

    impl GutenbergIndex for NoCatalog {
        fn search(&self, _terms: String, _limit: u32) -> BoxFuture<'static, Vec<GutenbergRow>> {
            future::ready(Vec::new()).boxed()
        }

        fn is_loaded(&self) -> BoxFuture<'static, bool> {
            future::ready(false).boxed()
        }
    }

    fn ids(sources: &[Arc<dyn Source>]) -> Vec<SourceId> {
        sources.iter().map(|s| s.id()).collect()
    }

    #[test]
    fn registry_without_gutenberg_is_every_other_source_in_order() {
        let expected: Vec<SourceId> = SourceId::ALL
            .into_iter()
            .filter(|s| *s != SourceId::Gutenberg)
            .collect();
        assert_eq!(ids(&registry(None)), expected);
    }

    #[test]
    fn registry_with_gutenberg_is_every_source_in_order() {
        assert_eq!(ids(&registry(Some(Arc::new(NoCatalog)))), SourceId::ALL);
    }

    #[test]
    fn policies_are_sane() {
        for s in registry(Some(Arc::new(NoCatalog))) {
            let p = s.policy();
            assert!(p.max_concurrency >= 1, "{:?}", s.id());
            assert!(!p.timeout.is_zero(), "{:?}", s.id());
            let wikimedia = matches!(
                s.id(),
                SourceId::Wikipedia | SourceId::Wikiquote | SourceId::Wikidata
            );
            assert_eq!(
                p.host_group == Some(crate::HostGroup::Wikimedia),
                wikimedia,
                "{:?}",
                s.id()
            );
        }
    }

    /// Every endpoint points at a closed loopback port, so no request can leave the machine.
    fn unreachable_endpoints() -> Endpoints {
        let dead = String::from("http://127.0.0.1:1");
        Endpoints {
            openalex: dead.clone(),
            wikipedia: dead.clone(),
            wikiquote: dead.clone(),
            wikidata: dead.clone(),
            sep: dead.clone(),
            iep: dead.clone(),
            openlibrary: dead.clone(),
            crossref: dead.clone(),
            semantic_scholar: dead.clone(),
            core: dead.clone(),
            doaj: dead.clone(),
            arxiv: dead.clone(),
            europepmc: dead,
        }
    }

    /// Scaffold acceptance (§13): searching every registered source never panics. Scaffold stubs answer
    /// `SourceError::Disabled`; implemented sources fail against the unreachable endpoints (or, for Gutenberg, find
    /// nothing in the empty catalog).
    #[tokio::test]
    async fn every_source_answers_without_panicking() {
        let cx = SourceCtx {
            http: reqwest::Client::new(),
            endpoints: unreachable_endpoints(),
            keys: Secrets::default(),
            user_agent: "CommonBook/test".into(),
        };
        let q = SourceQuery {
            text: "stoicism virtue".into(),
            kind: QueryKind::Keyword,
            limit: 5,
            lang: "en".into(),
        };
        // Concurrently: on Windows a refused loopback connection takes about 2 s to report.
        let sources = registry(Some(Arc::new(NoCatalog)));
        let answers = future::join_all(sources.iter().map(|s| async {
            let r = tokio::time::timeout(Duration::from_secs(10), s.search(&q, &cx))
                .await
                .unwrap_or(Err(SourceError::Timeout));
            (s.id(), r)
        }))
        .await;
        assert_eq!(answers.len(), SourceId::ALL.len());
        for (id, r) in answers {
            if let Ok(resp) = r {
                assert!(resp.hits.is_empty(), "{id:?} found hits offline");
            }
        }
    }

    #[test]
    fn retry_after_seconds_and_http_dates() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(784_111_777); // Sun, 06 Nov 1994 08:49:37 GMT
        assert_eq!(
            parse_retry_after("120", now),
            Some(Duration::from_secs(120))
        );
        assert_eq!(parse_retry_after(" 0 ", now), Some(Duration::ZERO));
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:50:07 GMT", now),
            Some(Duration::from_secs(30))
        );
        // A date in the past means "now".
        assert_eq!(
            parse_retry_after("Sun, 06 Nov 1994 08:00:00 GMT", now),
            Some(Duration::ZERO)
        );
        assert_eq!(parse_retry_after("soon", now), None);
        assert_eq!(parse_retry_after("", now), None);
        assert_eq!(parse_retry_after("-5", now), None);
        // Absurd values are capped at a day, so no deadline arithmetic can overflow.
        let day = Duration::from_secs(86_400);
        assert_eq!(parse_retry_after("18446744073709551615", now), Some(day));
        assert_eq!(
            parse_retry_after("99999999999999999999999999", now),
            Some(day)
        );
        assert_eq!(
            parse_retry_after("Wed, 01 Jan 3000 00:00:00 GMT", now),
            Some(day)
        );
    }

    #[test]
    fn wiki_lang_never_changes_the_host() {
        assert_eq!(wiki_lang("en"), "en");
        assert_eq!(wiki_lang("de-CH"), "de");
        assert_eq!(wiki_lang("pt_BR"), "pt");
        assert_eq!(wiki_lang("EN"), "en");
        assert_eq!(wiki_lang(""), "en");
        assert_eq!(wiki_lang("evil.example.com/x?"), "en");
        assert_eq!(wiki_lang("e"), "en");
        assert_eq!(
            templated("https://{lang}.wikipedia.org/w/api.php", "attacker.com#"),
            "https://en.wikipedia.org/w/api.php"
        );
    }

    #[test]
    fn page_urls() {
        assert_eq!(
            wiki_page_url("https://en.wikiquote.org/w/api.php", "Seneca the Younger"),
            "https://en.wikiquote.org/wiki/Seneca_the_Younger"
        );
        assert_eq!(
            wiki_page_url("http://127.0.0.1:9/wikiquote/en/w/api.php", "What? #1"),
            "http://127.0.0.1:9/wikiquote/en/wiki/What%3F_%231"
        );
        assert_eq!(
            percent_encode("weakness of will/ä"),
            "weakness%20of%20will%2F%C3%A4"
        );
    }
}
