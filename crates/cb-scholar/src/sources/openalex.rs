//! OpenAlex works search: keyword search (`SourceId::OpenAlex`) and `search.semantic` (`SourceId::OpenAlexSemantic`, 1
//! request/s); `select=` fields only, `per-page=8`, abstracts rebuilt from `abstract_inverted_index`; budgeted (§8.6).
//!
//! Every response's `X-RateLimit-Remaining-USD` is reported as [`SourceResponse::remaining_budget_usd`] (a value
//! outside 0 to 10,000 USD is ignored); the hub keeps the daily budget. A 429 whose header says less than the floor
//! ($0.005) is left is the budget running out, reported as [`SourceError::BudgetExhausted`] until midnight UTC. A
//! user's API key is sent as `api_key` (never logged: transport errors drop the URL).

use std::sync::Arc;
use std::time::Duration;

use cb_types::SourceId;
use futures::FutureExt as _;
use futures::future::BoxFuture;

use super::{MAX_BODY_BYTES, get_with, header_f64};
use crate::{
    ScholarConfig, Source, SourceCtx, SourceError, SourcePolicy, SourceQuery, SourceResponse,
};

/// The fields requested from both searches (`select=` is a projection of the work object, so semantic search takes the
/// same list). Semantic hits need `authorships` and the abstract as much as keyword hits do: most of them have no DOI,
/// so cb-rank's dedupe falls back to title + first-author surname + year, and the snippet feeds ranking.
const SELECT: &str = "id,doi,display_name,publication_year,cited_by_count,authorships,primary_location,\
                      open_access,abstract_inverted_index,relevance_score,type";
/// `per-page` (§8.6).
const PER_PAGE: u32 = 8;
/// The budget header's name.
const REMAINING_USD: &str = "x-ratelimit-remaining-usd";
/// A reported remaining budget above this many USD is not believed (a keyed daily budget is $1).
const MAX_REMAINING_USD: f64 = 10_000.0;

/// The remaining budget a response reports, if it is a sane amount.
fn remaining_usd(headers: &reqwest::header::HeaderMap) -> Option<f64> {
    header_f64(headers, REMAINING_USD).filter(|r| (0.0..=MAX_REMAINING_USD).contains(r))
}

/// A 429 that reports less than the floor left: the daily budget is spent until midnight UTC.
fn budget_spent(headers: &reqwest::header::HeaderMap) -> Option<SourceError> {
    header_f64(headers, REMAINING_USD)
        .filter(|r| *r < ScholarConfig::OPENALEX_FLOOR_USD)
        .map(|_| SourceError::BudgetExhausted {
            until: crate::budget::next_midnight_utc(jiff::Timestamp::now()),
        })
}

/// The OpenAlex keyword source (`SourceId::OpenAlex`).
#[must_use]
pub fn source() -> Arc<dyn Source> {
    Arc::new(OpenAlex {
        id: SourceId::OpenAlex,
        semantic: false,
        policy: SourcePolicy {
            min_interval: Duration::from_millis(100),
            max_concurrency: 2,
            timeout: Duration::from_secs(6),
            cost_usd: Some(0.001),
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

/// The OpenAlex `search.semantic` source (`SourceId::OpenAlexSemantic`).
#[must_use]
pub fn semantic_source() -> Arc<dyn Source> {
    Arc::new(OpenAlex {
        id: SourceId::OpenAlexSemantic,
        semantic: true,
        policy: SourcePolicy {
            min_interval: Duration::from_millis(1000),
            max_concurrency: 1,
            timeout: Duration::from_secs(6),
            cost_usd: Some(0.001),
            cache_ttl: Duration::from_secs(30 * 86_400),
            host_group: None,
        },
    })
}

struct OpenAlex {
    id: SourceId,
    semantic: bool,
    policy: SourcePolicy,
}

impl OpenAlex {
    async fn run(&self, q: &SourceQuery, cx: &SourceCtx) -> Result<SourceResponse, SourceError> {
        let text = q.text.trim();
        if text.is_empty() {
            return Ok(SourceResponse::default());
        }
        let url = format!("{}/works", cx.endpoints.openalex.trim_end_matches('/'));
        let per_page = q.limit.clamp(1, PER_PAGE).to_string();
        let mut params: Vec<(&str, &str)> = vec![
            (
                if self.semantic {
                    "search.semantic"
                } else {
                    "search"
                },
                text,
            ),
            ("per-page", &per_page),
            ("select", SELECT),
        ];
        if let Some(key) = cx.keys.openalex_key.as_deref().filter(|k| !k.is_empty()) {
            params.push(("api_key", key));
        }
        let fetched = get_with(
            cx,
            &url,
            &params,
            "application/json",
            MAX_BODY_BYTES,
            budget_spent,
        )
        .await?;
        let remaining = remaining_usd(&fetched.headers);
        let mut hits = crate::parse::openalex(&fetched.body)?;
        for r in &mut hits {
            for h in &mut r.hits {
                h.source = self.id;
            }
        }
        Ok(SourceResponse {
            hits,
            remaining_budget_usd: remaining,
        })
    }
}

impl Source for OpenAlex {
    fn id(&self) -> SourceId {
        self.id
    }

    fn policy(&self) -> SourcePolicy {
        self.policy
    }

    fn search<'a>(
        &'a self,
        q: &'a SourceQuery,
        cx: &'a SourceCtx,
    ) -> BoxFuture<'a, Result<SourceResponse, SourceError>> {
        self.run(q, cx).boxed()
    }
}

#[cfg(test)]
mod tests {
    use reqwest::header::{HeaderMap, HeaderValue};

    use super::*;

    fn headers(remaining: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(REMAINING_USD, HeaderValue::from_str(remaining).unwrap());
        h
    }

    #[test]
    fn only_sane_remaining_amounts_are_reported() {
        assert_eq!(remaining_usd(&headers("0.0451")), Some(0.0451));
        assert_eq!(remaining_usd(&headers("0")), Some(0.0));
        assert_eq!(remaining_usd(&headers("-1e300")), None);
        assert_eq!(remaining_usd(&headers("1e300")), None);
        assert_eq!(remaining_usd(&headers("NaN")), None);
        assert_eq!(remaining_usd(&HeaderMap::new()), None);
    }

    #[test]
    fn a_429_below_the_floor_is_a_spent_budget() {
        assert!(matches!(
            budget_spent(&headers("0.0001")),
            Some(SourceError::BudgetExhausted { .. })
        ));
        assert!(matches!(
            budget_spent(&headers("-0.002")),
            Some(SourceError::BudgetExhausted { .. })
        ));
        // Plenty left: an ordinary rate limit.
        assert_eq!(budget_spent(&headers("0.05")), None);
        assert_eq!(budget_spent(&HeaderMap::new()), None);
    }
}
