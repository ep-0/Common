//! DOAJ article search (opt-in; 2 requests/s) (§8.6).
//!
//! `GET {doaj}/search/articles/<terms>?pageSize=<n>&page=1`: the query is a path segment in Elasticsearch
//! query-string syntax, so it is reduced to plain terms ([`plain_terms`]) and percent-encoded.
//!
//! [`plain_terms`]: super::crossref::plain_terms

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::crossref::plain_terms;
use super::{get, percent_encode};
use crate::{Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `pageSize` upper bound.
const MAX_LIMIT: u32 = 20;

/// The DOAJ source (`SourceId::Doaj`; opt-in).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Doaj {
        policy: SourcePolicy {
            min_interval: Duration::from_millis(500),
            max_concurrency: 1,
            timeout: Duration::from_secs(10),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct Doaj {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let terms = plain_terms(&q.text);
    if terms.is_empty() {
        return Ok(SourceResponse::default());
    }
    let size = q.limit.clamp(1, MAX_LIMIT).to_string();
    let url = format!(
        "{}/search/articles/{}",
        cx.endpoints.doaj.trim_end_matches('/'),
        percent_encode(&terms)
    );
    let fetched = get(
        cx,
        &url,
        &[("pageSize", size.as_str()), ("page", "1")],
        "application/json",
    )
    .await?;
    let mut hits = crate::parse::doaj(&fetched.body)?;
    hits.truncate(usize::try_from(q.limit.clamp(1, MAX_LIMIT)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Doaj {
    fn id(&self) -> SourceId {
        SourceId::Doaj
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
