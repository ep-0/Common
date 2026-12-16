//! [`KillTarget`] and [`KillSwitch`]: the lock-free emergency stop for our own server's Job Object.

use std::io;
use std::sync::Arc;
#[cfg(any(test, feature = "test-util"))]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicBool, Ordering};

use arc_swap::ArcSwapOption;

/// The exit code every process in a terminated job gets.
#[cfg(windows)]
const TERMINATE_EXIT_CODE: u32 = 1;

/// What the KillSwitch terminates. Real: a clone of `process_wrap::std::JobObjectHandle` (Clone + Send + Sync;
/// `terminate(&self, code)` is a non-blocking `TerminateJobObject` that works while another thread owns or waits on the
/// child; a live handle also keeps the job open).
#[derive(Debug, Clone)]
pub enum KillTarget {
    /// Windows only: process-wrap defines `JobObjectHandle` on Windows alone.
    #[cfg(windows)]
    Job(process_wrap::std::JobObjectHandle),
    /// Test double: counts terminate calls.
    #[cfg(any(test, feature = "test-util"))]
    Fake(Arc<AtomicU32>),
}

impl KillTarget {
    /// Terminates every process in the target, without waiting. Never blocks and never locks.
    pub(crate) fn terminate(&self) -> io::Result<()> {
        match *self {
            #[cfg(windows)]
            KillTarget::Job(ref job) => job.terminate(TERMINATE_EXIT_CODE),
            #[cfg(any(test, feature = "test-util"))]
            KillTarget::Fake(ref count) => {
                count.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        }
    }
}

/// Lock-free emergency stop, safe from the panic hook, `on_app_quit` and `WM_ENDSESSION`. It holds ONLY the kill
/// target, never the child: `fire()` needs no `&mut`, and the supervisor (the only caller of `try_wait()`, through
/// `HostHandle`'s child slot) keeps `&mut` access.
///
/// State is an `AtomicBool` (`fired`) and an `ArcSwapOption<KillTarget>`; no method takes a lock, allocates while
/// firing, or logs (a panic hook may run while the logger's own lock is held).
#[derive(Debug, Clone, Default)]
pub struct KillSwitch {
    inner: Arc<KillInner>,
}

#[derive(Debug, Default)]
struct KillInner {
    fired: AtomicBool,
    target: ArcSwapOption<KillTarget>,
}

impl KillSwitch {
    pub fn new() -> Self {
        Self::default()
    }

    /// After a successful spawn. If the switch has already fired (a spawn racing with quit), it terminates `t` at once
    /// and stays fired: a fired switch is never re-armed.
    pub fn arm(&self, t: KillTarget) {
        if self.is_fired() {
            // Best effort: the process is quitting, and KILL_ON_JOB_CLOSE is the backstop.
            let _ = t.terminate();
            return;
        }
        self.inner.target.store(Some(Arc::new(t)));
        // `fire()` may have run between the check above and the store, and found nothing to terminate. Whoever swaps
        // the target out first terminates it, so it is terminated exactly once either way.
        if self.is_fired()
            && let Some(target) = self.inner.target.swap(None)
        {
            let _ = target.terminate();
        }
    }

    /// Takeover or confirmed child exit: drops the handle clone (CloseHandle never blocks).
    pub fn disarm(&self) {
        drop(self.inner.target.swap(None));
    }

    /// Idempotent and one-shot: sets fired, swaps the target out, calls `terminate(1)`. Never blocks, never locks,
    /// never touches or drops a child. Returns true if it terminated a job.
    pub fn fire(&self) -> bool {
        if self.inner.fired.swap(true, Ordering::AcqRel) {
            return false;
        }
        match self.inner.target.swap(None) {
            Some(target) => target.terminate().is_ok(),
            None => false,
        }
    }

    pub fn is_armed(&self) -> bool {
        self.inner.target.load().is_some()
    }

    pub fn is_fired(&self) -> bool {
        self.inner.fired.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::thread;

    use super::*;

    fn fake() -> (KillTarget, Arc<AtomicU32>) {
        let count = Arc::new(AtomicU32::new(0));
        (KillTarget::Fake(count.clone()), count)
    }

    #[test]
    fn fire_terminates_the_armed_target_exactly_once() {
        let k = KillSwitch::new();
        let (target, count) = fake();
        k.arm(target);
        assert!(k.is_armed());
        assert!(k.fire());
        assert!(!k.fire(), "fire is one-shot");
        assert!(!k.fire());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(k.is_fired());
        assert!(!k.is_armed());
    }

    #[test]
    fn fire_without_a_target_only_marks_fired() {
        let k = KillSwitch::new();
        assert!(!k.fire());
        assert!(k.is_fired());
        assert!(!k.is_armed());
    }

    #[test]
    fn arm_after_fire_terminates_at_once_and_never_rearms() {
        let k = KillSwitch::new();
        assert!(!k.fire());
        let (target, count) = fake();
        k.arm(target);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(!k.is_armed());
        assert!(!k.fire());
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn disarm_drops_the_target_without_terminating() {
        let k = KillSwitch::new();
        let (target, count) = fake();
        k.arm(target);
        k.disarm();
        assert!(!k.is_armed());
        assert!(!k.fire());
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn rearming_replaces_the_target() {
        let k = KillSwitch::new();
        let (first, first_count) = fake();
        let (second, second_count) = fake();
        k.arm(first);
        k.disarm();
        k.arm(second);
        assert!(k.fire());
        assert_eq!(first_count.load(Ordering::SeqCst), 0);
        assert_eq!(second_count.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn fire_from_eight_threads_terminates_once() {
        for _ in 0..50 {
            let k = KillSwitch::new();
            let (target, count) = fake();
            k.arm(target);
            let barrier = Arc::new(Barrier::new(8));
            let fired: Vec<bool> = (0..8)
                .map(|_| {
                    let k = k.clone();
                    let barrier = barrier.clone();
                    thread::spawn(move || {
                        barrier.wait();
                        k.fire()
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect();
            assert_eq!(fired.iter().filter(|f| **f).count(), 1);
            assert_eq!(count.load(Ordering::SeqCst), 1);
        }
    }

    #[test]
    fn arm_racing_fire_terminates_exactly_once() {
        for _ in 0..200 {
            let k = KillSwitch::new();
            let (target, count) = fake();
            let barrier = Arc::new(Barrier::new(2));
            let armer = {
                let k = k.clone();
                let barrier = barrier.clone();
                thread::spawn(move || {
                    barrier.wait();
                    k.arm(target);
                })
            };
            let firer = {
                let k = k.clone();
                thread::spawn(move || {
                    barrier.wait();
                    k.fire();
                })
            };
            armer.join().unwrap();
            firer.join().unwrap();
            assert_eq!(count.load(Ordering::SeqCst), 1);
            assert!(!k.is_armed());
        }
    }

    #[test]
    fn fire_works_from_a_panic_hook() {
        let k = KillSwitch::new();
        let (target, count) = fake();
        k.arm(target);
        let hook_switch = k.clone();
        let result = thread::spawn(move || {
            // A panic hook is process-global; emulate one by firing during unwinding on this thread.
            struct FireOnUnwind(KillSwitch);
            impl Drop for FireOnUnwind {
                fn drop(&mut self) {
                    self.0.fire();
                }
            }
            let _guard = FireOnUnwind(hook_switch);
            panic!("fatal");
        })
        .join();
        assert!(result.is_err());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(k.is_fired());
    }
}
