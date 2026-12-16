//! [`start`], [`StartError`], [`BackupInfo`] and [`restore_backup`] (§4.16, §9.6, §11).

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use cb_api::CoreError;
use cb_dialogue::DialogueEngine;
use cb_docs::{Library, RecoveryJournal};
use cb_enrich::{EnrichDeps, Enricher};
use cb_llm::{LanePolicy, ModelProfiles, Scheduler};
use cb_ollama::OllamaClient;
use cb_ollama_host::{HostConfig, HostDeps, HostHandle};
use cb_scholar::ScholarHub;
use cb_semantic::SemanticIndex;
use cb_settings::{AppDirs, SettingsStore};
use cb_store::{CaptureJournal, DraftStore, Store, StoreError, StoreOptions};
use cb_types::{
    CoreEvent, EventSink, HostState, MachineFacts, NoticeAction, NoticeLevel, Settings, Timestamp,
    UserNotice,
};

use crate::adapters::{HostSink, Hub, NoBook, QAsker, Questions, StoreCache, StoreQueryLog};
use crate::api::{Ce, Core, CoreImpl, scholar_cfg, title_from};
use crate::{CoreConfig, CoreHandle};

/// The database file in `<data>`.
const DB_FILE: &str = "commonbook.sqlite3";

fn other(title: &str, e: impl std::fmt::Display) -> StartError {
    StartError::Other(CoreError::new(title, e.to_string(), false))
}

/// The effective model profiles for `s` (no calibration stored yet: TODO(prototype)).
pub(crate) fn profiles_for(s: &Settings, host: &HostHandle) -> (ModelProfiles, LanePolicy) {
    let mode = if matches!(host.state(), HostState::Owned { .. }) {
        "owned"
    } else {
        "external"
    };
    let facts = MachineFacts {
        calibration: None,
        co_residency: None,
    };
    cb_llm::effective_profiles(s, &facts, mode, "f16", true)
}

