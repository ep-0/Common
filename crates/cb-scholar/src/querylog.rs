//! The "Sent to the internet" query log (DESIGN §4.10, §11 Privacy): every request the hub makes, cached or not.

use cb_types::{EntryId, QueryLogEntry};

/// Receives one record per outgoing (or cache-answered) query. cb-core writes them to `query_log`.
pub trait QueryLogSink: Send + Sync {
    /// Logs one query; `entry` is `None` for searches not tied to an entry.
    fn log(&self, entry: Option<EntryId>, rec: QueryLogEntry);
}
