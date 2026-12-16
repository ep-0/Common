//! Crossref REST (opt-in): DOI enrichment of the top 5; public pool 1 request/s, concurrency 1; the polite-pool email
//! is sent only if the user typed one (§8.6).
//!
//! A query that is a DOI (`10.1515/..`, `doi:..`, `https://doi.org/..`) is a single-work lookup (`/works/<doi>`; an
//! unknown DOI is an empty answer, not a failure, and only the requested work is kept from the answer); anything else
//! is a bibliographic search (`/works?query.bibliographic=..&rows=..&select=..`).
//!
//! Neither `ScholarConfig` nor `SourceCtx` carries `NetworkSettings::polite_email` yet (a contract-change request is
//! recorded in docs/contracts.md), so requests go to the public pool without a `mailto`.
//!
//! This module also holds the small helpers the opt-in sources share (it is the first of them in `SourceId` order):
//! [`normalize_doi`], [`plain_terms`] and [`get_with_header`] (a GET carrying an API key header, sent with a client
//! of its own that never carries the key to another host).

use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::header::{ACCEPT, HeaderName, HeaderValue, RETRY_AFTER, USER_AGENT};
use reqwest::redirect;

use super::{Fetched, get, parse_retry_after, percent_encode};
use crate::{Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `rows` upper bound.
const MAX_ROWS: u32 = 20;
/// The fields requested from a search (`select=`).
const SELECT: &str = "DOI,title,subtitle,author,issued,abstract,URL,container-title,is-referenced-by-count,type,license";

/// The Crossref source (`SourceId::Crossref`; opt-in).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Crossref {
        policy: SourcePolicy {
            min_interval: Duration::from_millis(1000),
            max_concurrency: 1,
            timeout: Duration::from_secs(10),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct Crossref {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let text = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(SourceResponse::default());
    }
    let base = cx.endpoints.crossref.trim_end_matches('/');
    let hits = if let Some(doi) = normalize_doi(&text) {
        // `normalize_doi` refuses dot-only segments, so the path cannot be resolved out of `/works/<doi>`.
        let path: Vec<String> = doi.split('/').map(percent_encode).collect();
        let url = format!("{base}/works/{}", path.join("/"));
        match get(cx, &url, &[], "application/json").await {
            // Only the requested work counts: any other answer (a work list, another DOI) is not this lookup's
            // result. DOIs compare case-insensitively.
            Ok(fetched) => crate::parse::crossref(&fetched.body)?
                .into_iter()
                .filter(|r| r.doi.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(&doi)))
                .collect(),
            // Crossref answers 404 for a DOI it does not hold (e.g. a DataCite DOI): nothing found, not a failure.
            Err(SourceError::Http(404)) => Vec::new(),
            Err(e) => return Err(e),
        }
    } else {
        let rows = q.limit.clamp(1, MAX_ROWS).to_string();
        let params = [
            ("query.bibliographic", text.as_str()),
            ("rows", rows.as_str()),
            ("select", SELECT),
        ];
        let fetched = get(cx, &format!("{base}/works"), &params, "application/json").await?;
        crate::parse::crossref(&fetched.body)?
    };
    let mut hits = hits;
    hits.truncate(usize::try_from(q.limit.max(1)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Crossref {
    fn id(&self) -> SourceId {
        SourceId::Crossref
    }

    fn policy(&self) -> SourcePolicy {
        self.policy
    }

    fn search<'a>(
        &'a self,
        q: &'a SourceQuery,
        cx: &'a SourceCtx,
    ) -> BoxFuture<'a, Result<SourceResponse, SourceError>> {
        run(q, cx).boxed()
    }
}

// ------------------------------------------------------------------------------------------------------------------
// Helpers shared by the opt-in sources

/// A DOI without its resolver prefix (`https://doi.org/`, `http://dx.doi.org/`, `doi:`), or `None` when `raw` is not
/// a DOI (`10.<registrant>/<suffix>`: the registrant dot-separated digit groups, no whitespace or control
/// characters, and no suffix segment made only of dots).
///
/// The last rule keeps every DOI safe to put in a URL path: a `.` or `..` segment would be resolved away by URL
/// parsing, so `10.1234/..` would turn a `/works/<doi>` lookup (or a `https://doi.org/<doi>` link) into another path.
#[must_use]
pub(crate) fn normalize_doi(raw: &str) -> Option<String> {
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
    let doi = s.get(cut..)?.trim();
    let (prefix, suffix) = doi.split_once('/')?;
    let registrant = prefix.strip_prefix("10.")?;
    let ok = registrant
        .split('.')
        .all(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit()))
        && !suffix.is_empty()
        && !suffix
            .split('/')
            .any(|seg| !seg.is_empty() && seg.bytes().all(|b| b == b'.'))
        && !doi.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then(|| doi.to_owned())
}

