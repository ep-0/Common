//! Semantic Scholar Academic Graph (opt-in): requires the user's key (`x-api-key`); keyless requests return 429 (§8.6).
//!
//! Without a key the source answers [`SourceError::Disabled`] and sends nothing (the shared keyless pool is saturated
//! in practice). With one: `GET {semantic_scholar}/paper/search?query=<text>&limit=<n>&fields=..` (relevance search,
//! which also returns TLDRs), the key in the `x-api-key` header, never in the URL or the logs.

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::header::HeaderName;

use super::crossref::get_with_header;
use crate::{Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `limit` upper bound.
const MAX_LIMIT: u32 = 20;
/// The fields requested (`fields=`).
const FIELDS: &str = "title,authors,year,abstract,url,externalIds,citationCount,openAccessPdf,venue,journal,\
                      publicationTypes,tldr";

/// The Semantic Scholar source (`SourceId::SemanticScholar`; opt-in, needs the user's key).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(SemanticScholar {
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

struct SemanticScholar {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let Some(key) = cx
        .keys
        .semantic_scholar_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
    else {
        return Err(SourceError::Disabled);
    };
    let text = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(SourceResponse::default());
    }
    let limit = q.limit.clamp(1, MAX_LIMIT).to_string();
    let url = format!(
        "{}/paper/search",
        cx.endpoints.semantic_scholar.trim_end_matches('/')
    );
    let fetched = get_with_header(
        cx,
        &url,
        &[
            ("query", text.as_str()),
            ("limit", limit.as_str()),
            ("fields", FIELDS),
        ],
        "application/json",
        HeaderName::from_static("x-api-key"),
        key,
    )
    .await?;
    let mut hits = crate::parse::semantic_scholar(&fetched.body)?;
    hits.truncate(usize::try_from(q.limit.clamp(1, MAX_LIMIT)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for SemanticScholar {
    fn id(&self) -> SourceId {
        SourceId::SemanticScholar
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
