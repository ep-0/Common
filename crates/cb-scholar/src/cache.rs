//! The normalized result cache and the per-day spend ledger, as seen by the hub (DESIGN §4.10, §8.6 "Cache").

use std::time::Duration;

use cb_types::{Resource, SourceId};
use futures::future::BoxFuture;

/// Normalized result cache and budget ledger. cb-core implements it over `cb_store::SourceCacheRepo`.
pub trait SourceCache: Send + Sync {
    /// Stores NORMALIZED `Vec<Resource>` JSON (never raw HTML), keyed by (source, normalized query + params).
    fn get(&self, source: SourceId, key: String) -> BoxFuture<'static, Option<Vec<Resource>>>;
    /// Caches `hits` for `ttl` (30 days for searches, a year for entity data).
    fn put(
        &self,
        source: SourceId,
        key: String,
        hits: Vec<Resource>,
        ttl: Duration,
    ) -> BoxFuture<'static, ()>;
    /// Records one paid request: its cost and the `X-RateLimit-Remaining-USD` the source reported, per UTC day.
    fn record_spend(
        &self,
        source: SourceId,
        cost: f64,
        remaining: Option<f64>,
    ) -> BoxFuture<'static, ()>;
    /// Today's (UTC) `(spent, remaining)` for `source`, or `None` if nothing was spent today.
    fn budget_today(&self, source: SourceId) -> BoxFuture<'static, Option<(f64, Option<f64>)>>;
}
