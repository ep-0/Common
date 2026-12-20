//! Where a piece of work is, for whoever waits for it: the step, the time, and a sign of life with every piece that comes
//! from the model. A model that stands still sends nothing, and then nothing is sent here either.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cb_llm::GenEvent;
use cb_types::{WorkStep, Working};
use tokio::time::Instant;

/// Within a step, signs of life are passed on at most this often.
const EVERY: Duration = Duration::from_millis(500);
/// Waiting is told once it has lasted this long. Every call stands in the queue for a moment.
const WORTH_SAYING: Duration = Duration::from_millis(700);

/// What one call is called while it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Steps {
    /// The model has the question and has not begun.
    pub asked: WorkStep,
    pub thinking: WorkStep,
    pub writing: WorkStep,
}

impl Steps {
    pub(crate) const PLAIN: Self = Self {
        asked: WorkStep::Reading,
        thinking: WorkStep::Thinking,
        writing: WorkStep::Writing,
    };

    /// A call that is one step from beginning to end.
    pub(crate) const fn all(step: WorkStep) -> Self {
        Self {
            asked: step,
            thinking: step,
            writing: step,
        }
    }
}

/// Follows one piece of work. All clones follow the same one.
#[derive(Clone)]
pub(crate) struct Tracker {
    inner: Arc<Inner>,
}

struct Inner {
    at: Mutex<At>,
    tell: Box<dyn Fn(Working) + Send + Sync>,
}

struct At {
    began: Instant,
    step: WorkStep,
    steps: Steps,
    expected_ms: Option<u32>,
    can_hurry: bool,
    signs: u32,
    /// The last piece, or when the model was asked if nothing has come since.
    heard: Instant,
    /// A model is being loaded for this call: that takes until the first piece, whatever the scheduler says before.
    loading: bool,
    /// Time that was spent waiting and loading.
    waited: Duration,
    waiting_since: Option<Instant>,
    /// How many waits there were, to tell one from the next.
    waits: u32,
    told: Working,
    told_at: Instant,
}

fn ms(d: Duration) -> u32 {
    u32::try_from(d.as_millis()).unwrap_or(u32::MAX)
}

impl At {
    fn work(&self) -> Duration {
        let now_waiting = self.waiting_since.map_or(Duration::ZERO, |t| t.elapsed());
        self.began.elapsed().saturating_sub(self.waited + now_waiting)
    }

    fn now(&self) -> Working {
        Working {
            step: self.step,
            elapsed_ms: ms(self.began.elapsed()),
            work_ms: ms(self.work()),
            expected_ms: self.expected_ms,
            signs: self.signs,
            quiet_ms: ms(self.heard.elapsed()),
            can_hurry: self.can_hurry,
        }
    }

    /// Stops the clock of the work.
    fn wait(&mut self) {
        self.waiting_since.get_or_insert_with(Instant::now);
    }

    fn go_on(&mut self) {
        if let Some(t) = self.waiting_since.take() {
            self.waited += t.elapsed();
        }
    }

    fn set(&mut self, step: WorkStep) {
        self.step = step;
        if step.is_waiting() { self.wait() } else { self.go_on() }
    }
}

impl Inner {
    fn change<T>(&self, f: impl FnOnce(&mut At) -> T) -> T {
        let mut at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        let r = f(&mut at);
        let now = at.now();
        let changed = (now.step, now.can_hurry) != (at.told.step, at.told.can_hurry);
        if changed || (now.signs != at.told.signs && at.told_at.elapsed() >= EVERY) {
            at.told = now;
            at.told_at = Instant::now();
            (self.tell)(now);
        }
        r
    }
}

impl Tracker {
    /// `tell` hears of every change of the step, and of what comes in between every half second. It is called while the
    /// tracker is locked, so it must not ask it anything.
    pub(crate) fn new(tell: impl Fn(Working) + Send + Sync + 'static) -> Self {
        let now = Instant::now();
        Self {
            inner: Arc::new(Inner {
                at: Mutex::new(At {
                    began: now,
                    step: WorkStep::Starting,
                    steps: Steps::PLAIN,
                    expected_ms: None,
                    can_hurry: false,
                    signs: 0,
                    heard: now,
                    loading: false,
                    waited: Duration::ZERO,
                    waiting_since: None,
                    waits: 0,
                    told: Working::default(),
                    told_at: now,
                }),
                tell: Box::new(tell),
            }),
        }
    }

    pub(crate) fn now(&self) -> Working {
        self.inner.at.lock().unwrap_or_else(PoisonError::into_inner).now()
    }

    /// The time the work itself has taken, without waiting and loading.
    pub(crate) fn work(&self) -> Duration {
        self.inner.at.lock().unwrap_or_else(PoisonError::into_inner).work()
    }

    /// How long work like this usually takes. It is told with the next change.
    pub(crate) fn expect(&self, ms: Option<u32>) {
        self.inner.change(|at| at.expected_ms = ms);
    }

    pub(crate) fn can_hurry(&self, can: bool) {
        self.inner.change(|at| at.can_hurry = can);
    }

    /// A call is about to be made.
    pub(crate) fn call(&self, steps: Steps, can_hurry: bool) {
        self.inner.change(|at| {
            at.steps = steps;
            at.loading = false;
            at.can_hurry = can_hurry;
        });
    }

