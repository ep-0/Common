//! `AppMeta`: small key/value facts that are not settings (DESIGN §4.4, §5.1).

use rusqlite::{OptionalExtension, params};

use crate::db::{Db, now, ts};
use crate::{Store, StoreError};

/// Small key/value facts that are not settings: active embedding (model, dims), last backup time, one-time notice flags,
/// and MachineFacts (`machine.calibration`, `machine.co_residency`, JSON; written only by cb-core). Obtained from
/// [`Store::meta`].
#[derive(Clone, Copy, Debug)]
pub struct AppMeta<'a> {
    pub(crate) store: &'a Store,
}

impl AppMeta<'_> {
    /// The value stored under `key`, if any.
    pub async fn get(&self, key: String) -> Result<Option<String>, StoreError> {
        self.store
            .read(move |conn| {
                conn.prepare_cached("SELECT value FROM app_meta WHERE key = ?1")
                    .and_then(|mut s| s.query_row([key], |r| r.get(0)).optional())
                    .db()
            })
            .await
    }

    /// Stores (replaces) the value under `key`.
    pub async fn set(&self, key: String, value: String) -> Result<(), StoreError> {
        self.store
            .write("meta.set", move |tx| {
                tx.prepare_cached(
                    "INSERT INTO app_meta(key, value, updated_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                )
                .and_then(|mut s| s.execute(params![key, value, ts(now())]))
                .db()?;
                Ok(())
            })
            .await
    }
}