/// Opens the DB (about 20 ms), builds the dedicated tokio runtime "cb-core", starts the host supervisor, scheduler,
/// enricher and dialogue engine. Never waits for Ollama. Every task it spawns is wrapped in `cb_api::guard::guarded`, so
/// a task panic resolves its `Pending` with `CoreError` "internal error" and emits a Notice instead of killing anything.
///
/// If `data\crash\marker.json` exists (a fatal panic last time), it emits one Notice ("Common Book closed unexpectedly
/// at {time}. Unsaved text was journaled; see Recovery." with `NoticeAction::RevealPath(logs)`) and renames the marker
/// to `last.json`. Capture-journal records that are not yet in the DB are replayed (idempotent by `Capture::id`).
///
/// # Errors
///
/// [`StartError::Database`] when the database cannot be opened or migrated (the recovery window offers the listed
/// backups); [`StartError::Other`] for anything else (for example the runtime could not be built).
pub fn start(cfg: CoreConfig) -> Result<CoreHandle, StartError> {
    let CoreConfig {
        dirs,
        settings,
        secrets,
        worker_threads,
        kill,
        recovery,
        env_ollama_host,
    } = cfg;
    dirs.ensure()
        .map_err(|e| other("Could not create the app folders", e))?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads.max(1))
        .thread_name("cb-core")
        .enable_all()
        .build()
        .map_err(|e| other("Could not start the background runtime", e))?;
    let handle = rt.handle().clone();

    // ---- database ----
    let store = Store::open(&dirs.data.join(DB_FILE), StoreOptions::default()).map_err(|error| {
        StartError::Database {
            error,
            backups: list_backups(&dirs),
        }
    })?;
    let events = Arc::new(Hub::default());
    let mut startup_notices: Vec<UserNotice> = Vec::new();

    // ---- crash marker ----
    let marker = crate::crash_marker_path(&dirs);
    if marker.exists() {
        let at = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v.get("at").and_then(|a| a.as_str()).map(str::to_owned))
            .unwrap_or_else(|| "an unknown time".into());
        let mut n = UserNotice::new(
            NoticeLevel::Warning,
            "Common Book closed unexpectedly",
            format!("Common Book closed unexpectedly at {at}. Unsaved text was journaled; see Recovery."),
        );
        n.action = Some(NoticeAction::RevealPath(dirs.logs.clone()));
        startup_notices.push(n);
        let _ = std::fs::rename(&marker, marker.with_file_name("last.json"));
    }

    // ---- capture journal replay ----
    let mut cj = CaptureJournal::open(&dirs.capture)
        .map_err(|e| other("Could not open the capture journal", e))?;
    let replay = cj.replayable(None).unwrap_or_default();
    rt.block_on(async {
        for (seq, cap) in replay {
            let kind = cap
                .kind_hint
                .map(|(k, _)| k)
                .unwrap_or_else(|| cb_text::capture::heuristic_kind(&cap.text));
            let title = title_from(&cap.text);
            match store
                .entries()
                .create_from_capture(cap, seq, kind, title)
                .await
            {
                Ok(_) => {
                    let _ = cj.mark_committed(seq);
                }
                Err(e) => tracing::warn!(%e, seq, "capture replay failed"),
            }
        }
        if let Err(e) = store.dialogues().repair_interrupted().await {
            tracing::warn!(%e, "dialogue repair failed");
        }
    });

    // ---- library ----
    let library = match Library::open(settings.library_dir.clone()) {
        Ok(l) => l,
        Err(e) => {
            // TODO(prototype): the design reports a missing library instead of creating it.
            tracing::warn!(%e, "library folder missing; creating it");
            std::fs::create_dir_all(&settings.library_dir)
                .map_err(|e| other("Could not open the library folder", e))?;
            Library::open(settings.library_dir.clone())
                .map_err(|e| other("Could not open the library folder", e))?
        }
    };
    let journal = RecoveryJournal::open(dirs.recovery.clone())
        .map_err(|e| other("Could not open the recovery folder", e))?;

    // ---- Ollama host (start a server only if none is running; stop only ours at quit) ----
    let resolved = cb_ollama_host::resolve_host(
        settings.models.ollama_url.as_deref(),
        env_ollama_host.as_deref(),
    );
    let client = OllamaClient::new(&resolved.base_url).ce("Bad Ollama address").map_err(StartError::Other)?;
    let mut hcfg = HostConfig::new(resolved, dirs.logs.join("ollama-serve.log"));
    hcfg.allow_spawn = settings.models.allow_spawn;
    hcfg.exe_override.clone_from(&settings.models.ollama_exe);
    hcfg.expected_models = vec![
        settings.models.primary.name.clone(),
        settings.models.fast.name.clone(),
    ];
    let host = HostHandle::start(hcfg, HostDeps::real(client.clone()), kill.clone(), &handle);

    // ---- scheduler ----
    let questions = Arc::new(Questions::new(Arc::clone(&events)));
    let (profiles, policy) = profiles_for(&settings, &host);
    let sched = Scheduler::new(
        client.clone(),
        profiles,
        policy,
        host.watch(),
        Arc::new(HostSink(host.clone())),
        Arc::new(QAsker(Arc::clone(&questions))),
        Arc::new(|_rec| {}), // TODO(prototype): the llm_audit ring.
        &handle,
    );

    // ---- settings ----
    let settings_tx = tokio::sync::watch::Sender::new(settings.clone());

    // ---- semantic index, scholarly hub, enricher, dialogue ----
    let semantic = rt.block_on(async {
        match SemanticIndex::load(store.clone(), sched.clone(), settings.models.embedding.clone())
            .await
        {
            Ok(s) => Ok(s),
            Err(e) => {
                tracing::warn!(%e, "semantic index unavailable; keyword search only");
                SemanticIndex::load(store.clone(), sched.clone(), None).await
            }
        }
    })
    .map_err(|e| other("Could not load the semantic index", e))?;
    let hub = {
        let _g = rt.enter();
        ScholarHub::new(
            scholar_cfg(&settings, secrets.clone()),
            Arc::new(StoreCache(store.clone())),
            Arc::new(StoreQueryLog {
                store: store.clone(),
                events: Arc::clone(&events),
                rt: handle.clone(),
            }),
            None,
        )
    };
    let sink: Arc<dyn EventSink> = Arc::clone(&events) as Arc<dyn EventSink>;
    let (enricher, dialogue) = {
        let _g = rt.enter();
        let enricher = Enricher::new(EnrichDeps {
            store: store.clone(),
            sched: sched.clone(),
            hub: hub.clone(),
            semantic: Some(semantic.clone()),
            settings: settings_tx.subscribe(),
            events: Arc::clone(&sink),
        });
        let dialogue = DialogueEngine::new(
            store.clone(),
            sched.clone(),
            Arc::clone(&sink),
            settings_tx.subscribe(),
            Arc::new(NoBook),
        );
        (enricher, dialogue)
    };

    let core = Arc::new(Core {
        rt: handle.clone(),
        dirs: dirs.clone(),
        store,
        events: Arc::clone(&events),
        settings_tx,
        settings_lock: tokio::sync::Mutex::new(()),
        settings_store: SettingsStore::new(&dirs),
        secrets: Mutex::new(secrets),
        client,
        host,
        sched,
        semantic,
        hub,
        enricher,
        dialogue,
        library,
        journal,
        capture_journal: Mutex::new(cj),
        drafts: DraftStore::new(&dirs.capture),
        questions,
        recovery: Arc::clone(&recovery),
        kill: kill.clone(),
        stopped: AtomicBool::new(false),
    });

    // ---- background wiring ----
    {
        // Host notices and state changes become events; profiles follow the host mode.
        let c = Arc::clone(&core);
        let mut notices = c.host.notices();
        handle.spawn(async move {
            while let Ok(n) = notices.recv().await {
                c.events.emit(CoreEvent::Notice(n));
            }
        });
        let c = Arc::clone(&core);
        let mut state = c.host.watch();
        handle.spawn(async move {
            while state.changed().await.is_ok() {
                c.events.emit(CoreEvent::System(crate::api::system_status(&c)));
            }
        });
        let c = Arc::clone(&core);
        handle.spawn(async move {
            for n in startup_notices {
                c.events.emit(CoreEvent::Notice(n));
            }
            match c.enricher.resume_pending().await {
                Ok(n) if n > 0 => tracing::info!(n, "resumed pending enrichment"),
                Ok(_) => {}
                Err(e) => tracing::warn!(%e, "could not resume enrichment"),
            }
            if let Ok(items) = c.journal.pending()
                && !items.is_empty()
            {
                c.events.emit(CoreEvent::RecoveryAvailable(items));
            }
        });
    }

    Ok(CoreHandle {
        api: Arc::new(CoreImpl(core)),
        kill,
        recovery,
        runtime: Some(rt),
    })
}

