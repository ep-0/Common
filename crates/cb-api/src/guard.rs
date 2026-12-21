//! Panic classification shared by core and UI (both depend on cb-api).
//!
//! The panic hook (cb-core) fires the KillSwitch only for a panic that will end the process: one on the registered
//! gpui main thread outside any guarded scope. Every other panic is logged; the process, the
//! KillSwitch and the owned server stay as they are (§6.4 Tier 3).
//!
//! Everything here is lock-free and never sleeps, so the panic hook can call it from any thread, including one that
//! panicked in the middle of other work.

use std::any::Any;
use std::cell::Cell;
use std::future::Future;
use std::panic::{self, AssertUnwindSafe};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;

/// Source-path prefixes of panics that a dependency catches itself (gpui-base wraps `markdown::to_mdast` in
/// `catch_unwind`). A panic location with a path component starting with one of these is recoverable. Re-checked
/// whenever gpui-kit is upgraded (§12 panic tests).
pub const CAUGHT_UPSTREAM: &[&str] = &["markdown-1."];

thread_local! {
    /// True only on the thread that first called `register_main_thread`.
    static IS_MAIN: Cell<bool> = const { Cell::new(false) };
    /// Nesting depth of guarded scopes on this thread.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

/// Set once by the first `register_main_thread` call; later calls (from any thread) are ignored.
static MAIN_REGISTERED: AtomicBool = AtomicBool::new(false);

/// Marks the calling thread as the gpui main thread. The first statement of `main()`; only the first call counts.
pub fn register_main_thread() {
    if MAIN_REGISTERED
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        // Ignoring AccessError: a const-initialized Cell has no destructor, so it is always accessible.
        let _ = IS_MAIN.try_with(|m| m.set(true));
    }
}

/// True on the thread registered by [`register_main_thread`].
#[must_use]
pub fn is_main_thread() -> bool {
    IS_MAIN.try_with(Cell::get).unwrap_or(false)
}

/// True while the calling thread runs inside [`guarded_call`] or a poll of a [`guarded`] future (depth > 0).
#[must_use]
pub fn in_guarded_scope() -> bool {
    DEPTH.try_with(Cell::get).unwrap_or(0) > 0
}

/// Raises this thread's guarded depth for its lifetime (also lowered when a panic unwinds through it).
struct DepthGuard;

impl DepthGuard {
    fn enter() -> Self {
        let _ = DEPTH.try_with(|d| d.set(d.get().saturating_add(1)));
        Self
    }
}

impl Drop for DepthGuard {
    fn drop(&mut self) {
        let _ = DEPTH.try_with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// Runs `f`, catching a panic. The depth counter is raised while `f` runs, so the panic hook classifies a panic in
/// it as recoverable. `Err` carries the panic message.
pub fn guarded_call<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    let _depth = DepthGuard::enter();
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| panic_message(&*payload))
}

