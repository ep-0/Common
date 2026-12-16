//! `SourceCacheRepo`: the scholarly source cache (normalized `Vec<Resource>` JSON only; raw HTML is never cached) and
//! the per-source daily spend budget (DESIGN §4.4, §5.1, §8.6).

use std::time::Duration;

use cb_types::SourceId;
use rusqlite::{OptionalExtension, params};

use crate::db::{Db, count_u32, enum_str, now, ts, utc_day};
use crate::{Store, StoreError};

/// Source cache and budget repository; obtained from [`Store::cache`].
#[derive(Clone, Copy, Debug)]
pub struct SourceCacheRepo<'a> {
    pub(crate) store: &'a Store,
}

impl SourceCacheRepo<'_> {
    /// The cached body for (source, key) if it has not expired.
    pub async fn get(&self, source: SourceId, key: String) -> Result<Option<Vec<u8>>, StoreError> {
        let source = enum_str(&source)?;
        self.store
            .read(move |conn| {
                let body: Option<String> = conn
                    .prepare_cached(
                        "SELECT body FROM source_cache WHERE source = ?1 AND key = ?2 AND expires_at > ?3",
                    )
                    .and_then(|mut s| s.query_row(params![source, key, ts(now())], |r| r.get(0)).optional())
                    .db()?;
                Ok(body.map(String::into_bytes))
            })
            .await
    }

    /// Caches `body` (a JSON array; the table's CHECK rejects anything else) for `ttl`.
    ///
    /// A body that is not UTF-8 is rejected the same way (`StoreError::Sqlite`), before it reaches the table.
    pub async fn put(
        &self,
        source: SourceId,
        key: String,
        body: Vec<u8>,
        ttl: Duration,
    ) -> Result<(), StoreError> {
        let source = enum_str(&source)?;
        let body = String::from_utf8(body).map_err(|_| {
            StoreError::Sqlite(
                "CHECK constraint failed: source_cache.body must be a UTF-8 JSON array".into(),
            )
        })?;
        self.store
            .write("cache.put", move |tx| {
                let at = now();
                let expires = jiff::SignedDuration::try_from(ttl)
                    .ok()
                    .and_then(|d| at.checked_add(d).ok())
                    .unwrap_or(jiff::Timestamp::MAX);
                tx.execute(
                    "INSERT INTO source_cache(source, key, body, fetched_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(source, key) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at,
                       expires_at = excluded.expires_at",
                    params![source, key, body, ts(at), ts(expires)],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Adds one call's cost to today's spend for `source`, with the remaining budget the source reported.
    ///
    /// "Today" is the UTC day. `remaining_usd: None` keeps the last reported value.
    pub async fn record_spend(
        &self,
        source: SourceId,
        cost_usd: f64,
        remaining_usd: Option<f64>,
    ) -> Result<(), StoreError> {
        let source = enum_str(&source)?;
        let cost = if cost_usd.is_finite() {
            cost_usd.max(0.0)
        } else {
            0.0
        };
        let remaining = remaining_usd.filter(|r| r.is_finite());
        self.store
            .write("cache.record_spend", move |tx| {
                tx.execute(
                    "INSERT INTO source_budget(source, day, spent_usd, remaining_usd, calls) VALUES (?1, ?2, ?3, ?4, 1)
                     ON CONFLICT(source, day) DO UPDATE SET spent_usd = spent_usd + excluded.spent_usd,
                       remaining_usd = COALESCE(excluded.remaining_usd, remaining_usd), calls = calls + 1",
                    params![source, utc_day(now()), cost, remaining],
                )
                .db()?;
                Ok(())
            })
            .await
    }

    /// Today's (spent_usd, remaining_usd) for `source`, or `None` if nothing was spent today.
    pub async fn budget_today(
        &self,
        source: SourceId,
    ) -> Result<Option<(f64, Option<f64>)>, StoreError> {
        let source = enum_str(&source)?;
        self.store
            .read(move |conn| {
                conn.prepare_cached("SELECT spent_usd, remaining_usd FROM source_budget WHERE source = ?1 AND day = ?2")
                    .and_then(|mut s| {
                        s.query_row(params![source, utc_day(now())], |r| Ok((r.get(0)?, r.get(1)?)))
                            .optional()
                    })
                    .db()
            })
            .await
    }

    /// Deletes expired cache rows; returns how many were deleted.
    pub async fn gc(&self) -> Result<u32, StoreError> {
        self.store
            .write("cache.gc", move |tx| {
                let n = tx
                    .execute(
                        "DELETE FROM source_cache WHERE expires_at <= ?1",
                        [ts(now())],
                    )
                    .db()?;
                Ok(count_u32(i64::try_from(n).unwrap_or(i64::MAX)))
            })
            .await
    }
}
