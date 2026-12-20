//! `Store`: the handle to one SQLite database, served by a supervised writer thread and a pool of read-only reader
//! threads, connected to async callers by `async_channel` (DESIGN §4.4, §5.1, §6.1). Every repository is a cheap
//! borrowed view of a `Store`.

use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use futures::channel::oneshot;
use rusqlite::{Connection, Transaction};

use crate::StoreError;
use crate::db::{Db, open_connection};
use crate::migrate;
use crate::reader::{self, ReadJob};
use crate::repo::{
    AppMeta, Audit, Catalog, Collections, Dialogues, Docs, Entries, Maintenance, QueryLogRepo,
    Resources, Search, SourceCacheRepo, Stages, Vectors,
};
use crate::writer::{self, AnyBox, WriteOp, WriterCtx};

/// Capacity of the writer and reader channels (§5.1).
const CHANNEL_CAPACITY: usize = 256;

/// Connection and thread options for [`Store::open`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreOptions {
    /// Number of read-only reader threads (`SQLITE_OPEN_READ_ONLY`). Default 2; 0 is treated as 1.
    pub readers: usize,
    /// `PRAGMA busy_timeout`. Default 5 s.
    pub busy_timeout: Duration,
    /// `PRAGMA synchronous=FULL` (captures are precious). Default true; only benchmarks turn it off.
    pub synchronous_full: bool,
}

/// The §5.1 values: 2 readers, `busy_timeout=5000`, `synchronous=FULL`.
impl Default for StoreOptions {
    fn default() -> Self {
        Self {
            readers: 2,
            busy_timeout: Duration::from_millis(5000),
            synchronous_full: true,
        }
    }
}

/// State shared by the handles and the writer thread.
pub(crate) struct Shared {
    /// Set by `close`, by the writer when it closes itself, or when every handle is gone.
    closed: AtomicBool,
    /// Set (with a notify) when the writer thread has closed its connection and exited its loop.
    writer_done: Mutex<bool>,
    writer_done_cv: Condvar,
}

