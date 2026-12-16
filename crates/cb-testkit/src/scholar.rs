//! FakeScholar: serves recorded `testdata/scholar/**` fixtures by source and query, with fault injection.
//! Its behaviour is documented on [`FakeScholar`].

mod routes;

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use cb_types::SourceId;
use futures::FutureExt as _;
use hyper::body::Incoming;
use hyper::header::{HOST, RETRY_AFTER};
use hyper::{Method, Request, StatusCode};

use crate::http::{self, Handler, HandlerResult, Server};
use routes::Route;

/// A running fake scholarly-sources server (one base URL per source). Dropping it stops the server.
///
/// One hyper server on 127.0.0.1:0 hosts every source under its own path, shaped like the production endpoint
/// (`cb_scholar::Endpoints`), so [`FakeScholar::base_urls`] can be fed straight into it:
///
/// | Source | Base URL |
/// |---|---|
/// | OpenAlex, OpenAlexSemantic | `<server>/openalex` (a request with `search.semantic` is OpenAlexSemantic) |
/// | Wikipedia | `<server>/wikipedia/{lang}/w/api.php` (the `{lang}` template is kept) |
/// | Wikiquote | `<server>/wikiquote/{lang}/w/api.php` (the `{lang}` template is kept) |
/// | Wikidata | `<server>/wikidata/w/api.php` |
/// | SEP, IEP | `<server>/sep`, `<server>/iep/wp-json/wp/v2` |
/// | Open Library | `<server>/openlibrary` |
/// | Crossref, Semantic Scholar | `<server>/crossref`, `<server>/semantic_scholar/graph/v1` |
/// | CORE, DOAJ | `<server>/core/v3`, `<server>/doaj/api` |
/// | arXiv, Europe PMC | `<server>/arxiv/api/query`, `<server>/europepmc/webservices/rest` |
///
/// Gutenberg is a local catalog and has no URL. Responses come from `testdata/scholar/manifest.json` (the P0
/// sources) and, when present, `testdata/scholar/optin/manifest.json` (the opt-in sources; owned by their unit; its
/// routes are tried first). A manifest is `{"routes": [..]}`; each route has `source` (a `SourceId` in its serde
/// form, e.g. `open_alex`), `path` below the source's base URL (`""` for the MediaWiki `api.php` endpoints; a trailing
/// `*` matches any rest), optional `lang`, `query` (parameters the request must carry, compared after decoding with
/// `_` read as a space, case and extra whitespace ignored and `|` lists compared as sets; `"*"` = any value),
/// `status` (200), `headers` (`{base}` = the source's base URL on the fake), `content_type` (by file extension) and
/// `file` (relative to the manifest) or an inline `body`. The first matching route wins. Every P0 source has a
/// catch-all route last that answers like the real API does for a query with no results, so an unscripted query
/// yields an empty, well-formed response. A request no route matches gets 404 `text/plain`. Only GET and HEAD are
/// served (anything else: 405).
///
/// Faults apply to every later request for one source: [`Fault::Latency`] delays the response (on tokio's clock;
/// `Latency(ZERO)` removes the delay) and combines with one response fault ([`Fault::RateLimited`]: 429 with
/// `Retry-After`; [`Fault::ServerError`]: 500; [`Fault::Malformed`]: 200 whose body does not parse as the source's
/// format), the last injected one winning. [`FakeScholar::hits`] records every request that reached a source,
/// faulted or not, with the path and query exactly as received.
pub struct FakeScholar {
    server: Server,
    shared: Arc<Shared>,
}

/// State shared by the handle and the request handler.
struct Shared {
    routes: Vec<Route>,
    sources: Mutex<HashMap<SourceId, SourceState>>,
    hits: Mutex<Vec<(SourceId, String)>>,
}

