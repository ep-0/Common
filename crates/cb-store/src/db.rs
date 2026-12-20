//! Shared low-level helpers: connection setup, error mapping, and conversions between domain values and their column
//! representations (ids as 16-byte blobs, timestamps as fixed-width RFC 3339 text, enums as their serde strings, data
//! as JSON).

use std::path::Path;

use jiff::Timestamp;
use rusqlite::types::Type;
use rusqlite::{Connection, OpenFlags, Row};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::{StoreError, StoreOptions};

/// Maps rusqlite results to [`StoreError`].
pub(crate) trait Db<T> {
    fn db(self) -> Result<T, StoreError>;
}

impl<T> Db<T> for rusqlite::Result<T> {
    fn db(self) -> Result<T, StoreError> {
        self.map_err(sql_err)
    }
}

/// Trigger messages that mean "this data cannot be changed" (§5.1 append-only and immutability triggers).
const IMMUTABLE_MARKERS: [&str; 3] = [
    "entry_originals is append-only",
    "originals are removed only by purging a deleted entry",
    "refinements are immutable",
];

/// rusqlite error -> [`StoreError`]: the append-only and immutability triggers become `Immutable`, a value the store
/// cannot decode becomes `Internal`, everything else `Sqlite` (rusqlite's message, which never contains bound values).
pub(crate) fn sql_err(e: rusqlite::Error) -> StoreError {
    let msg = e.to_string();
    if IMMUTABLE_MARKERS.iter().any(|m| msg.contains(m)) {
        return StoreError::Immutable;
    }
    match e {
        rusqlite::Error::FromSqlConversionFailure(..) | rusqlite::Error::InvalidColumnType(..) => {
            StoreError::Internal(msg)
        }
        _ => StoreError::Sqlite(msg),
    }
}

/// Opens and configures a connection (§5.1 pragmas). The writer gets `journal_mode=WAL`, `synchronous` per `opts`
/// and `foreign_keys=ON`; readers are `SQLITE_OPEN_READ_ONLY`. Both get `busy_timeout`, `temp_store=MEMORY` and
/// `cache_size=-32000`. `mmap_size` is never set (it stays SQLite's default, 0): on Windows a mapped WAL database
/// cannot be truncated or backed up reliably and an I/O error in a mapped page becomes an access violation.
pub(crate) fn open_connection(
    path: &Path,
    opts: &StoreOptions,
    writer: bool,
) -> rusqlite::Result<Connection> {
    let flags = if writer {
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_URI
    };
    let conn = Connection::open_with_flags(path, flags)?;
    conn.busy_timeout(opts.busy_timeout)?;
    if writer {
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            tracing::warn!(%mode, "the database did not switch to WAL mode");
        }
        let sync = if opts.synchronous_full {
            "FULL"
        } else {
            "NORMAL"
        };
        conn.pragma_update(None, "synchronous", sync)?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
    }
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "cache_size", -32000)?;
    conn.set_prepared_statement_cache_capacity(64);
    register_functions(&conn)?;
    Ok(conn)
}

/// SQL functions the store's queries use (never the schema: triggers, indexes and views stay plain SQLite, so other
/// tools can still open and write the database).
///
/// `cb_has_terms(text, terms)`: 1 when the Unicode-casefolded `text` contains every newline-separated term of `terms`
/// (already casefolded), else 0; NULL text contains nothing.
fn register_functions(conn: &Connection) -> rusqlite::Result<()> {
    use rusqlite::functions::FunctionFlags;
    conn.create_scalar_function(
        "cb_has_terms",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let text: Option<String> = ctx.get(0)?;
            let terms: String = ctx.get(1)?;
            let Some(text) = text else {
                return Ok(false);
            };
            let folded = text.to_lowercase();
            Ok(terms
                .split('\n')
                .filter(|t| !t.is_empty())
                .all(|t| folded.contains(t)))
        },
    )
}

/// The current time.
pub(crate) fn now() -> Timestamp {
    Timestamp::now()
}

/// A timestamp as stored: RFC 3339 in UTC with exactly nine fractional digits, so text order is time order and a
/// value reads back unchanged.
pub(crate) fn ts(t: Timestamp) -> String {
    format!("{t:.9}")
}

/// Parses a stored timestamp.
pub(crate) fn parse_ts(s: &str) -> Result<Timestamp, StoreError> {
    s.parse::<Timestamp>().map_err(|e| {
        StoreError::Internal(format!("unreadable timestamp {s:?} in the database: {e}"))
    })
}

