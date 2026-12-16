//! Wikiquote (Action API): phrase search with a keyword fallback, and `action=parse` wikitext for quote provenance
//! (§8.6). Shares the Wikimedia rate gate.
//!
//! [`Source::search`] runs `list=search` (a [`QueryKind::Phrase`] query is sent as an exact `"phrase"`) and returns
//! the matching pages as [`ResourceKind::QuoteSource`] resources. Quote provenance (`ScholarHub::quote_provenance`)
//! additionally fetches pages with the crate-private `fetch_page` (`action=parse&prop=sections|wikitext|properties`,
//! which also yields the page's Wikidata item).

use std::sync::Arc;
use std::time::Duration;

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::{get, get_with, templated, wiki_lang, wiki_page_url};
use crate::parse::WikiquotePage;
use crate::{
    HostGroup, QueryKind, Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse,
};

const MAX_LIMIT: u32 = 10;
/// `action=parse` answers larger than this are refused: the largest recorded author page is about 130 KB, and every
/// page read is searched for the quotation line by line.
const MAX_PAGE_BYTES: usize = 2 * 1024 * 1024;

/// The Wikiquote source (`SourceId::Wikiquote`).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Wikiquote {
        policy: SourcePolicy {
            min_interval: Duration::ZERO,
            max_concurrency: 3,
            timeout: Duration::from_secs(5),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: Some(HostGroup::Wikimedia),
        },
    })
}

struct Wikiquote {
    policy: SourcePolicy,
}

/// The `srsearch` value of a query: phrases are quoted (inner quotation marks removed).
pub(crate) fn srsearch(q: &SourceQuery) -> String {
    let text = q.text.trim();
    match q.kind {
        QueryKind::Phrase => format!("\"{}\"", text.replace('"', " ").trim()),
        QueryKind::Keyword | QueryKind::Semantic | QueryKind::Entity => text.to_owned(),
    }
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    if q.text.trim().is_empty() {
        return Ok(SourceResponse::default());
    }
    let lang = wiki_lang(&q.lang);
    let api = templated(&cx.endpoints.wikiquote, &lang);
    let search = srsearch(q);
    let limit = q.limit.clamp(1, MAX_LIMIT).to_string();
    let params: [(&str, &str); 7] = [
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("list", "search"),
        ("srsearch", &search),
        ("srwhat", "text"),
        ("srlimit", &limit),
    ];
    let fetched = get(cx, &api, &params, "application/json").await?;
    let pages = crate::parse::wikiquote_search(&fetched.body)?;
    let hits = pages
        .into_iter()
        .map(|(title, snippet, index)| Resource {
            id: ResourceId::new(),
            kind: ResourceKind::QuoteSource,
            url: wiki_page_url(&api, &title),
            authors: Vec::new(),
            year: None,
            venue: Some("Wikiquote".to_owned()),
            doi: None,
            oa_url: None,
            snippet: (!snippet.is_empty())
                .then(|| crate::parse::cut_snippet(&snippet, crate::parse::SNIPPET_CHARS)),
            citations: None,
            hits: vec![SourceHit {
                source: SourceId::Wikiquote,
                native_id: title.clone(),
                rank: index,
                query: String::new(),
            }],
            title,
        })
        .collect();
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

/// Fetches one page for provenance: `action=parse&prop=sections|wikitext|properties&redirects=1`. `Ok(None)` when the
/// page does not exist; answers over 2 MiB are refused.
pub(crate) async fn fetch_page(
    cx: &SourceCtx,
    lang: &str,
    title: &str,
) -> Result<Option<WikiquotePage>, SourceError> {
    let api = templated(&cx.endpoints.wikiquote, lang);
    let params: [(&str, &str); 6] = [
        ("action", "parse"),
        ("format", "json"),
        ("formatversion", "2"),
        ("page", title),
        ("prop", "sections|wikitext|properties"),
        ("redirects", "1"),
    ];
    let fetched = get_with(
        cx,
        &api,
        &params,
        "application/json",
        MAX_PAGE_BYTES,
        |_| None,
    )
    .await?;
    crate::parse::wikiquote_page(&fetched.body)
}

/// The public URL of a Wikiquote page on the `lang` wiki of the context's endpoint.
pub(crate) fn page_url(cx: &SourceCtx, lang: &str, title: &str) -> String {
    wiki_page_url(&templated(&cx.endpoints.wikiquote, lang), title)
}

impl Source for Wikiquote {
    fn id(&self) -> SourceId {
        SourceId::Wikiquote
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phrases_are_quoted_once() {
        let q = |text: &str, kind| SourceQuery {
            text: text.into(),
            kind,
            limit: 5,
            lang: "en".into(),
        };
        assert_eq!(
            srsearch(&q(" suffer more often ", QueryKind::Phrase)),
            "\"suffer more often\""
        );
        assert_eq!(srsearch(&q("\"a b\"", QueryKind::Phrase)), "\"a b\"");
        assert_eq!(srsearch(&q("Seneca", QueryKind::Keyword)), "Seneca");
    }
}
