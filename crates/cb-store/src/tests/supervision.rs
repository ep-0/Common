//! Writer supervision (catch_unwind, restart, close after repeated panics) and drain-and-ack close.

use std::time::Duration;

use futures::FutureExt;

use super::{add, count, store};
use crate::{Store, StoreError, StoreOptions};

#[tokio::test]
async fn a_panicking_write_is_rolled_back_and_the_next_write_succeeds() {
    let (s, _dir) = store();
    let err = s.test_panic().await.expect_err("panics");
    assert!(
        matches!(err, StoreError::Internal(ref m) if m.contains("test_panic")),
        "{err:?}"
    );
    assert_eq!(
        s.meta().get("test.panic_probe".into()).await.expect("get"),
        None,
        "the probe row was rolled back"
    );
    let e = add(&s, "written after the panic").await;
    assert!(s.entries().summary(e.id).await.expect("summary").is_some());
    s.meta().set("k".into(), "v".into()).await.expect("set");
}

#[tokio::test]
async fn six_panics_within_a_minute_close_the_store() {
    let (s, _dir) = store();
    for i in 0..5 {
        assert!(
            matches!(s.test_panic().await, Err(StoreError::Internal(_))),
            "panic {i}"
        );
        // Still serving after each of the first five.
        s.meta()
            .set("alive".into(), i.to_string())
            .await
            .expect("alive");
    }
    assert!(
        matches!(s.test_panic().await, Err(StoreError::Internal(_))),
        "the sixth panic still answers"
    );
    assert_eq!(
        s.meta().set("k".into(), "v".into()).await,
        Err(StoreError::Closed)
    );
    assert_eq!(s.meta().get("k".into()).await, Err(StoreError::Closed));
    s.close(Duration::from_secs(10))
        .await
        .expect("closing a closed store is fine");
}

#[tokio::test]
async fn close_drains_every_queued_write_before_acking() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("commonbook.sqlite3");
    let s = Store::open(&path, StoreOptions::default()).expect("open");
    // Queue 200 writes (each future is polled once, which puts its op on the writer channel), then close.
    let mut pending = Vec::new();
    let mut done = Vec::new();
    for i in 0..200 {
        let st = s.clone();
        let mut fut = Box::pin(async move { st.meta().set(format!("k{i}"), "v".into()).await });
        match (&mut fut).now_or_never() {
            Some(r) => done.push(r),
            None => pending.push(fut),
        }
    }
    s.close(Duration::from_secs(30))
        .await
        .expect("close within budget");
    for f in pending {
        done.push(f.await);
    }
    assert_eq!(done.len(), 200);
    for r in done {
        assert_eq!(r, Ok(()), "a write queued before close failed");
    }
    assert_eq!(
        s.meta().get("k0".into()).await,
        Err(StoreError::Closed),
        "closed after the ack"
    );
    drop(s);
    let s = Store::open(&path, StoreOptions::default()).expect("reopen");
    assert_eq!(
        count(&s, "app_meta").await,
        200,
        "every queued write was committed"
    );
    s.close(Duration::from_secs(10)).await.expect("close");
}

#[tokio::test]
async fn writes_after_close_are_refused() {
    let (s, _dir) = store();
    add(&s, "before close").await;
    s.close(Duration::from_secs(10)).await.expect("close");
    assert_eq!(
        s.entries()
            .create(
                super::capture("late"),
                cb_types::EntryKind::Thought,
                "late".into()
            )
            .await,
        Err(StoreError::Closed)
    );
    assert_eq!(
        s.entries().summary(cb_types::EntryId::new()).await,
        Err(StoreError::Closed)
    );
}