/// `t` minus `days` whole days (saturating).
pub(crate) fn days_before(t: Timestamp, days: u32) -> Timestamp {
    let secs = i64::from(days) * 86_400;
    t.saturating_sub(jiff::SignedDuration::from_secs(secs))
        .unwrap_or(Timestamp::MIN)
}

/// The UTC calendar day of `t` (`YYYY-MM-DD`), the `source_budget.day` key.
pub(crate) fn utc_day(t: Timestamp) -> String {
    t.strftime("%Y-%m-%d").to_string()
}

/// A typed id <-> its 16-byte blob.
pub(crate) trait IdBlob: Sized {
    fn blob(self) -> [u8; 16];
    fn from_blob(b: [u8; 16]) -> Self;
}

macro_rules! id_blob {
    ($($t:ty),*) => {$(
        impl IdBlob for $t {
            fn blob(self) -> [u8; 16] {
                self.as_uuid().into_bytes()
            }
            fn from_blob(b: [u8; 16]) -> Self {
                <$t>::from_uuid(Uuid::from_bytes(b))
            }
        }
    )*};
}

id_blob!(
    cb_types::EntryId,
    cb_types::RefinementId,
    cb_types::ResourceId,
    cb_types::DialogueId,
    cb_types::TurnId,
    cb_types::DocId,
    cb_types::RunId,
    cb_types::CollectionId,
    cb_types::CuttingId,
    cb_types::BesideId,
    cb_types::BookId,
    cb_types::BookMarkId,
    cb_types::CourseId
);

/// The serde string of a unit enum variant (its database value).
pub(crate) fn enum_str<T: Serialize + ?Sized>(v: &T) -> Result<String, StoreError> {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => Ok(s),
        Ok(other) => Err(StoreError::Internal(format!(
            "expected a unit enum value, got {other}"
        ))),
        Err(e) => Err(StoreError::Internal(format!(
            "could not serialize a value: {e}"
        ))),
    }
}

/// A unit enum variant from its database value.
pub(crate) fn parse_enum<T: DeserializeOwned>(s: &str) -> Result<T, StoreError> {
    serde_json::from_value(serde_json::Value::String(s.to_owned()))
        .map_err(|e| StoreError::Internal(format!("unexpected value {s:?} in the database: {e}")))
}

/// JSON text of a value.
pub(crate) fn to_json<T: Serialize + ?Sized>(v: &T) -> Result<String, StoreError> {
    serde_json::to_string(v)
        .map_err(|e| StoreError::Internal(format!("could not serialize a value: {e}")))
}

/// A value from JSON text.
pub(crate) fn from_json<T: DeserializeOwned>(s: &str) -> Result<T, StoreError> {
    serde_json::from_str(s)
        .map_err(|e| StoreError::Internal(format!("unreadable JSON in the database: {e}")))
}

/// Wraps a conversion failure for use inside rusqlite row closures.
fn conv<T>(i: usize, ty: Type, r: Result<T, StoreError>) -> rusqlite::Result<T> {
    r.map_err(|e| rusqlite::Error::FromSqlConversionFailure(i, ty, Box::new(e)))
}

/// Column `i` as a typed id.
pub(crate) fn get_id<T: IdBlob>(row: &Row<'_>, i: usize) -> rusqlite::Result<T> {
    Ok(T::from_blob(row.get::<_, [u8; 16]>(i)?))
}

/// Column `i` as an optional typed id.
pub(crate) fn get_opt_id<T: IdBlob>(row: &Row<'_>, i: usize) -> rusqlite::Result<Option<T>> {
    Ok(row.get::<_, Option<[u8; 16]>>(i)?.map(T::from_blob))
}

/// Column `i` as a timestamp.
pub(crate) fn get_ts(row: &Row<'_>, i: usize) -> rusqlite::Result<Timestamp> {
    let s: String = row.get(i)?;
    conv(i, Type::Text, parse_ts(&s))
}

/// Column `i` as an optional timestamp.
pub(crate) fn get_opt_ts(row: &Row<'_>, i: usize) -> rusqlite::Result<Option<Timestamp>> {
    match row.get::<_, Option<String>>(i)? {
        Some(s) => conv(i, Type::Text, parse_ts(&s)).map(Some),
        None => Ok(None),
    }
}

