//! Wikidata `wbsearchentities`: author normalization (Q-ID and description) for provenance and browsing by author
//! (§8.6). Entity data is cached for a year. Shares the Wikimedia rate gate.
//!
//! `wbsearchentities` carries no dates and no entity type (a name such as "Seneca" also matches a city and a given
//! name), so quote provenance prefers the Q-ID a Wikiquote author page declares (`wikibase_item`) and uses this
//! source only as a fallback.

use std::sync::Arc;
use std::time::Duration;

use cb_types::{Resource, ResourceId, ResourceKind, SourceHit, SourceId};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::{get, wiki_lang};
use crate::{HostGroup, Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

const MAX_LIMIT: u32 = 10;

/// The Wikidata source (`SourceId::Wikidata`).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Wikidata {
        policy: SourcePolicy {
            min_interval: Duration::ZERO,
            max_concurrency: 3,
            timeout: Duration::from_secs(5),
            cost_usd: None,
            cache_ttl: Duration::from_secs(365 * 86_400),
            host_group: Some(HostGroup::Wikimedia),
        },
    })
}

struct Wikidata {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let text = q.text.trim();
    if text.is_empty() {
        return Ok(SourceResponse::default());
    }
    let lang = wiki_lang(&q.lang);
    let limit = q.limit.clamp(1, MAX_LIMIT).to_string();
    let params: [(&str, &str); 7] = [
        ("action", "wbsearchentities"),
        ("format", "json"),
        ("search", text),
        ("language", &lang),
        ("uselang", &lang),
        ("type", "item"),
        ("limit", &limit),
    ];
    let fetched = get(cx, &cx.endpoints.wikidata, &params, "application/json").await?;
    let entities = crate::parse::wikidata_search(&fetched.body)?;
    let hits = entities
        .into_iter()
        .enumerate()
        .map(|(i, (qid, label, description))| Resource {
            id: ResourceId::new(),
            kind: ResourceKind::Reference,
            url: format!("https://www.wikidata.org/wiki/{qid}"),
            title: label,
            authors: Vec::new(),
            year: None,
            venue: Some("Wikidata".to_owned()),
            doi: None,
            oa_url: None,
            snippet: description
                .map(|d| crate::parse::cut_snippet(&d, crate::parse::SNIPPET_CHARS)),
            citations: None,
            hits: vec![SourceHit {
                source: SourceId::Wikidata,
                native_id: qid,
                rank: u32::try_from(i + 1).unwrap_or(u32::MAX),
                query: String::new(),
            }],
        })
        .collect();
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Wikidata {
    fn id(&self) -> SourceId {
        SourceId::Wikidata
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
