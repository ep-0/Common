//! The writer thread (DESIGN §5.1, §6.1, §11): the only read-write connection. It receives `WriteOp` messages on a
//! bounded `async_channel(256)`, each with a oneshot reply, and runs each op inside `catch_unwind`: a panic rolls the
//! transaction back, answers `StoreError::Internal`, re-opens the connection and continues; more than 5 panics within
//! a minute close the store (`StoreError::Closed`). `WriteOp::Close { ack }` is the drain-and-ack close (finish queued
//! ops, `PRAGMA wal_checkpoint(PASSIVE)`, close, ack). Tests add `WriteOp::Panic`.

use std::any::Any;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use futures::channel::oneshot;
use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::db::{Db, open_connection};
use crate::store::Shared;
use crate::{StoreError, StoreOptions};

/// A type-erased op result (the caller downcasts it to the type it asked for).
pub(crate) type AnyBox = Box<dyn Any + Send>;
/// The reply channel of one op.
pub(crate) type Reply = oneshot::Sender<Result<AnyBox, StoreError>>;
/// Work run inside one IMMEDIATE transaction (committed on `Ok`, rolled back on `Err` or panic).
pub(crate) type TxFn = Box<dyn FnOnce(&Transaction<'_>) -> Result<AnyBox, StoreError> + Send>;
/// Work run on the raw connection outside any transaction (`VACUUM INTO`, `PRAGMA optimize`).
pub(crate) type RawFn = Box<dyn FnOnce(&mut Connection) -> Result<AnyBox, StoreError> + Send>;

/// Panics tolerated within [`PANIC_WINDOW`] before the store closes itself.
const MAX_PANICS: usize = 5;
const PANIC_WINDOW: Duration = Duration::from_secs(60);

/// One message to the writer thread.
pub(crate) enum WriteOp {
    /// Runs `f` in one transaction.
    Exec {
        label: &'static str,
        f: TxFn,
        reply: Reply,
    },
    /// Runs `f` on the connection outside a transaction.
    Raw {
        label: &'static str,
        f: RawFn,
        reply: Reply,
    },
    /// Drain-and-ack close.
    Close { ack: oneshot::Sender<()> },
    /// Test only: writes a probe row inside a transaction, then panics.
    #[cfg(test)]
    Panic { reply: Reply },
}

/// What the writer thread needs besides its connection.
pub(crate) struct WriterCtx {
    pub(crate) path: PathBuf,
    pub(crate) opts: StoreOptions,
    pub(crate) shared: Arc<Shared>,
}

/// The writer thread's main loop. Returns when the store is closed (Close, too many panics, or every handle dropped).
pub(crate) fn run(conn: Connection, rx: Receiver<WriteOp>, ctx: WriterCtx) {
    let mut writer = Writer {
        conn: Some(conn),
        panics: VecDeque::new(),
        ctx,
    };
    while let Ok(op) = rx.recv_blocking() {
        match op {
            WriteOp::Exec { label, f, reply } => {
                let outcome = writer.with_conn(|conn| in_transaction(conn, f));
                if !writer.finish(label, outcome, reply) {
                    break;
                }
            }
            WriteOp::Raw { label, f, reply } => {
                let outcome = writer.with_conn(f);
                if !writer.finish(label, outcome, reply) {
                    break;
                }
            }
            #[cfg(test)]
            WriteOp::Panic { reply } => {
                let outcome = writer.with_conn(|conn| {
                    in_transaction(
                        conn,
                        Box::new(|tx| {
                            tx.execute(
                                "INSERT INTO app_meta(key, value, updated_at) VALUES ('test.panic_probe', 'x', 'x')",
                                [],
                            )
                            .db()?;
                            panic!("test-only WriteOp::Panic");
                        }),
                    )
                });
                if !writer.finish("test_panic", outcome, reply) {
                    break;
                }
            }
            WriteOp::Close { ack } => {
                writer.ctx.shared.mark_closed();
                rx.close();
                drain(&rx);
                writer.close_connection();
                let _ = ack.send(());
                writer.ctx.shared.mark_writer_done();
                return;
            }
        }
    }
    // Every handle was dropped, or the store closed itself after repeated panics.
    writer.ctx.shared.mark_closed();
    rx.close();
    drain(&rx);
    writer.close_connection();
    writer.ctx.shared.mark_writer_done();
}

/// Answers every op still queued with `Closed` (acking a racing Close).
fn drain(rx: &Receiver<WriteOp>) {
    while let Ok(op) = rx.try_recv() {
        match op {
            WriteOp::Exec { reply, .. } | WriteOp::Raw { reply, .. } => {
                let _ = reply.send(Err(StoreError::Closed));
            }
            #[cfg(test)]
            WriteOp::Panic { reply } => {
                let _ = reply.send(Err(StoreError::Closed));
            }
            WriteOp::Close { ack } => {
                let _ = ack.send(());
            }
        }
    }
}

fn in_transaction(conn: &mut Connection, f: TxFn) -> Result<AnyBox, StoreError> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .db()?;
    let out = f(&tx)?;
    tx.commit().db()?;
    Ok(out)
}

