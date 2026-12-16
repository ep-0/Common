//! The one plain thread ("fake-core") that runs FakeCore's delayed work: latency before a `Pending` resolves,
//! streamed dialogue and refinement deltas, enrichment stages, pull progress and scripted questions.
//!
//! Tasks hold no strong reference to the core; the worker upgrades a `Weak` for each task, so dropping the last
//! `Arc<dyn CoreApi>` ends the worker. A task that is never run (stopped scheduler, thread that could not be
//! spawned) is dropped, which drops its `Resolver` (the `Pending` resolves with `CoreError::core_stopped`) or its
//! stream sender (the stream ends): nothing hangs.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use super::core_impl::Inner;

/// Delayed work. Runs on the scheduler thread with the core borrowed.
pub(super) type Task = Box<dyn FnOnce(&Inner) + Send + 'static>;

struct Timed {
    due: Instant,
    seq: u64,
    task: Task,
}

impl PartialEq for Timed {
    fn eq(&self, other: &Self) -> bool {
        self.due == other.due && self.seq == other.seq
    }
}

impl Eq for Timed {}

impl PartialOrd for Timed {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Timed {
    /// Reversed, so the `BinaryHeap` pops the earliest due task first (FIFO among equal due times).
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .due
            .cmp(&self.due)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

#[derive(Default)]
struct Queue {
    heap: BinaryHeap<Timed>,
    seq: u64,
    stopped: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    /// Set without the lock by `halt` (emergency stop); checked by the worker before each task.
    halt: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct Scheduler {
    shared: Arc<Shared>,
    running: bool,
}

impl Scheduler {
    /// Spawns the worker. If the thread cannot be spawned, every scheduled task is dropped (see the module docs).
    pub(super) fn start(inner: Weak<Inner>) -> Self {
        let shared = Arc::new(Shared {
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
            halt: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        let running = thread::Builder::new()
            .name("fake-core".to_owned())
            .spawn(move || run(&worker, &inner))
            .is_ok();
        Self { shared, running }
    }

    /// Runs `task` on the worker after `delay`. Tasks due at the same time run in scheduling order.
    pub(super) fn schedule(&self, delay: Duration, task: Task) {
        if !self.running || self.shared.halt.load(AtomicOrdering::Acquire) {
            return;
        }
        let now = Instant::now();
        let due = now.checked_add(delay).unwrap_or(now);
        let mut queue = self.shared.lock();
        // Checked again under the lock: once the worker has drained the queue (it sets `stopped` under this lock),
        // nothing may be queued behind it, or that task's Pending would never resolve.
        if queue.stopped || self.shared.halt.load(AtomicOrdering::Acquire) {
            drop(queue);
            return;
        }
        queue.seq += 1;
        let seq = queue.seq;
        queue.heap.push(Timed { due, seq, task });
        drop(queue);
        self.shared.wake.notify_one();
    }

    /// Graceful stop: the worker exits and every queued task is dropped (outside the lock).
    pub(super) fn stop(&self) {
        self.shared.halt.store(true, AtomicOrdering::Release);
        let drained = {
            let mut queue = self.shared.lock();
            queue.stopped = true;
            std::mem::take(&mut queue.heap)
        };
        drop(drained);
        self.shared.wake.notify_all();
    }

    /// Lock-free stop (`emergency_stop`): nothing new is scheduled, and the worker drops every queued task at its
    /// next wake-up (at the latest when the earliest queued task falls due), which resolves their `Pending`s with
    /// "core stopped" and ends their streams.
    pub(super) fn halt(&self) {
        self.shared.halt.store(true, AtomicOrdering::Release);
        self.shared.wake.notify_all();
    }
}

fn run(shared: &Shared, inner: &Weak<Inner>) {
    loop {
        let next = {
            let mut queue = shared.lock();
            loop {
                if queue.stopped || shared.halt.load(AtomicOrdering::Acquire) {
                    // Drain under the lock (so `schedule` cannot queue behind us), drop outside it.
                    queue.stopped = true;
                    let drained = std::mem::take(&mut queue.heap);
                    drop(queue);
                    drop(drained);
                    return;
                }
                let now = Instant::now();
                match queue.heap.peek().map(|t| t.due) {
                    None => {
                        queue = shared
                            .wake
                            .wait(queue)
                            .unwrap_or_else(PoisonError::into_inner)
                    }
                    Some(due) if due <= now => break queue.heap.pop(),
                    Some(due) => {
                        queue = shared
                            .wake
                            .wait_timeout(queue, due - now)
                            .unwrap_or_else(PoisonError::into_inner)
                            .0;
                    }
                }
            }
        };
        let Some(Timed { task, .. }) = next else {
            continue;
        };
        let Some(inner) = inner.upgrade() else { return };
        // A panicking task must not end the worker (every later Pending would then never resolve). The panic drops
        // whatever the task held, so its own Pending resolves with "core stopped".
        let _ = crate::guard::guarded_call(move || task(&inner));
    }
}
