//! Wikipedia (the `{lang}` wiki, Action API): `generator=search`, `gsrlimit=5`, 2-sentence extracts, pages sorted by
//! `index` (§8.6). Shares the Wikimedia rate gate.

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::{get, templated, wiki_lang};
use crate::{HostGroup, Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// `gsrlimit` upper bound.
const MAX_LIMIT: u32 = 10;

/// The Wikipedia source (`SourceId::Wikipedia`).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Wikipedia {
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

struct Wikipedia {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let text = q.text.trim();
    if text.is_empty() {
        return Ok(SourceResponse::default());
    }
    let lang = wiki_lang(&q.lang);
    let url = templated(&cx.endpoints.wikipedia, &lang);
    let limit = q.limit.clamp(1, MAX_LIMIT).to_string();
    let params: [(&str, &str); 14] = [
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("generator", "search"),
        ("gsrsearch", text),
        ("gsrlimit", &limit),
        ("gsrnamespace", "0"),
        ("prop", "extracts|info|description"),
        ("exintro", "1"),
        ("explaintext", "1"),
        ("exsentences", "2"),
        ("exlimit", &limit),
        ("inprop", "url"),
        ("redirects", "1"),
    ];
    let fetched = get(cx, &url, &params, "application/json").await?;
    let hits = crate::parse::wikipedia(&fetched.body, &lang)?;
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Wikipedia {
    fn id(&self) -> SourceId {
        SourceId::Wikipedia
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