type Outcome = Result<Result<AnyBox, StoreError>, Box<dyn Any + Send>>;

struct Writer {
    conn: Option<Connection>,
    panics: VecDeque<Instant>,
    ctx: WriterCtx,
}

impl Writer {
    /// Runs `f` on the connection, catching a panic (`Err(payload)`).
    fn with_conn<F>(&mut self, f: F) -> Outcome
    where
        F: FnOnce(&mut Connection) -> Result<AnyBox, StoreError>,
    {
        match self.conn.as_mut() {
            Some(conn) => catch_unwind(AssertUnwindSafe(|| f(conn))),
            None => Ok(Err(StoreError::Closed)),
        }
    }

    /// Sends the reply; after a panic, records it and re-opens the connection. Returns false when the store must
    /// close.
    fn finish(&mut self, label: &'static str, outcome: Outcome, reply: Reply) -> bool {
        match outcome {
            Ok(result) => {
                let _ = reply.send(result);
                true
            }
            Err(payload) => {
                let msg = panic_message(payload.as_ref());
                tracing::error!(
                    op = label,
                    panic = %msg,
                    "the database writer panicked; the transaction was rolled back"
                );
                let _ = reply.send(Err(StoreError::Internal(format!(
                    "the database writer failed while handling {label}: {msg}"
                ))));
                self.after_panic()
            }
        }
    }

    fn after_panic(&mut self) -> bool {
        let now = Instant::now();
        self.panics.push_back(now);
        while self
            .panics
            .front()
            .is_some_and(|t| now.duration_since(*t) > PANIC_WINDOW)
        {
            self.panics.pop_front();
        }
        if self.panics.len() > MAX_PANICS {
            tracing::error!(
                panics = self.panics.len(),
                "the database writer panicked more than {MAX_PANICS} times within a minute; closing the store"
            );
            return false;
        }
        // The panicking op's transaction was rolled back when it unwound; start again from a fresh connection.
        self.close_connection();
        match open_connection(&self.ctx.path, &self.ctx.opts, true) {
            Ok(conn) => {
                self.conn = Some(conn);
                true
            }
            Err(e) => {
                tracing::error!(error = %e, "the database writer could not re-open its connection; closing the store");
                false
            }
        }
    }

    /// PASSIVE WAL checkpoint, then close.
    fn close_connection(&mut self) {
        if let Some(conn) = self.conn.take() {
            if let Err(e) = conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(())) {
                tracing::warn!(error = %e, "WAL checkpoint at close failed");
            }
            if let Err((_, e)) = conn.close() {
                tracing::warn!(error = %e, "closing the database writer connection failed");
            }
        }
    }
}

/// The text of a panic payload.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_owned()
    }
}