/// Free text reduced to plain search terms for sources whose `q` is a query language (Lucene/Elasticsearch syntax:
/// CORE, DOAJ, Europe PMC, arXiv): letters, digits, `-` and `'` kept, every other character a space, boolean
/// operator words dropped, whitespace collapsed. A crafted query can then neither select fields nor build a syntax
/// error.
#[must_use]
pub(crate) fn plain_terms(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '\'' | '\u{2019}') {
                c
            } else {
                ' '
            }
        })
        .collect();
    spaced
        .split_whitespace()
        .map(|w| w.trim_matches(['-', '\'', '\u{2019}']))
        .filter(|w| !w.is_empty() && !matches!(*w, "AND" | "OR" | "NOT" | "ANDNOT"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Responses larger than this are refused (the same cap as `sources::get`).
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

/// At most this many same-origin redirects are followed by the keyed client.
const MAX_KEYED_REDIRECTS: usize = 5;

/// The redirect rule of the keyed client: follow a redirect only to the same origin (same scheme, host and port; an
/// `http` -> `https` upgrade on the same host is allowed), at most [`MAX_KEYED_REDIRECTS`] times. A redirect anywhere
/// else is not followed: the caller gets the 3xx answer, which maps to [`SourceError::Http`].
///
/// reqwest strips `Authorization` on a cross-host redirect but keeps custom headers such as `x-api-key`, so following
/// one would hand the user's key to whichever host the API named.
fn same_origin_only(attempt: redirect::Attempt<'_>) -> redirect::Action {
    let next = attempt.url();
    let same_origin = attempt.previous().last().is_some_and(|prev| {
        prev.host_str() == next.host_str()
            && ((prev.scheme() == next.scheme()
                && prev.port_or_known_default() == next.port_or_known_default())
                || (prev.scheme() == "http"
                    && next.scheme() == "https"
                    && prev.port().is_none()
                    && next.port().is_none()))
    });
    if !same_origin {
        tracing::debug!("a keyed scholarly request was redirected to another origin; not followed");
        attempt.stop()
    } else if attempt.previous().len() > MAX_KEYED_REDIRECTS {
        attempt.error("too many redirects")
    } else {
        attempt.follow()
    }
}

/// The HTTP client for requests that carry the user's API key: the hub's settings (5 s connect timeout, 60 s idle
/// pool), no `Referer` (it would carry the query text) and the [`same_origin_only`] redirect rule. `None` when it
/// cannot be built (logged once).
fn keyed_client() -> Option<&'static reqwest::Client> {
    static KEYED: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    KEYED
        .get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .pool_idle_timeout(Duration::from_secs(60))
                .referer(false)
                .redirect(redirect::Policy::custom(same_origin_only))
                .build()
                .map_err(|e| {
                    let e = e.without_url();
                    tracing::error!(error = %e, "could not build the HTTP client for keyed scholarly sources");
                })
                .ok()
        })
        .as_ref()
}

