//! Wires every backend crate on a dedicated tokio runtime and implements `cb_api::CoreApi`: start-up, the settings
//! actor, the tiered quit, the panic hook and crash recovery (DESIGN §4.16, §6).
//!
//! # Public surface (frozen, §4.16)
//!
//! - [`KillSwitch`] (re-exported from `cb-ollama-host`), [`new_recovery_registry`] and [`install_panic_hook`]: created
//!   and installed by `main()` before anything else, so the panic hook can always kill the owned Ollama server and
//!   flush unsaved text, even if [`start`] itself panics.
//! - [`CoreConfig`], [`start`], [`CoreHandle`], [`StartError`], [`BackupInfo`] and [`restore_backup`]: start-up and the
//!   database recovery window (§9.6, §11).
//!
//! # `main()` order (§6.4)
//!
//! 1. `cb_api::guard::register_main_thread()`; [`KillSwitch::new`]; `cb_settings::AppDirs::resolve()`;
//!    [`new_recovery_registry`]; [`install_panic_hook`] (with [`crash_marker_path`]).
//! 2. The single-instance check (a second instance hands its paths off and returns; nothing else has run).
//! 3. Settings (loaded and migrated), then tracing.
//! 4. [`start`]; on [`StartError::Database`] the app shows the recovery window instead of the workspace.
//!
//! # Threads
//!
//! [`start`] builds the tokio runtime "cb-core" ([`CoreConfig::worker_threads`], 3 by default; the only runtime that
//! performs HTTP). Every task it spawns is wrapped in `cb_api::guard::guarded`, so a task panic resolves its
//! `Pending` with an "internal error" `CoreError` and a Notice instead of killing anything (§6.4 Tier 3).
//!
//! # Error mapping (§11)
//!
//! Every backend error enum (`StoreError`, `SettingsError`, `LlmError`, `OllamaError`, `HostError`, `SourceError`,
//! `SemanticError`, `EnrichError`, `DialogueError`, `ExportError`, `SpellError`) is mapped here to the user-facing
//! `cb_api::CoreError { title, detail, retryable }`. Both sides of such a conversion are foreign to this crate, so the
//! orphan rule forbids `impl From<StoreError> for CoreError` here; the core unit maps them with a crate-private trait or
//! functions instead (recorded in `docs/contracts.md`).
//!
//! # Quit
//!
//! `CoreApi::shutdown` (Tier 0) and `CoreApi::emergency_stop` (Tier 1) are implemented by the private `CoreApi`
//! implementation behind [`CoreHandle::api`]. `Drop for CoreHandle` is NOT a quit backstop: on `WM_ENDSESSION` gpui
//! calls `process::exit(0)` after the quit callback, so destructors may never run. Safety rests on the recovery journal
//! and the Job Object's `KILL_ON_JOB_CLOSE`.

// Scaffold stubs have `todo!()` bodies; this expectation turns into a warning once every stub is implemented, which is
// the core unit's cue to delete it.
#![expect(
    unused_variables,
    reason = "scaffold stubs: todo!(\"core\") bodies do not use their parameters yet"
)]

mod config;
mod handle;
mod panic_hook;
mod recovery;
mod start;

pub use cb_ollama_host::KillSwitch;
pub use config::CoreConfig;
pub use handle::CoreHandle;
pub use panic_hook::{crash_marker_path, install_panic_hook};
pub use recovery::new_recovery_registry;
pub use start::{BackupInfo, StartError, restore_backup, start};
