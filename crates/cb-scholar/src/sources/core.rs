//! CORE API v3 (opt-in, key): `search/works/` (the trailing slash is required) (§8.6).
//!
//! Without the user's key the source answers [`SourceError::Disabled`] and sends nothing (the keyless quota is 100
//! requests a day, 10 a minute). With one: `GET {core}/search/works/?q=<terms>&limit=<n>`, the key sent as
//! `Authorization: Bearer <key>` (never in the URL or the logs). The query is reduced to plain terms
//! ([`plain_terms`]) because `q` is a Lucene-style query language.
//!
//! [`plain_terms`]: super::crossref::plain_terms

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;
use reqwest::header::AUTHORIZATION;

use super::crossref::{get_with_header, plain_terms};
use crate::{Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `limit` upper bound.
const MAX_LIMIT: u32 = 20;

/// The CORE source (`SourceId::Core`; opt-in, needs the user's key).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Core {
        policy: SourcePolicy {
            min_interval: Duration::from_millis(6000),
            max_concurrency: 1,
            timeout: Duration::from_secs(10),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct Core {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let Some(key) = cx
        .keys
        .core_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
    else {
        return Err(SourceError::Disabled);
    };
    let terms = plain_terms(&q.text);
    if terms.is_empty() {
        return Ok(SourceResponse::default());
    }
    let limit = q.limit.clamp(1, MAX_LIMIT).to_string();
    // The trailing slash matters: without it CORE answers a 301 HTML redirect.
    let url = format!("{}/search/works/", cx.endpoints.core.trim_end_matches('/'));
    let fetched = get_with_header(
        cx,
        &url,
        &[("q", terms.as_str()), ("limit", limit.as_str())],
        "application/json",
        AUTHORIZATION,
        &format!("Bearer {key}"),
    )
    .await?;
    let mut hits = crate::parse::core(&fetched.body)?;
    hits.truncate(usize::try_from(q.limit.clamp(1, MAX_LIMIT)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Core {
    fn id(&self) -> SourceId {
        SourceId::Core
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