/// Faults and extra headers of one source.
#[derive(Clone, Debug, Default)]
struct SourceState {
    latency: Option<Duration>,
    respond: Option<Fault>,
    headers: Vec<(String, String)>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeScholar {
    /// Binds 127.0.0.1:0 and starts serving the fixtures on the current tokio runtime.
    ///
    /// # Panics
    /// If `testdata/scholar/manifest.json` or a file it names cannot be read, if
    /// `testdata/scholar/optin/manifest.json` exists but does not load (its absence is fine), or if no loopback port
    /// can be bound.
    pub async fn start() -> Self {
        let dir = crate::fixtures::testdata_dir().join("scholar");
        let mut routes = match routes::load_manifest(&dir.join("manifest.json")).await {
            Ok(r) => r,
            Err(e) => panic!("FakeScholar: {e}"),
        };
        let optin = dir.join("optin").join("manifest.json");
        if tokio::fs::try_exists(&optin).await.unwrap_or(false) {
            match routes::load_manifest(&optin).await {
                // The opt-in routes go first: the P0 manifest ends with catch-alls.
                Ok(mut extra) => {
                    extra.append(&mut routes);
                    routes = extra;
                }
                // A broken opt-in manifest fails loudly too: skipping it would turn every opt-in test into a
                // confusing 404 or P0 catch-all.
                Err(e) => panic!("FakeScholar: {e}"),
            }
        }
        let shared = Arc::new(Shared {
            routes,
            sources: Mutex::new(HashMap::new()),
            hits: Mutex::new(Vec::new()),
        });
        let for_handler = Arc::clone(&shared);
        let handler: Handler =
            Arc::new(move |req, _epoch| handle(Arc::clone(&for_handler), req).boxed());
        let server = Server::bind("FakeScholar", handler).await;
        Self { server, shared }
    }

    /// One base URL per source, fed into `cb_scholar::Endpoints` by tests.
    #[must_use]
    pub fn base_urls(&self) -> BTreeMap<SourceId, String> {
        let base = self.server.base_url();
        routes::MOUNTS
            .iter()
            .map(|(source, mount)| (*source, format!("{base}{mount}")))
            .collect()
    }

    /// Applies `fault` to every later request for `source`.
    pub fn inject(&self, source: SourceId, fault: Fault) {
        let mut sources = lock(&self.shared.sources);
        let state = sources.entry(source).or_default();
        match fault {
            Fault::Latency(d) => state.latency = (!d.is_zero()).then_some(d),
            other => state.respond = Some(other),
        }
    }

    /// Every request served so far: (source, path and query).
    #[must_use]
    pub fn hits(&self) -> Vec<(SourceId, String)> {
        lock(&self.shared.hits).clone()
    }

    /// Additive (beyond §4.17): removes every fault injected for `source` (extra headers stay).
    pub fn clear_faults(&self, source: SourceId) {
        let mut sources = lock(&self.shared.sources);
        if let Some(state) = sources.get_mut(&source) {
            state.latency = None;
            state.respond = None;
        }
    }

    /// Additive: adds (or replaces) a header on every later response for `source`, e.g. OpenAlex's
    /// `X-RateLimit-Remaining-USD` for budget tests.
    pub fn set_header(&self, source: SourceId, name: &str, value: &str) {
        let mut sources = lock(&self.shared.sources);
        let headers = &mut sources.entry(source).or_default().headers;
        headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        headers.push((name.to_owned(), value.to_owned()));
    }
}

impl fmt::Debug for FakeScholar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeScholar")
            .field("base_url", &self.server.base_url())
            .field("routes", &self.shared.routes.len())
            .finish_non_exhaustive()
    }
}

/// A fault FakeScholar injects for one source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// HTTP 429 with `Retry-After: <retry_after_s>`.
    RateLimited { retry_after_s: u32 },
    /// HTTP 5xx.
    ServerError,
    /// Delays every response.
    Latency(Duration),
    /// A 200 response whose body does not parse as the source's format. JSON sources get truncated JSON and arXiv
    /// truncated Atom XML. SEP (HTML) gets a well-formed HTML page of the wrong shape (a maintenance page with no
    /// `div.search_results`, no `div.search_total` and no `div.result_listing`), because an HTML parser accepts any
    /// bytes: a SEP parser must treat a page without the results container as an error. The real no-results page
    /// (the fixture `search_empty.html`) still has `div.search_results` with `div.search_total` ("0 documents
    /// found").
    Malformed,
}

/// SEP's [`Fault::Malformed`] body: valid HTML without the search page's structure (no `div.search_results`,
/// `div.search_total` or `div.result_listing`).
const SEP_MAINTENANCE: &str = "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
<title>Temporarily Unavailable (Stanford Encyclopedia of Philosophy)</title></head>\n<body><div id=\"container\">\
<h1>Temporarily Unavailable</h1><p>The site is undergoing scheduled maintenance. Please try again later.</p>\
</div></body></html>\n";

