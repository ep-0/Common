//! arXiv API (opt-in; science/technology; Atom XML; 1 request per 3 s, one connection) (§8.6).
//!
//! `GET {arxiv}?search_query=<query>&start=0&max_results=<n>&sortBy=relevance&sortOrder=descending`. The query is
//! built from plain terms ([`plain_terms`], at most 8): `all:w1 AND all:w2 ..`, or `all:"w1 w2 .."` for a phrase.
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

/// `max_results` upper bound.
const MAX_LIMIT: u32 = 20;
/// At most this many terms go into one query.
const MAX_TERMS: usize = 8;

/// The arXiv source (`SourceId::Arxiv`; opt-in).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(Arxiv {
        policy: SourcePolicy {
            min_interval: Duration::from_millis(3000),
            max_concurrency: 1,
            timeout: Duration::from_secs(10),
            cost_usd: None,
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct Arxiv {
    policy: SourcePolicy,
}

/// The `search_query` of a query, or `None` when no term is left.
fn search_query(q: &SourceQuery) -> Option<String> {
    let terms = plain_terms(&q.text);
    let words: Vec<&str> = terms.split_whitespace().take(MAX_TERMS).collect();
    if words.is_empty() {
        return None;
    }
    Some(match q.kind {
        QueryKind::Phrase if words.len() > 1 => format!("all:\"{}\"", words.join(" ")),
        _ => words
            .iter()
            .map(|w| format!("all:{w}"))
            .collect::<Vec<_>>()
            .join(" AND "),
    })
}

async fn run(q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
    let Some(query) = search_query(q) else {
        return Ok(SourceResponse::default());
    };
    let max = q.limit.clamp(1, MAX_LIMIT).to_string();
    let fetched = get(
        cx,
        cx.endpoints.arxiv.trim_end_matches('/'),
        &[
            ("search_query", query.as_str()),
            ("start", "0"),
            ("max_results", max.as_str()),
            ("sortBy", "relevance"),
            ("sortOrder", "descending"),
        ],
        "application/atom+xml",
    )
    .await?;
    let atom = String::from_utf8_lossy(&fetched.body);
    let mut hits = crate::parse::arxiv(&atom)?;
    hits.truncate(usize::try_from(q.limit.clamp(1, MAX_LIMIT)).unwrap_or(usize::MAX));
    Ok(SourceResponse {
        hits,
        remaining_budget_usd: None,
    })
}

impl Source for Arxiv {
    fn id(&self) -> SourceId {
        SourceId::Arxiv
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

    fn q(text: &str, kind: QueryKind) -> SourceQuery {
        SourceQuery {
            text: text.into(),
            kind,
            limit: 5,
            lang: "en".into(),
        }
    }

    #[test]
    fn queries() {
        assert_eq!(
            search_query(&q("stoicism virtue", QueryKind::Keyword)).as_deref(),
            Some("all:stoicism AND all:virtue")
        );
        assert_eq!(
            search_query(&q("virtue ethics", QueryKind::Phrase)).as_deref(),
            Some("all:\"virtue ethics\"")
        );
        assert_eq!(
            search_query(&q("ti:x AND (y OR z)", QueryKind::Keyword)).as_deref(),
            Some("all:ti AND all:x AND all:y AND all:z")
        );
        assert_eq!(
            search_query(&q("a b c d e f g h i j", QueryKind::Keyword))
                .unwrap()
                .matches("all:")
                .count(),
            MAX_TERMS
        );
        assert_eq!(search_query(&q(" :: ", QueryKind::Keyword)), None);
    }
}
