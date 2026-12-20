//! Detects, adopts or spawns the Ollama server: host resolution, the supervisor state machine, the Job Object
//! `KillSwitch`, and tray and installer detection (DESIGN §4.6, §7.1). It never launches anything but its own
//! `ollama.exe serve`.
//!
//! Module layout (the whole crate belongs to the `ollama-host` unit, §13):
//! - `resolve`: [`resolve_host`], [`ResolvedHost`], [`HostSource`] (pure, table-tested);
//! - `config`: [`HostConfig`];
//! - `seams`: the [`Prober`], [`Spawner`], [`ServerChild`] and [`ProcessScan`] traits, [`ModelsDirHint`], [`HostDeps`];
//! - `handle`: [`HostHandle`], the supervisor's public face ("ours" tracking, `retry_now`, shutdown, and the additive
//!   `notices()` channel for the port-fallback, tray-guidance and supervisor-restart notices);
//! - `supervisor` (private): the §7.1 state machine, run on the runtime handed to [`HostHandle::start`];
//! - `kill`: [`KillTarget`], [`KillSwitch`] (lock-free, safe from a panic hook);
//! - `child`: [`OwnedChild`] and the "ollama-reaper" thread;
//! - `spawn`: [`ProcessWrapSpawner`] (`<ollama.exe> serve` in a Job Object, and nothing else);
//! - `scan`: [`SystemScan`] (tray, installer, exe location, models folder hint, ports);
//! - `sys`: [`free_disk_bytes`], [`free_ram_bytes`], [`total_ram_bytes`];
//! - `pc`: [`pc_state`], whether the PC runs on battery or another program fills the screen;
//! - `error`: [`HostError`];
//! - private helpers: `retarget` (moves the shared client on the private-port fallback), `registry` (the installer's
//!   InstallLocation) and, in tests, `testing` (the scripted machine behind the mock seams).
//!
//! Every public item is re-exported at the crate root; the modules themselves are private.

mod child;
mod config;
mod error;
mod handle;
mod kill;
mod pc;
#[cfg(windows)]
mod registry;
mod resolve;
mod retarget;
mod scan;
mod seams;
mod spawn;
mod supervisor;
mod sys;
#[cfg(test)]
mod testing;

pub use child::OwnedChild;
pub use config::HostConfig;
pub use error::HostError;
pub use handle::HostHandle;
pub use kill::{KillSwitch, KillTarget};
pub use resolve::{HostSource, ResolvedHost, resolve_host};
pub use scan::SystemScan;
pub use seams::{HostDeps, ModelsDirHint, Prober, ProcessScan, ServerChild, Spawner};
pub use spawn::ProcessWrapSpawner;
pub use pc::{PcState, pc_state};
#[cfg(windows)]
pub use registry::graphics_memory_bytes;
pub use sys::{free_disk_bytes, free_ram_bytes, total_ram_bytes};

pub use cb_types::ShutdownReport;

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send_sync<T: Send + Sync>() {}
    fn assert_send<T: Send>() {}

    #[test]
    fn shared_types_are_send_and_sync() {
        assert_send_sync::<HostHandle>();
        assert_send_sync::<KillSwitch>();
        assert_send_sync::<KillTarget>();
        assert_send_sync::<HostDeps>();
        assert_send_sync::<HostError>();
        assert_send::<OwnedChild>();
    }

    #[test]
    fn a_new_kill_switch_is_neither_armed_nor_fired() {
        let k = KillSwitch::new();
        assert!(!k.is_armed());
        assert!(!k.is_fired());
    }
}