/// [`get`] with one extra request header, for the sources that take the user's API key in a header
/// (`x-api-key` for Semantic Scholar, `Authorization: Bearer ..` for CORE). The value is marked sensitive and never
/// logged; a value that cannot be sent as a header (control characters) answers [`SourceError::Disabled`] without a
/// request.
///
/// The request goes through [`keyed_client`], not the context's shared client: no `Referer`, and redirects are
/// followed only within the same origin, so the key never reaches another host (a cross-origin redirect is answered
/// as [`SourceError::Http`] with the 3xx status). The context's endpoints, User-Agent and keys are used as given.
/// Status mapping is otherwise that of [`get`]: 429 (and 503 with `Retry-After`) -> `RateLimited`, other non-2xx ->
/// `Http`, transport failures -> `Timeout`.
pub(crate) async fn get_with_header(
    cx: &SourceCtx,
    url: &str,
    query: &[(&str, &str)],
    accept: &str,
    name: HeaderName,
    value: &str,
) -> Result<Fetched, SourceError> {
    let Ok(mut value) = HeaderValue::from_str(value) else {
        tracing::warn!(header = %name, "the API key cannot be sent (it has invalid characters); source skipped");
        return Err(SourceError::Disabled);
    };
    value.set_sensitive(true);
    let Some(http) = keyed_client() else {
        return Err(SourceError::Disabled);
    };
    let mut resp = http
        .get(url)
        .query(query)
        .header(USER_AGENT, cx.user_agent.as_str())
        .header(ACCEPT, accept)
        .header(name, value)
        .send()
        .await
        .map_err(map_transport)?;
    let status = resp.status();
    if status.as_u16() == 429
        || (status.as_u16() == 503 && resp.headers().contains_key(RETRY_AFTER))
    {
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
        .is_some_and(|n| n > MAX_BODY_BYTES as u64)
    {
        return Err(SourceError::Parse("the response is too large".into()));
    }
    let headers = resp.headers().clone();
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(map_transport)? {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(SourceError::Parse("the response is too large".into()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Fetched { headers, body })
}

/// Transport errors, as `sources::get` maps them. The URL is dropped from the error first: it carries the query
/// text, which may reach neither a log nor an error message (§11).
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dois() {
        assert_eq!(
            normalize_doi("https://doi.org/10.1/X"),
            Some("10.1/X".into())
        );
        assert_eq!(
            normalize_doi("doi:10.1515/9781400822447-007"),
            Some("10.1515/9781400822447-007".into())
        );
        assert_eq!(
            normalize_doi("HTTP://DX.DOI.ORG/10.2/y"),
            Some("10.2/y".into())
        );
        assert_eq!(
            normalize_doi("10.1000.10/abc(1)"),
            Some("10.1000.10/abc(1)".into())
        );
        assert_eq!(normalize_doi("10.1234"), None);
        assert_eq!(normalize_doi("10./x"), None);
        assert_eq!(normalize_doi("10.12/"), None);
        assert_eq!(normalize_doi("11.1/x"), None);
        assert_eq!(normalize_doi("10.1/a b"), None);
        assert_eq!(normalize_doi("stoicism virtue"), None);
        assert_eq!(normalize_doi(""), None);
        // Registrants are dot-separated digit groups.
        assert_eq!(normalize_doi("10../x"), None);
        assert_eq!(normalize_doi("10.1./x"), None);
        assert_eq!(normalize_doi("10.1a/x"), None);
        // A dot-only suffix segment would be resolved away in a URL path.
        for escaping in [
            "10.1234/..",
            "10.1234/.",
            "10.1/../../members",
            "10.1/a/./b",
            "10.1/a/...",
            "doi:10.1/..",
        ] {
            assert_eq!(normalize_doi(escaping), None, "{escaping}");
        }
        // Dots inside a segment, and empty segments, are fine.
        assert_eq!(normalize_doi("10.1/a..b"), Some("10.1/a..b".into()));
        assert_eq!(normalize_doi("10.1/.a"), Some("10.1/.a".into()));
        assert_eq!(normalize_doi("10.1/a//b"), Some("10.1/a//b".into()));
    }

    #[test]
    fn plain_terms_strip_query_syntax() {
        assert_eq!(plain_terms("stoicism virtue"), "stoicism virtue");
        assert_eq!(
            plain_terms("title:\"virtue\" AND (author:x OR y)* -z"),
            "title virtue author x y z"
        );
        assert_eq!(
            plain_terms("weakness-of-will Plato's"),
            "weakness-of-will Plato's"
        );
        assert_eq!(plain_terms("Sénèque stoïcisme"), "Sénèque stoïcisme");
        assert_eq!(plain_terms("  ::  "), "");
    }
}