/// Backups in `<data>\backups` (or `dirs.backups`), newest first.
fn list_backups(dirs: &AppDirs) -> Vec<BackupInfo> {
    let mut out: Vec<BackupInfo> = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dirs.backups) else {
        return out;
    };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let kind = if name.contains("weekly") {
            "weekly".to_owned()
        } else if let Some(i) = name.find("pre-migration") {
            name[i..].to_owned()
        } else {
            "daily".to_owned()
        };
        let taken_at = meta
            .modified()
            .ok()
            .and_then(|t| Timestamp::try_from(t).ok())
            .unwrap_or_else(Timestamp::now);
        out.push(BackupInfo {
            path,
            kind,
            taken_at,
            bytes: meta.len(),
        });
    }
    out.sort_by(|a, b| b.taken_at.cmp(&a.taken_at));
    out
}

/// Why [`start`] failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The database could not be opened or migrated. `main()` shows a small recovery window instead of the workspace
    /// (§9.6): Restore from backup / Show data folder / Quit. For `StoreError::NewerSchema` (a DB written by a newer app
    /// version) it offers only Quit and Show data folder.
    #[error("the database could not be opened: {error}")]
    Database {
        /// What the store reported.
        error: StoreError,
        /// Backups found in `<data>\backups`, newest first.
        backups: Vec<BackupInfo>,
    },
    /// Any other start-up failure, already phrased for the user.
    #[error("{0}")]
    Other(CoreError),
}

/// One database backup offered by the recovery window (§5.2, §9.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupInfo {
    /// Absolute path of the backup file in `<data>\backups`.
    pub path: PathBuf,
    /// `daily`, `weekly` or `pre-migration-vN`.
    pub kind: String,
    /// When the backup was taken.
    pub taken_at: Timestamp,
    /// File size in bytes.
    pub bytes: u64,
}

/// Synchronous; run off the UI thread before a retry of [`start`]. Renames the current DB (and its `-wal`/`-shm`) to
/// `commonbook.broken-<timestamp>.sqlite3` (never deleted), then copies `backup` into place. The next [`start`] replays
/// the capture-journal records newer than the backup (kept 35 days, §4.4), so restoring never loses a capture.
///
/// # Errors
///
/// A user-facing `CoreError` if the broken DB cannot be moved aside or the backup cannot be copied; the current DB is
/// left as it was in that case.
pub fn restore_backup(dirs: &AppDirs, backup: &Path) -> Result<(), CoreError> {
    let db = dirs.data.join(DB_FILE);
    let stamp = Timestamp::now().as_second();
    if db.exists() {
        let broken = dirs.data.join(format!("commonbook.broken-{stamp}.sqlite3"));
        std::fs::rename(&db, &broken).ce("Could not move the damaged database aside")?;
        for suffix in ["-wal", "-shm"] {
            let side = dirs.data.join(format!("{DB_FILE}{suffix}"));
            if side.exists() {
                let _ = std::fs::rename(
                    &side,
                    dirs.data
                        .join(format!("commonbook.broken-{stamp}.sqlite3{suffix}")),
                );
            }
        }
    }
    std::fs::copy(backup, &db).ce("Could not copy the backup")?;
    Ok(())
}