/// Wraps a future so that each poll runs inside a guarded scope and a panic in any poll completes the future with
/// `Err(panic message)` instead of unwinding into the executor. Every task cb-core and cb-ui-kit spawn uses it.
///
/// (Written as an `async fn`; to callers this is exactly §4.16's
/// `fn guarded<F: Future>(f: F) -> impl Future<Output = Result<F::Output, String>>`, `Send` whenever `F` is.)
pub async fn guarded<F: Future>(f: F) -> Result<F::Output, String> {
    let mut f = pin!(f);
    std::future::poll_fn(move |cx| {
        let _depth = DepthGuard::enter();
        match panic::catch_unwind(AssertUnwindSafe(|| f.as_mut().poll(cx))) {
            Ok(Poll::Ready(out)) => Poll::Ready(Ok(out)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(payload) => Poll::Ready(Err(panic_message(&*payload))),
        }
    })
    .await
}

/// The hook's decision: main thread && `!in_guarded_scope()` && location not under [`CAUGHT_UPSTREAM`].
#[must_use]
pub fn is_fatal(location_file: &str) -> bool {
    fatal_decision(is_main_thread(), in_guarded_scope(), location_file)
}

fn fatal_decision(on_main: bool, guarded: bool, location_file: &str) -> bool {
    on_main && !guarded && !caught_upstream(location_file)
}

/// True when a path component of `location_file` starts with a [`CAUGHT_UPSTREAM`] prefix (either separator).
fn caught_upstream(location_file: &str) -> bool {
    location_file.split(['/', '\\']).any(|component| {
        CAUGHT_UPSTREAM
            .iter()
            .any(|prefix| component.starts_with(prefix))
    })
}

/// The message of a panic payload (`panic!` with a literal or a format string), or a placeholder.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic with a non-string payload".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use futures::executor::block_on;

    use super::*;

    const OURS: &str = r"crates\cb-core\src\lib.rs";
    const MARKDOWN_WIN: &str = r"C:\Users\u\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\markdown-1.0.0\src\to_mdast.rs";
    const MARKDOWN_UNIX: &str =
        "/home/u/.cargo/registry/src/index.crates.io-x/markdown-1.0.0-alpha.24/src/lib.rs";

    /// The §12 table. The only test that registers a main thread (the registration is process-wide and first-wins).
    #[test]
    fn is_fatal_table() {
        register_main_thread();
        assert!(is_main_thread());

        // Main thread, unguarded, ordinary location: fatal.
        assert!(is_fatal(OURS));
        // Inside guarded_call: not fatal.
        assert_eq!(guarded_call(|| is_fatal(OURS)), Ok(false));
        // Inside a guarded future's poll: not fatal.
        assert_eq!(block_on(guarded(async { is_fatal(OURS) })), Ok(false));
        // Under a CAUGHT_UPSTREAM prefix, either separator: not fatal.
        assert!(!is_fatal(MARKDOWN_WIN));
        assert!(!is_fatal(MARKDOWN_UNIX));
        // Back outside every guard: fatal again.
        assert!(is_fatal(OURS));

        // Any non-main thread: not fatal, and a second registration from it is ignored.
        let other = thread::spawn(|| {
            let before = (is_main_thread(), is_fatal(OURS));
            register_main_thread();
            (before, is_main_thread())
        })
        .join()
        .expect("other thread");
        assert_eq!(other, ((false, false), false));
        assert!(is_main_thread());
    }

    #[test]
    fn decision_table() {
        assert!(fatal_decision(true, false, OURS));
        assert!(!fatal_decision(true, true, OURS));
        assert!(!fatal_decision(false, false, OURS));
        assert!(!fatal_decision(true, false, MARKDOWN_WIN));
        assert!(!fatal_decision(true, false, MARKDOWN_UNIX));
        // A crate whose name merely contains the prefix is not caught upstream.
        assert!(fatal_decision(
            true,
            false,
            "/r/src/pulldown-markdown-1.2/src/lib.rs"
        ));
        assert!(fatal_decision(
            true,
            false,
            "/r/src/markdown-2.0.0/src/lib.rs"
        ));
    }

    #[test]
    fn guarded_call_catches_and_restores_depth() {
        assert!(!in_guarded_scope());
        assert_eq!(guarded_call(in_guarded_scope), Ok(true));
        assert_eq!(
            guarded_call(|| guarded_call(in_guarded_scope)),
            Ok(Ok(true))
        );

        let literal = guarded_call(|| -> u8 { panic!("literal payload") });
        assert_eq!(literal, Err("literal payload".to_owned()));
        let formatted = guarded_call(|| -> u8 { panic!("formatted {}", 42) });
        assert_eq!(formatted, Err("formatted 42".to_owned()));
        let other = guarded_call(|| -> u8 { std::panic::panic_any(7_i32) });
        assert_eq!(other, Err("panic with a non-string payload".to_owned()));

        assert!(
            !in_guarded_scope(),
            "depth is restored after an unwinding panic"
        );
    }

    #[test]
    fn guarded_future_catches_panics_in_any_poll() {
        assert_eq!(block_on(guarded(async { 5 })), Ok(5));

        let (tx, rx) = futures::channel::oneshot::channel::<()>();
        let fut = guarded(async move {
            assert!(in_guarded_scope());
            // Suspends once, so the panic happens in a later poll.
            rx.await.expect("sender kept");
            panic!("second poll");
        });
        let t = thread::spawn(move || tx.send(()).expect("receiver alive"));
        let out: Result<(), String> = block_on(fut);
        t.join().expect("sender thread");
        assert_eq!(out, Err("second poll".to_owned()));
        assert!(!in_guarded_scope());
    }

    #[test]
    fn guarded_future_is_send_for_send_futures() {
        fn assert_send<T: Send>(_: &T) {}
        let fut = guarded(async { 1 });
        assert_send(&fut);
    }
}