    /// The work stands still from now on, until the model has it again. What it waits for is told if that takes longer
    /// than a moment, so that a call that begins at once changes nothing on the screen.
    pub(crate) fn wait_for(&self, step: WorkStep) {
        let this = self.inner.change(|at| {
            at.wait();
            at.waits += 1;
            at.waits
        });
        let inner = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            tokio::time::sleep(WORTH_SAYING).await;
            // Nobody follows the work any more: then nothing is told of it either.
            if let Some(inner) = inner.upgrade() {
                inner.change(|at| {
                    if at.waiting_since.is_some() && at.waits == this {
                        at.step = step;
                    }
                });
            }
        });
    }

    /// Something happened to the call.
    pub(crate) fn event(&self, ev: &GenEvent) {
        if matches!(ev, GenEvent::Queued { .. }) {
            return self.wait_for(WorkStep::WaitingForOther);
        }
        self.inner.change(|at| {
            let piece = match ev {
                GenEvent::Queued { .. } => return,
                GenEvent::Loading { .. } => {
                    at.loading = true;
                    return at.set(WorkStep::Loading);
                }
                GenEvent::Restarted { .. } => {
                    at.steps.asked = WorkStep::Again;
                    return;
                }
                GenEvent::Started { .. } if at.loading => return,
                GenEvent::Started { .. } => {
                    at.heard = Instant::now();
                    return at.set(at.steps.asked);
                }
                GenEvent::Thinking(_) => at.steps.thinking,
                GenEvent::Content(_) => at.steps.writing,
                GenEvent::Done(_) => return,
            };
            at.loading = false;
            at.signs += 1;
            at.heard = Instant::now();
            at.set(piece);
        });
    }
}

#[cfg(test)]
mod tests {
    use cb_types::Lane;

    use super::*;

    fn watched() -> (Tracker, Arc<Mutex<Vec<Working>>>) {
        let told = Arc::new(Mutex::new(Vec::new()));
        let t = Arc::clone(&told);
        (Tracker::new(move |w| t.lock().unwrap().push(w)), told)
    }

    fn started() -> GenEvent {
        GenEvent::Started { model: "m".into(), lane: Lane::Gpu }
    }

    fn piece() -> GenEvent {
        GenEvent::Thinking("a".into())
    }

    async fn pass(seconds: f32) {
        tokio::time::advance(Duration::from_secs_f32(seconds)).await;
    }

    /// The same, and what was to happen meanwhile has happened.
    async fn after(seconds: f32) {
        tokio::time::sleep(Duration::from_secs_f32(seconds)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_model_sends_nothing_and_a_busy_one_twice_a_second() {
        let (t, told) = watched();
        t.call(Steps::PLAIN, false);
        t.event(&GenEvent::Queued { position: 0 });
        t.event(&started());
        for _ in 0..100 {
            pass(0.1).await;
            t.event(&piece());
        }
        let steps: Vec<_> = told.lock().unwrap().iter().map(|w| w.step).collect();
        assert_eq!(steps[..2], [WorkStep::Reading, WorkStep::Thinking]);
        assert!((18..=23).contains(&steps.len()), "{}", steps.len());
        pass(60.0).await;
        assert_eq!(told.lock().unwrap().len(), steps.len(), "silence");
        let now = t.now();
        assert_eq!((now.signs, now.quiet_ms, now.elapsed_ms), (100, 60_000, 70_000));
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_and_loading_stop_the_work_clock() {
        let (t, told) = watched();
        // The deeper model is loaded before there is a call.
        t.wait_for(WorkStep::Loading);
        after(10.0).await;
        assert_eq!((t.now().step, t.now().work_ms), (WorkStep::Loading, 0));
        t.call(Steps::PLAIN, false);
        t.event(&GenEvent::Queued { position: 0 });
        after(20.0).await;
        assert_eq!(t.now().step, WorkStep::WaitingForOther);
        // The scheduler says that the call has started before the model is there.
        t.event(&GenEvent::Loading { model: "m".into() });
        t.event(&started());
        assert_eq!(t.now().step, WorkStep::Loading, "until the first piece");
        pass(8.0).await;
        t.event(&piece());
        pass(2.0).await;
        let now = t.now();
        assert_eq!((now.step, now.elapsed_ms, now.work_ms), (WorkStep::Thinking, 40_000, 2_000));
        assert_eq!(t.work(), Duration::from_secs(2));
        let steps: Vec<_> = told.lock().unwrap().iter().map(|w| w.step).collect();
        use WorkStep::{Loading, Thinking, WaitingForOther};
        assert_eq!(steps, [Loading, WaitingForOther, Loading, Thinking]);
    }

    /// Ten calls one after the other, each queued for a moment: the words do not flicker.
    #[tokio::test(start_paused = true)]
    async fn a_moment_in_the_queue_is_not_told() {
        let (t, told) = watched();
        t.call(Steps::all(WorkStep::Testing), false);
        for _ in 0..10 {
            t.event(&GenEvent::Queued { position: 0 });
            after(0.1).await;
            t.event(&started());
            after(1.0).await;
        }
        t.event(&GenEvent::Queued { position: 0 });
        drop(t);
        after(5.0).await;
        assert_eq!(told.lock().unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_of_one_step_keeps_its_name_and_a_restart_is_said() {
        let (t, _) = watched();
        t.call(Steps::all(WorkStep::Testing), false);
        t.event(&started());
        assert_eq!(t.now().step, WorkStep::Testing);
        t.event(&GenEvent::Restarted { lane: Lane::Gpu });
        t.event(&started());
        assert_eq!(t.now().step, WorkStep::Again);
        t.event(&GenEvent::Content("a".into()));
        assert_eq!(t.now().step, WorkStep::Testing);
    }
}
