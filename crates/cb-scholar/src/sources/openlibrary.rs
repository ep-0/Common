//! Open Library `search.json` for person/work entities and literature, history, religion and philosophy; limit 5
//! (§8.6).
//!
//! `GET {openlibrary}/search.json?q=<text>&limit=<n>&fields=..` with only the fields the parser reads (`isbn` is left
//! out: one work can carry over a hundred). 1 request/s: the unidentified-client rate (the user's email is never put
//! in the User-Agent).

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::get;
use crate::{Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `limit` upper bound.
const MAX_LIMIT: u32 = 20;
/// The fields requested (`fields=`).
const FIELDS: &str =
    "key,title,subtitle,author_name,first_publish_year,edition_count,ebook_access,ia,subject";

/// The Open Library source (`SourceId::OpenLibrary`).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(OpenLibrary {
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

struct OpenLibrary {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let text = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(SourceResponse::default());
    }
    let limit = q.limit.clamp(1, MAX_LIMIT).to_string();
    let url = format!(
        "{}/search.json",
        cx.endpoints.openlibrary.trim_end_matches('/')
    );
    let fetched = get(
        cx,
        &url,
        &[
            ("q", text.as_str()),
            ("limit", limit.as_str()),
            ("fields", FIELDS),
        ],
        "application/json",
    )
    .await?;
    let mut hits = crate::parse::openlibrary(&fetched.body)?;
    hits.truncate(usize::try_from(q.limit.clamp(1, MAX_LIMIT)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for OpenLibrary {
    fn id(&self) -> SourceId {
        SourceId::OpenLibrary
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