/// Column `i` as a unit enum.
pub(crate) fn get_enum<T: DeserializeOwned>(row: &Row<'_>, i: usize) -> rusqlite::Result<T> {
    let s: String = row.get(i)?;
    conv(i, Type::Text, parse_enum(&s))
}

/// Column `i` as an optional unit enum.
pub(crate) fn get_opt_enum<T: DeserializeOwned>(
    row: &Row<'_>,
    i: usize,
) -> rusqlite::Result<Option<T>> {
    match row.get::<_, Option<String>>(i)? {
        Some(s) => conv(i, Type::Text, parse_enum(&s)).map(Some),
        None => Ok(None),
    }
}

/// Column `i` as JSON data.
pub(crate) fn get_json<T: DeserializeOwned>(row: &Row<'_>, i: usize) -> rusqlite::Result<T> {
    let s: String = row.get(i)?;
    conv(i, Type::Text, from_json(&s))
}

/// Column `i` as optional JSON data.
pub(crate) fn get_opt_json<T: DeserializeOwned>(
    row: &Row<'_>,
    i: usize,
) -> rusqlite::Result<Option<T>> {
    match row.get::<_, Option<String>>(i)? {
        Some(s) => conv(i, Type::Text, from_json(&s)).map(Some),
        None => Ok(None),
    }
}

/// Column `i` (an INTEGER) as a `u32`, clamping out-of-range values.
pub(crate) fn get_u32(row: &Row<'_>, i: usize) -> rusqlite::Result<u32> {
    let v: i64 = row.get(i)?;
    Ok(u32::try_from(v.max(0)).unwrap_or(u32::MAX))
}

/// Column `i` (an optional INTEGER) as a `u32`.
pub(crate) fn get_opt_u32(row: &Row<'_>, i: usize) -> rusqlite::Result<Option<u32>> {
    Ok(row
        .get::<_, Option<i64>>(i)?
        .map(|v| u32::try_from(v.max(0)).unwrap_or(u32::MAX)))
}

/// An SQL count as `u32` (saturating).
pub(crate) fn count_u32(v: i64) -> u32 {
    u32::try_from(v.max(0)).unwrap_or(u32::MAX)
}

/// The store's casefold for sort keys and case-insensitive comparisons (Unicode lowercase, trimmed).
pub(crate) fn fold(s: &str) -> String {
    s.trim().to_lowercase()
}

/// A path as stored in `documents.path` (lossy for paths that are not valid Unicode; the same conversion is used for
/// every write and lookup, so such paths still round-trip within the store).
pub(crate) fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_fixed_width_and_round_trip() {
        let t: Timestamp = "2026-12-16T10:00:00Z".parse().expect("ts");
        assert_eq!(ts(t), "2026-12-16T10:00:00.000000000Z");
        let t2: Timestamp = "2026-12-16T10:00:00.5Z".parse().expect("ts");
        assert!(ts(t) < ts(t2), "text order is time order");
        let n = now();
        assert_eq!(parse_ts(&ts(n)).expect("parse"), n);
        assert_eq!(utc_day(t), "2026-12-16");
        assert_eq!(
            days_before(t, 1),
            "2026-12-15T10:00:00Z".parse().expect("ts")
        );
    }

    #[test]
    fn trigger_messages_map_to_immutable() {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(
            "CREATE TABLE t(x); CREATE TRIGGER g BEFORE UPDATE ON t BEGIN SELECT RAISE(ABORT, 'refinements are immutable'); END;
             INSERT INTO t VALUES (1);",
        )
        .expect("setup");
        let err = conn
            .execute("UPDATE t SET x = 2", [])
            .db()
            .expect_err("blocked");
        assert_eq!(err, StoreError::Immutable);
        let err = conn
            .execute("INSERT INTO nope VALUES (1)", [])
            .db()
            .expect_err("no table");
        assert!(matches!(err, StoreError::Sqlite(_)));
    }

    #[test]
    fn enum_strings() {
        assert_eq!(
            enum_str(&cb_types::LinkKind::DerivedFrom).expect("str"),
            "derived_from"
        );
        let k: cb_types::EntryKind = parse_enum("quote").expect("parse");
        assert_eq!(k, cb_types::EntryKind::Quote);
        assert!(parse_enum::<cb_types::EntryKind>("nope").is_err());
    }
}
