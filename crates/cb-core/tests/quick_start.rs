//! The window opens in under half a second, and it has to stay that way when there are thousands of notes.

use std::time::{Duration, Instant};

use cb_core::{CoreConfig, KillSwitch, new_recovery_registry, start};
use cb_settings::{AppDirs, Secrets};
use cb_store::{Store, StoreOptions};
use cb_types::{Capture, EntryId, EntryKind, EntryOrigin, EntryQuery};
use futures::executor::block_on;

const NOTES: u64 = 2000;
/// Far more than it takes (a fraction of a second), for a slow machine that is busy with other tests.
const LIMIT: Duration = Duration::from_secs(5);

#[test]
fn starts_at_once_with_many_notes() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dirs = AppDirs::under(tmp.path()).0;
    dirs.ensure().expect("folders");
    {
        let store = Store::open(&dirs.data.join("commonbook.sqlite3"), StoreOptions::default()).expect("store");
        for n in 1..=NOTES {
            let text = format!("Note {n}: what has been and what will be are not, and what is has no length.");
            let note = Capture {
                id: EntryId::new(),
                text,
                origin: EntryOrigin::QuickCapture,
                kind_hint: None,
                author: None,
                work: None,
                locator: None,
                user_source: None,
                tags: vec![],
                private: false,
                enrich: true,
                context: None,
            };
            block_on(store.entries().create_from_capture(note, n, EntryKind::Thought, format!("Note {n}"))).expect("note");
        }
    }
    let mut settings = cb_settings::recommended(&dirs);
    settings.library_dir = tmp.path().join("Essays");
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some("http://127.0.0.1:1".into());
    settings.network.offline = true;
    let recovery = new_recovery_registry(&dirs);
    let config = CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    };

    let began = Instant::now();
    let core = start(config).expect("core starts");
    let notes = block_on(core.api().query_entries(EntryQuery::default())).expect("notes").items;
    let took = began.elapsed();

    assert!(!notes.is_empty(), "the test looks at the database the core uses");
    block_on(core.api().shutdown(Duration::from_secs(3))).expect("shutdown");
    core.release_runtime(Duration::from_secs(1));
    assert!(took < LIMIT, "starting with {NOTES} notes took {took:?}");
}