impl Shared {
    fn new() -> Self {
        Self {
            closed: AtomicBool::new(false),
            writer_done: Mutex::new(false),
            writer_done_cv: Condvar::new(),
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub(crate) fn mark_closed(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub(crate) fn mark_writer_done(&self) {
        let mut done = self
            .writer_done
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *done = true;
        self.writer_done_cv.notify_all();
    }

    fn wait_writer_done(&self) {
        let mut done = self
            .writer_done
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while !*done {
            done = self
                .writer_done_cv
                .wait(done)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

struct Inner {
    write_tx: async_channel::Sender<WriteOp>,
    read_tx: async_channel::Sender<ReadJob>,
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Inner {
    /// The blocking part of [`Store::close`]: Close to the writer, wait for its ack (it drains every queued write,
    /// checkpoints and closes), then let the readers finish their queue and join every thread.
    fn shutdown_blocking(&self) {
        self.shared.mark_closed();
        let (ack, ack_rx) = oneshot::channel();
        if self.write_tx.send_blocking(WriteOp::Close { ack }).is_ok() {
            // An Err means the writer dropped the ack while closing for another reason; wait below either way.
            let _ = futures::executor::block_on(ack_rx);
        }
        self.shared.wait_writer_done();
        self.read_tx.close();
        let threads: Vec<JoinHandle<()>> =
            std::mem::take(&mut *self.threads.lock().unwrap_or_else(PoisonError::into_inner));
        for t in threads {
            if t.join().is_err() {
                tracing::error!("a database thread ended with a panic");
            }
        }
    }
}

/// The database handle. Cloning is cheap (the clones share one writer thread and one reader pool); it is
/// `Send + Sync + 'static`, so it can be moved into tokio tasks. Every method that touches the database is async and
/// completes on any executor (the work runs on the store's own threads, never on the caller's runtime).
///
/// The threads stop when [`Store::close`] is called or when the last clone is dropped.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

impl Store {
    /// Opens (or creates) the database at `path`: copies an existing database to `backups\pre-migration-v{N}.sqlite3`
    /// (`VACUUM INTO`) when a migration is due, migrates it to head, then spawns the writer and reader threads.
    /// A database from a newer schema answers [`StoreError::NewerSchema`] (and is not modified). Connection pragmas:
    /// WAL, `synchronous` per `opts`, `foreign_keys=ON`, `busy_timeout`, `temp_store=MEMORY`, `cache_size=-32000`,
    /// and never `mmap_size`.
    /// Blocking (file I/O and migrations): call it off any async runtime's worker threads.
    pub fn open(path: &Path, opts: StoreOptions) -> Result<Store, StoreError> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| {
                StoreError::Sqlite(format!("could not create the data folder: {e}"))
            })?;
        }
        migrate::refuse_newer(path)?;
        let mut conn = open_connection(path, &opts, true).db()?;
        migrate::migrate(&mut conn, path)?;

        let shared = Arc::new(Shared::new());
        let (write_tx, write_rx) = async_channel::bounded(CHANNEL_CAPACITY);
        let (read_tx, read_rx) = async_channel::bounded::<ReadJob>(CHANNEL_CAPACITY);

        let mut readers = Vec::new();
        for _ in 0..opts.readers.max(1) {
            match open_connection(path, &opts, false) {
                Ok(c) => readers.push(c),
                Err(e) => return Err(crate::db::sql_err(e)),
            }
        }

        let mut threads = Vec::new();
        let ctx = WriterCtx {
            path: path.to_path_buf(),
            opts,
            shared: Arc::clone(&shared),
        };
        let writer_thread = std::thread::Builder::new()
            .name("cb-store-writer".into())
            .spawn(move || writer::run(conn, write_rx, ctx))
            .map_err(|e| {
                StoreError::Internal(format!("could not start the database writer: {e}"))
            })?;
        threads.push(writer_thread);
        for (i, rconn) in readers.into_iter().enumerate() {
            let rx = read_rx.clone();
            match std::thread::Builder::new()
                .name(format!("cb-store-reader-{i}"))
                .spawn(move || reader::run(rconn, rx))
            {
                Ok(t) => threads.push(t),
                Err(e) => {
                    write_tx.close();
                    read_tx.close();
                    return Err(StoreError::Internal(format!(
                        "could not start a database reader: {e}"
                    )));
                }
            }
        }
        drop(read_rx);

        Ok(Store {
            inner: Arc::new(Inner {
                write_tx,
                read_tx,
                shared,
                threads: Mutex::new(threads),
            }),
        })
    }

    /// A store in a fresh temporary directory, migrated to head, for dependents' tests (feature `test-util`).
    /// Keep the returned `TempDir` alive for as long as the store is used.
    #[cfg(any(test, feature = "test-util"))]
    pub fn open_temp() -> Result<(Store, tempfile::TempDir), StoreError> {
        let dir = tempfile::Builder::new()
            .prefix("cb-store-")
            .tempdir()
            .map_err(|e| StoreError::Sqlite(format!("could not create a temporary folder: {e}")))?;
        let store = Store::open(
            &dir.path().join("commonbook.sqlite3"),
            StoreOptions::default(),
        )?;
        Ok((store, dir))
    }

    /// Drain-and-ack close: sends Close to the writer, which finishes every queued write, runs a PASSIVE WAL checkpoint,
    /// closes its connection and acks; readers close after in-flight queries. Err(Closed) if `budget` elapses first
    /// (the close still completes in the background). Calling it again after a close returns Ok.
    pub async fn close(&self, budget: Duration) -> Result<(), StoreError> {
        let inner = Arc::clone(&self.inner);
        let (reply, reply_rx) = oneshot::channel::<Result<(), StoreError>>();
        std::thread::Builder::new()
            .name("cb-store-close".into())
            .spawn(move || {
                let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
                let worker = std::thread::Builder::new()
                    .name("cb-store-close-worker".into())
                    .spawn(move || {
                        inner.shutdown_blocking();
                        let _ = done_tx.send(());
                    });
                let result = match worker {
                    Ok(_) => match done_rx.recv_timeout(budget) {
                        Ok(()) => Ok(()),
                        Err(_) => {
                            tracing::warn!(
                                ?budget,
                                "closing the database took longer than its budget"
                            );
                            Err(StoreError::Closed)
                        }
                    },
                    Err(e) => Err(StoreError::Internal(format!(
                        "could not start the close worker: {e}"
                    ))),
                };
                let _ = reply.send(result);
            })
            .map_err(|e| StoreError::Internal(format!("could not start the close thread: {e}")))?;
        reply_rx.await.unwrap_or(Err(StoreError::Closed))
    }

    /// Runs `f` in one write transaction on the writer thread (committed on `Ok`, rolled back on `Err` or panic).
    pub(crate) async fn write<T, F>(&self, label: &'static str, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        let (reply, rx) = oneshot::channel();
        let f: writer::TxFn = Box::new(move |tx| f(tx).map(|v| Box::new(v) as AnyBox));
        self.send(WriteOp::Exec { label, f, reply }, rx).await
    }

    /// Runs `f` on the writer's connection outside a transaction (`VACUUM INTO`, `PRAGMA optimize`).
    pub(crate) async fn write_raw<T, F>(&self, label: &'static str, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let (reply, rx) = oneshot::channel();
        let f: writer::RawFn = Box::new(move |conn| f(conn).map(|v| Box::new(v) as AnyBox));
        self.send(WriteOp::Raw { label, f, reply }, rx).await
    }

    async fn send<T: Send + 'static>(
        &self,
        op: WriteOp,
        rx: oneshot::Receiver<Result<AnyBox, StoreError>>,
    ) -> Result<T, StoreError> {
        if self.inner.shared.is_closed() {
            return Err(StoreError::Closed);
        }
        self.inner
            .write_tx
            .send(op)
            .await
            .map_err(|_| StoreError::Closed)?;
        let any = rx.await.map_err(|_| StoreError::Closed)??;
        any.downcast::<T>()
            .map(|b| *b)
            .map_err(|_| StoreError::Internal("the writer returned an unexpected type".into()))
    }

    /// Runs `f` on a reader thread inside one read transaction (a consistent snapshot).
    pub(crate) async fn read<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
    {
        if self.inner.shared.is_closed() {
            return Err(StoreError::Closed);
        }
        let (tx, rx) = oneshot::channel();
        let job: ReadJob = Box::new(move |conn: &Connection| {
            let result = match conn.unchecked_transaction() {
                Ok(snapshot) => f(&snapshot),
                Err(e) => Err(crate::db::sql_err(e)),
            };
            let _ = tx.send(result);
        });
        self.inner
            .read_tx
            .send(job)
            .await
            .map_err(|_| StoreError::Closed)?;
        rx.await
            .map_err(|_| StoreError::Internal("a database read failed unexpectedly".into()))?
    }

    /// Test only: sends `WriteOp::Panic` (a probe row is written, then the op panics).
    #[cfg(test)]
    pub(crate) async fn test_panic(&self) -> Result<(), StoreError> {
        let (reply, rx) = oneshot::channel();
        self.send::<()>(WriteOp::Panic { reply }, rx).await
    }

    /// Entries, their originals, refinements, analyses, tags, links, cite keys and queries.
    pub fn entries(&self) -> Entries<'_> {
        Entries { store: self }
    }

    /// Scholarly resources attached to entries.
    pub fn resources(&self) -> Resources<'_> {
        Resources { store: self }
    }

    /// Further reading the person wants to get to.
    pub fn reading_list(&self) -> crate::repo::ReadingList<'_> {
        crate::repo::ReadingList { store: self }
    }

