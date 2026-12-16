//! Europe PMC REST (opt-in; psychology; slow, 9 to 33 s, so a 35 s timeout) (§8.6).
//!
//! `GET {europepmc}/search?query=<terms>&format=json&pageSize=<n>&resultType=core` (`core` carries abstracts, the
//! author list and full-text links). The query is reduced to plain terms ([`plain_terms`]); a phrase is quoted.
//!
//! [`plain_terms`]: super::crossref::plain_terms

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::crossref::plain_terms;
use super::get;
use crate::{QueryKind, Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `pageSize` upper bound.
const MAX_LIMIT: u32 = 20;

/// The Europe PMC source (`SourceId::EuropePmc`; opt-in).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(EuropePmc {
        policy: SourcePolicy {
            min_interval: Duration::from_millis(100),
            max_concurrency: 2,
            timeout: Duration::from_secs(35),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct EuropePmc {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let terms = plain_terms(&q.text);
    if terms.is_empty() {
        return Ok(SourceResponse::default());
    }
    let query = if q.kind == QueryKind::Phrase && terms.contains(' ') {
        format!("\"{terms}\"")
    } else {
        terms
    };
    let size = q.limit.clamp(1, MAX_LIMIT).to_string();
    let url = format!("{}/search", cx.endpoints.europepmc.trim_end_matches('/'));
    let fetched = get(
        cx,
        &url,
        &[
            ("query", query.as_str()),
            ("format", "json"),
            ("pageSize", size.as_str()),
            ("resultType", "core"),
        ],
        "application/json",
    )
    .await?;
    let mut hits = crate::parse::europepmc(&fetched.body)?;
    hits.truncate(usize::try_from(q.limit.clamp(1, MAX_LIMIT)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for EuropePmc {
    fn id(&self) -> SourceId {
        SourceId::EuropePmc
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
