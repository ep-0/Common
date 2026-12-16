//! Stanford Encyclopedia of Philosophy: HTML search page scrape (no API); 1 request per 5 s (robots.txt crawl-delay),
//! cached 30 days; title, link and a 300-character snippet only (copyrighted content) (§8.6).
//!
//! One request per search: `GET {sep}/search/searcher.py?query=<text>` (the endpoint verified live; the site's own
//! form posts to `/search/search`, which serves the same page). The 5 s spacing is the hub's [`Pacer`] built from this
//! source's policy (`min_interval` 5 s, `max_concurrency` 1), so it holds across entries and queries.
//!
//! [`Pacer`]: crate::Pacer

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::get;
use crate::{Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse};

/// One search page holds 10 results.
const MAX_LIMIT: u32 = 10;

/// The SEP source (`SourceId::Sep`).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Sep {
        policy: SourcePolicy {
            min_interval: Duration::from_millis(5000),
            max_concurrency: 1,
            timeout: Duration::from_secs(6),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct Sep {
    policy: SourcePolicy,
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let text = q.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Ok(SourceResponse::default());
    }
    let url = format!(
        "{}/search/searcher.py",
        cx.endpoints.sep.trim_end_matches('/')
    );
    let fetched = get(
        cx,
        &url,
        &[("query", text.as_str())],
        "text/html,application/xhtml+xml",
    )
    .await?;
    let html = String::from_utf8_lossy(&fetched.body);
    let mut hits = crate::parse::sep_search(&html)?;
    hits.truncate(usize::try_from(q.limit.clamp(1, MAX_LIMIT)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Sep {
    fn id(&self) -> SourceId {
        SourceId::Sep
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
    use std::sync::Arc;

    use tokio::time::Instant;

    use super::*;
    use crate::Pacer;

    #[test]
    fn policy_is_one_request_per_five_seconds() {
        let p = source().policy();
        assert_eq!(p.min_interval, Duration::from_secs(5));
        assert_eq!(p.max_concurrency, 1);
        assert_eq!(p.timeout, Duration::from_secs(6));
        assert_eq!(p.cache_ttl, Duration::from_secs(30 * 86_400));
        assert_eq!(p.host_group, None);
        assert_eq!(source().id(), SourceId::Sep);
    }

    /// The pacer the hub builds from this policy spaces SEP request starts 5 s apart, also for concurrent callers.
    #[tokio::test(start_paused = true)]
    async fn the_hub_pacer_for_sep_spaces_starts_five_seconds_apart() {
        let p = source().policy();
        let pacer = Arc::new(Pacer::new(p.min_interval, p.max_concurrency));
        let t0 = Instant::now();
        let mut tasks = Vec::new();
        for _ in 0..3 {
            let pacer = Arc::clone(&pacer);
            tasks.push(tokio::spawn(async move {
                let permit = pacer.acquire().await;
                let at = Instant::now() - t0;
                drop(permit);
                at
            }));
        }
        let mut starts = Vec::new();
        for t in tasks {
            starts.push(t.await.unwrap().as_secs());
        }
        starts.sort_unstable();
        assert_eq!(starts, [0, 5, 10]);
    }
}
