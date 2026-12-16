//! Internet Encyclopedia of Philosophy (WordPress REST): `/wp/v2/search`, then excerpts by ID (§8.6).
//!
//! Two requests per search: `GET {iep}/search?search=<text>&per_page=<n>&type=post&subtype=post` for the ranking,
//! then `GET {iep}/posts?include=<ids in rank order>&orderby=include&_fields=..` for the excerpts (WordPress orders
//! `/posts` by date unless told otherwise; the parser re-joins on the search order anyway). When the excerpt request
//! fails for any reason but rate limiting, the ranked hits are returned without snippets.

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::get;
use crate::{Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `per_page` upper bound.
const MAX_LIMIT: u32 = 10;

/// The IEP source (`SourceId::Iep`).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Iep {
        policy: SourcePolicy {
            min_interval: Duration::from_millis(1000),
            max_concurrency: 1,
            timeout: Duration::from_secs(6),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct Iep {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let text = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(SourceResponse::default());
    }
    let base = cx.endpoints.iep.trim_end_matches('/');
    let per_page = q.limit.clamp(1, MAX_LIMIT).to_string();
    let search = get(
        cx,
        &format!("{base}/search"),
        &[
            ("search", text.as_str()),
            ("per_page", per_page.as_str()),
            ("type", "post"),
            ("subtype", "post"),
            ("_fields", "id,title,url,type,subtype"),
        ],
        "application/json",
    )
    .await?;
    // The ranking alone first: it names the posts whose excerpts to fetch.
    let ranked = crate::parse::iep(&search.body, b"[]")?;
    if ranked.is_empty() {
        return Ok(SourceResponse::default());
    }
    let ids: Vec<&str> = ranked
        .iter()
        .filter_map(|r| r.hits.first())
        .map(|h| h.native_id.as_str())
        .collect();
    let include = ids.join(",");
    let count = ids.len().to_string();
    let posts = get(
        cx,
        &format!("{base}/posts"),
        &[
            ("include", include.as_str()),
            ("per_page", count.as_str()),
            ("orderby", "include"),
            ("_fields", "id,title,link,excerpt,modified"),
        ],
        "application/json",
    )
    .await;
    let hits = match posts {
        Ok(p) => match crate::parse::iep(&search.body, &p.body) {
            Ok(joined) => joined,
            Err(e) => {
                tracing::debug!(error = %e, "IEP excerpts unreadable; returning the hits without snippets");
                ranked
            }
        },
        Err(e @ SourceError::RateLimited { .. }) => return Err(e),
        Err(e) => {
            tracing::debug!(error = %e, "IEP excerpts unavailable; returning the hits without snippets");
            ranked
        }
    };
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Iep {
    fn id(&self) -> SourceId {
        SourceId::Iep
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