async fn handle(shared: Arc<Shared>, req: Request<Incoming>) -> HandlerResult {
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let raw_query = req.uri().query().unwrap_or_default().to_owned();
    let full = if raw_query.is_empty() {
        path.clone()
    } else {
        format!("{path}?{raw_query}")
    };
    let host = req
        .headers()
        .get(HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("127.0.0.1")
        .to_owned();
    drop(req);

    if method != Method::GET && method != Method::HEAD {
        return Ok(http::full(
            StatusCode::METHOD_NOT_ALLOWED,
            http::TEXT,
            "method not allowed",
        ));
    }
    let query = routes::parse_query(&raw_query);
    let Some(at) = routes::locate(&path, &query) else {
        tracing::warn!("FakeScholar: no source is mounted at {path}");
        return Ok(http::full(
            StatusCode::NOT_FOUND,
            http::TEXT,
            "no source is mounted here",
        ));
    };
    lock(&shared.hits).push((at.source, full.clone()));
    let state = lock(&shared.sources)
        .get(&at.source)
        .cloned()
        .unwrap_or_default();
    if let Some(delay) = state.latency {
        tokio::time::sleep(delay).await;
    }

    let mut resp = match &state.respond {
        Some(Fault::RateLimited { retry_after_s }) => {
            let mut r = http::json_error(StatusCode::TOO_MANY_REQUESTS, "Rate limit exceeded");
            http::set_header(&mut r, RETRY_AFTER.as_str(), &retry_after_s.to_string());
            r
        }
        Some(Fault::ServerError) => http::full(
            StatusCode::INTERNAL_SERVER_ERROR,
            http::TEXT,
            "Internal Server Error",
        ),
        Some(Fault::Malformed) => {
            let (content_type, body) = malformed(at.source);
            http::full(StatusCode::OK, content_type, body)
        }
        Some(Fault::Latency(_)) | None => match routes::find(&shared.routes, &at, &query) {
            Some(route) => {
                let status = StatusCode::from_u16(route.status).unwrap_or(StatusCode::OK);
                let mut r = http::full(status, &route.content_type, route.body_for(&query));
                let base = format!("http://{host}{}", at.base_path);
                for (name, value) in &route.headers {
                    http::set_header(&mut r, name, &value.replace("{base}", &base));
                }
                r
            }
            None => {
                tracing::warn!("FakeScholar: no fixture for {:?} {full}", at.source);
                http::full(
                    StatusCode::NOT_FOUND,
                    http::TEXT,
                    format!("FakeScholar has no fixture for {full}"),
                )
            }
        },
    };
    for (name, value) in &state.headers {
        http::set_header(&mut resp, name, value);
    }
    Ok(resp)
}

/// A 200 body that does not parse as the source's format (see [`Fault::Malformed`]).
fn malformed(source: SourceId) -> (&'static str, Bytes) {
    match source {
        SourceId::Sep => (
            "text/html; charset=utf-8",
            Bytes::from_static(SEP_MAINTENANCE.as_bytes()),
        ),
        SourceId::Arxiv => (
            "application/atom+xml; charset=utf-8",
            Bytes::from_static(
                b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><feed xmlns=\"http://www.w3.org/2005/Atom\"><entry><title>Trunc",
            ),
        ),
        _ => (
            "application/json; charset=utf-8",
            Bytes::from_static(b"{\"results\": [{\"id\": \"W1\", \"display_name\": \"Trunc"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_manifest_loads_and_covers_every_p0_source() {
        let dir = crate::fixtures::testdata_dir().join("scholar");
        let routes = routes::load_manifest(&dir.join("manifest.json"))
            .await
            .unwrap();
        for source in [
            SourceId::OpenAlex,
            SourceId::OpenAlexSemantic,
            SourceId::Wikipedia,
            SourceId::Sep,
            SourceId::Iep,
            SourceId::Wikiquote,
            SourceId::Wikidata,
            SourceId::OpenLibrary,
        ] {
            let n = routes.iter().filter(|r| r.source == source).count();
            assert!(
                n >= 2,
                "{source:?} has {n} fixture routes (a recorded one and an empty one at least)"
            );
        }
        for r in &routes {
            if r.content_type.starts_with("application/json") {
                assert!(
                    serde_json::from_slice::<serde_json::Value>(&r.body).is_ok(),
                    "{:?} {} {:?}: not JSON",
                    r.source,
                    r.path,
                    r.query
                );
            }
        }
    }

    #[tokio::test]
    async fn base_urls_cover_every_networked_source() {
        let fake = FakeScholar::start().await;
        let urls = fake.base_urls();
        assert_eq!(urls.len(), SourceId::ALL.len() - 1);
        assert!(!urls.contains_key(&SourceId::Gutenberg));
        assert!(urls[&SourceId::Wikipedia].ends_with("/wikipedia/{lang}/w/api.php"));
        assert_eq!(urls[&SourceId::OpenAlex], urls[&SourceId::OpenAlexSemantic]);
        assert!(format!("{fake:?}").contains("FakeScholar"));
    }
}
