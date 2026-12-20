//! [`start`] and [`StartError`] (§4.16, §9.6, §11).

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
use cb_settings::SettingsStore;
use cb_store::{CaptureJournal, DraftStore, Store, StoreError, StoreOptions};
use cb_types::{
    CoreEvent, EventSink, HostState, MachineFacts, NoticeAction, NoticeLevel, Settings, UserNotice,
};

use crate::adapters::{HostSink, Hub, NoBook, QAsker, Questions, StoreCache, StoreQueryLog};
use crate::api::{Ce, Core, CoreImpl, scholar_cfg, take_in};
use crate::backup;
use crate::quiet::{self, Watch};
use crate::{CoreConfig, CoreHandle};

/// The database file in `<data>`.
/// The notes database (the "Common Book" inside the app). The name predates the product's and is never shown.
pub(crate) const DB_FILE: &str = "commonbook.sqlite3";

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
/// If `data\crash\marker.json` exists (a fatal panic last time), it emits one Notice ("Common closed unexpectedly
/// at {time}. Unsaved text was journaled; see Recovery." with `NoticeAction::RevealPath(logs)`) and renames the marker
/// to `last.json`. Capture-journal records that are not yet in the DB are replayed (idempotent by `Capture::id`).
///
/// # Errors
///
/// [`StartError::Database`] when the database cannot be opened or migrated (`main()` offers the newest good backup);
/// [`StartError::Other`] for anything else (for example the runtime could not be built).
pub fn start(cfg: CoreConfig) -> Result<CoreHandle, StartError> {
    start_core(cfg, None).map(|(handle, _)| handle)
}

/// [`start`] for the app itself: it also stays out of the way of what else the PC is doing (`quiet`).
///
/// # Errors
///
/// As [`start`].
pub fn start_considerate(cfg: CoreConfig) -> Result<CoreHandle, StartError> {
    start_core(cfg, Some(Watch::windows())).map(|(handle, _)| handle)
}

/// [`start`], and the core itself for the tests in this crate.
pub(crate) fn start_core(cfg: CoreConfig, watch: Option<Watch>) -> Result<(CoreHandle, Arc<Core>), StartError> {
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
    let store = Store::open(&dirs.data.join(DB_FILE), StoreOptions::default())
        .map_err(|error| StartError::Database { error })?;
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
            format!("{} closed unexpectedly", cb_types::APP_NAME),
            format!(
                "{} closed unexpectedly at {at}. Unsaved text was journaled; see Recovery.",
                cb_types::APP_NAME
            ),
        );
        n.action = Some(NoticeAction::RevealPath(dirs.logs.clone()));
        startup_notices.push(n);
        let _ = std::fs::rename(&marker, marker.with_file_name("last.json"));
    }

    // ---- capture journal replay ----
    let mut cj = CaptureJournal::open(&dirs.capture)
        .map_err(|e| other("Could not open the capture journal", e))?;
    // A backup was just restored: what was captured since it was made is added to it.
    let since = backup::add_since(&dirs);
    let replay = cj.replayable(since).unwrap_or_default();
    rt.block_on(async {
        for (seq, mut cap) in replay {
            let (kind, title) = take_in(&mut cap);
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
            let folder = settings.library_dir.clone();
            std::fs::create_dir_all(&folder)
                .and_then(|()| Library::open(folder.clone()))
                .map_err(|e| StartError::Essays { folder, error: e.to_string() })?
        }
    };
    if since.is_some() {
        backup::settled(&dirs);
    }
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
    // What is sent in the first moments waits until `fit` knows which models are there.
    sched.wait_for_models();
    // A deeper model is loaded only where there is room for it.
    sched.set_free_ram_probe(Arc::new(cb_ollama_host::free_ram_bytes));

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
        earlier: tokio::sync::Mutex::new(()),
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
        former: std::sync::OnceLock::new(),
        gone_notes: crate::used::GoneNotes::default(),
        fit: crate::fit::Fit::new(watch.as_ref().map(|w| w.machine).unwrap_or_default()),
        doc_files: tokio::sync::Mutex::new(()),
        essay_line: crate::line::Line::default(),
        new_essays: Mutex::default(),
        looking: crate::shelf::Looking::default(),
        known_files: Mutex::default(),
        journal,
        capture_journal: Mutex::new(cj),
        drafts: DraftStore::new(&dirs.capture),
        questions,
        recovery: Arc::clone(&recovery),
        kill: kill.clone(),
        stopped: AtomicBool::new(false),
        backup: backup::BackupState::default(),
        ai_used: quiet::LastUse::default(),
        lessons: crate::lessons::Lessons::default(),
        matching: tokio::sync::Mutex::new(()),
    });

    // Until Ollama has answered, notes wait for it.
    crate::fit::hold_notes(&core);

    // ---- the essays go to another folder, if that was asked for ----
    rt.block_on(async {
        crate::essays_folder::finish(&core).await;
        let _ = core.former.set(crate::essays_folder::former(&core.store).await);
        // The older database knows neither the essays written since the backup nor those that came back with it.
        if since.is_some()
            && let Err(e) = crate::shelf::look(&core).await
        {
            tracing::warn!(%e, "the essays could not be listed after a backup was brought back");
        }
        if crate::essays::give_files(&core).await > 0 {
            startup_notices.push(UserNotice::new(
                NoticeLevel::Info,
                "An essay was brought back",
                "It could not be saved when it was closed. It is on your list of essays now.",
            ));
        }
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
            let mut was_up = false;
            loop {
                let up = matches!(*state.borrow_and_update(), HostState::Owned { .. } | HostState::External { .. });
                if up && !was_up {
                    let c = Arc::clone(&c);
                    tokio::spawn(async move { c.match_notes().await });
                }
                was_up = up;
                if state.changed().await.is_err() {
                    break;
                }
                c.events.emit(CoreEvent::System(crate::api::system_status(&c)));
            }
        });
        handle.spawn(crate::fit::keep_up(Arc::downgrade(&core)));
        let c = Arc::clone(&core);
        handle.spawn(async move {
            for n in startup_notices {
                c.events.emit(CoreEvent::Notice(n));
            }
            // Before the notes left from last time are taken up.
            if let Some(watch) = watch {
                quiet::look(&c, &watch).await;
                tokio::spawn(quiet::keep_looking(Arc::downgrade(&c), watch));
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
            // Without the AI, notes are still matched by their words.
            c.match_notes().await;
        });
    }

    handle.spawn(backup::every_day(Arc::downgrade(&core), backup::FIRST_CHECK, backup::CHECK));

    let handle = CoreHandle {
        api: Arc::new(CoreImpl(Arc::clone(&core))),
        kill,
        recovery,
        runtime: Some(rt),
    };
    Ok((handle, core))
}

/// Why [`start`] failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    /// The database could not be opened or migrated. `main()` offers the newest good backup (§9.6), except for
    /// `StoreError::NewerSchema` (a database written by a newer version of the app), which is sound.
    #[error("the database could not be opened: {error}")]
    Database {
        /// What the store reported.
        error: StoreError,
    },
    /// The folder the person keeps essays in can't be opened, as when its drive is not connected.
    #[error("the folder for essays {} could not be opened: {error}", folder.display())]
    Essays {
        /// The folder.
        folder: std::path::PathBuf,
        /// What Windows reported.
        error: String,
    },
    /// Any other start-up failure, already phrased for the user.
    #[error("{0}")]
    Other(CoreError),
}
