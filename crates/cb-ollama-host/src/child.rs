//! [`OwnedChild`]: the real [`ServerChild`], and the "ollama-reaper" thread its Drop hands the process-wrap box to.

use std::io;
use std::process::ExitStatus;
use std::sync::OnceLock;
use std::sync::mpsc::{self, Sender};
use std::thread;

use process_wrap::std::ChildWrapper;

use crate::ServerChild;

/// The name of the thread that drops process-wrap child boxes (§6.1).
pub(crate) const REAPER_THREAD: &str = "ollama-reaper";

/// The real ServerChild. Wraps the `Box<dyn process_wrap::std::ChildWrapper>` returned by `CommandWrap::spawn` (the
/// stack is KillOnDropChild -> JobObjectChild -> Child; `ProcessWrapSpawner` walks `inner()` and downcasts through
/// `&dyn Any`, since `ChildWrapper: Any`, to reach `JobObjectChild::job_handle()` and clone it into the KillTarget).
/// Held in `HostHandle`'s child slot; only the supervisor calls `try_wait()`. Its Drop never runs the blocking
/// `KillOnDropChild::drop` (kill() + wait()) on the dropping thread: it hands the box to the "ollama-reaper" std
/// thread, or `mem::forget()`s it if that thread cannot start. It is dropped only after a confirmed exit, a takeover,
/// or at process end.
#[derive(Debug)]
pub struct OwnedChild {
    /// Always `Some` until `Drop` takes it.
    child: Option<Box<dyn ChildWrapper>>,
    pid: u32,
}

impl OwnedChild {
    /// Takes ownership of a spawned process-wrap stack.
    pub(crate) fn new(child: Box<dyn ChildWrapper>) -> Self {
        let pid = child.id();
        Self {
            child: Some(child),
            pid,
        }
    }

    /// The process-wrap stack (for the job-handle lookup right after the spawn).
    #[cfg(windows)]
    pub(crate) fn wrapper(&self) -> Option<&dyn ChildWrapper> {
        self.child.as_deref()
    }
}

impl ServerChild for OwnedChild {
    fn pid(&self) -> u32 {
        self.pid
    }

    /// Non-blocking: `JobObjectChild::try_wait` answers `Some` only once the leader AND every runner in the Job have
    /// exited (after a kill, `None` means "still draining").
    fn try_wait(&mut self) -> io::Result<Option<i32>> {
        match self.child.as_mut() {
            Some(child) => Ok(child.try_wait()?.map(exit_code)),
            None => Ok(Some(-1)),
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            reap(child);
        }
    }
}

/// The process exit code; `-1` if there is none (never on Windows).
fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(-1)
}

/// Hands `child` to the reaper thread, which drops it (`KillOnDropChild::drop` = kill + wait, blocking). If the thread
/// cannot start or has gone away, the box is leaked instead of being dropped here: its job handle then stays open until
/// the process ends, when `KILL_ON_JOB_CLOSE` kills whatever is left.
fn reap(child: Box<dyn ChildWrapper>) {
    match reaper() {
        Some(tx) => {
            if let Err(mpsc::SendError(child)) = tx.send(child) {
                std::mem::forget(child);
            }
        }
        None => std::mem::forget(child),
    }
}

/// The reaper's queue, started on first use (`None` if the thread could not be started).
fn reaper() -> Option<&'static Sender<Box<dyn ChildWrapper>>> {
    static REAPER: OnceLock<Option<Sender<Box<dyn ChildWrapper>>>> = OnceLock::new();
    REAPER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Box<dyn ChildWrapper>>();
            let started = thread::Builder::new()
                .name(REAPER_THREAD.to_owned())
                .spawn(move || {
                    for child in rx {
                        let pid = child.id();
                        drop(child);
                        tracing::debug!(pid, "reaped the Ollama server's process box");
                    }
                });
            match started {
                Ok(_) => Some(tx),
                Err(err) => {
                    tracing::error!(%err, "cannot start the ollama-reaper thread; child boxes will be leaked");
                    None
                }
            }
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A terminal, non-native child that reports which thread drops it.
    #[derive(Debug)]
    struct RecordingChild {
        dropped_on: Sender<Option<String>>,
    }

    impl ChildWrapper for RecordingChild {
        fn inner(&self) -> &dyn ChildWrapper {
            self
        }
        fn inner_mut(&mut self) -> &mut dyn ChildWrapper {
            self
        }
        fn into_inner(self: Box<Self>) -> Box<dyn ChildWrapper> {
            self
        }
        fn id(&self) -> u32 {
            4242
        }
        fn start_kill(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            Ok(None)
        }
        fn wait(&mut self) -> io::Result<ExitStatus> {
            Err(io::Error::other("a test child never exits"))
        }
    }

    impl Drop for RecordingChild {
        fn drop(&mut self) {
            let _ = self
                .dropped_on
                .send(thread::current().name().map(str::to_owned));
        }
    }

    #[test]
    fn owned_child_is_dropped_on_the_reaper_thread() {
        let (tx, rx) = mpsc::channel();
        let child = OwnedChild::new(Box::new(RecordingChild { dropped_on: tx }));
        assert_eq!(child.pid(), 4242);
        drop(child);
        let name = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(name.as_deref(), Some(REAPER_THREAD));
        assert_ne!(thread::current().name(), Some(REAPER_THREAD));
    }

    #[test]
    fn many_drops_all_go_to_the_reaper() {
        let (tx, rx) = mpsc::channel();
        for _ in 0..5 {
            drop(OwnedChild::new(Box::new(RecordingChild {
                dropped_on: tx.clone(),
            })));
        }
        drop(tx);
        let names: Vec<_> = rx.iter().collect();
        assert_eq!(names.len(), 5);
        assert!(names.iter().all(|n| n.as_deref() == Some(REAPER_THREAD)));
    }

    #[test]
    fn try_wait_maps_the_wrapper_status() {
        let (tx, _rx) = mpsc::channel();
        let mut child = OwnedChild::new(Box::new(RecordingChild { dropped_on: tx }));
        assert_eq!(child.try_wait().unwrap(), None);
    }
}
