//! The reader pool (DESIGN §5.1, §6.1): `StoreOptions::readers` threads, each with one `SQLITE_OPEN_READ_ONLY`
//! connection, serving list, facet and search queries from an `async_channel(256)`, so search-as-you-type never waits
//! behind enrichment writes. Each job runs inside one read transaction (a consistent snapshot); a panicking job is
//! caught and its caller sees `StoreError::Internal`.

use std::panic::{AssertUnwindSafe, catch_unwind};

use async_channel::Receiver;
use rusqlite::Connection;

use crate::writer::panic_message;

/// One read job; it carries its own reply channel.
pub(crate) type ReadJob = Box<dyn FnOnce(&Connection) + Send>;

/// A reader thread's main loop: runs jobs until the channel is closed and drained (in-flight and queued queries
/// finish), then closes its connection.
pub(crate) fn run(conn: Connection, rx: Receiver<ReadJob>) {
    while let Ok(job) = rx.recv_blocking() {
        if let Err(payload) = catch_unwind(AssertUnwindSafe(|| job(&conn))) {
            tracing::error!(panic = %panic_message(payload.as_ref()), "a database read panicked");
        }
    }
    if let Err((_, e)) = conn.close() {
        tracing::warn!(error = %e, "closing a database reader connection failed");
    }
}