    /// The lesson files that were added, and what was made from them.
    pub fn lessons(&self) -> crate::repo::Lessons<'_> {
        crate::repo::Lessons { store: self }
    }

    /// The PDF files that are read beside an essay, and the passages marked in them.
    pub fn books(&self) -> crate::repo::Books<'_> {
        crate::repo::Books { store: self }
    }

    /// Enrichment stage states (the durable job table).
    pub fn stages(&self) -> Stages<'_> {
        Stages { store: self }
    }

    /// Scholarly source cache and per-source daily budget.
    pub fn cache(&self) -> SourceCacheRepo<'_> {
        SourceCacheRepo { store: self }
    }

    /// Embedding vectors.
    pub fn vectors(&self) -> Vectors<'_> {
        Vectors { store: self }
    }

    /// Dialogues and their turns.
    pub fn dialogues(&self) -> Dialogues<'_> {
        Dialogues { store: self }
    }

    /// Library documents, snapshots, the document full-text index and citation (usage) tracking.
    pub fn docs(&self) -> Docs<'_> {
        Docs { store: self }
    }

    /// Full-text search across entries, documents and dialogues.
    pub fn search(&self) -> Search<'_> {
        Search { store: self }
    }

    /// The `llm_audit` ring (last 500 model calls).
    pub fn audit(&self) -> Audit<'_> {
        Audit { store: self }
    }

    /// Backups and `PRAGMA optimize`.
    pub fn maint(&self) -> Maintenance<'_> {
        Maintenance { store: self }
    }

    /// The "Sent to the internet" query log.
    pub fn query_log(&self) -> QueryLogRepo<'_> {
        QueryLogRepo { store: self }
    }

    /// Collections: manual, smart and folios.
    pub fn collections(&self) -> Collections<'_> {
        Collections { store: self }
    }

    /// The offline Project Gutenberg catalog.
    pub fn catalog(&self) -> Catalog<'_> {
        Catalog { store: self }
    }

    /// Small key/value facts that are not settings (`app_meta`).
    pub fn meta(&self) -> AppMeta<'_> {
        AppMeta { store: self }
    }
}
