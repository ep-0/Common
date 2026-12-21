//! The note left with an essay for next time, on the real core: kept outside the file, there after a restart, taken away.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{DocId, SaveReason, Secrets};
use futures::executor::block_on;

struct App {
    core: CoreHandle,
    api: Arc<dyn CoreApi>,
}

/// The core on `root`, without a local AI or a connection.
fn app(root: &Path) -> App {
    let data = root.join("data");
    let dirs = AppDirs {
        config: root.join("config"),
        logs: data.join("logs"),
        recovery: data.join("recovery"),
        capture: data.join("capture"),
        backups: data.join("backups"),
        cache: data.join("cache"),
        default_library: root.join("library"),
        data,
    };
    let mut settings = cb_settings::recommended(&dirs);
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some("http://127.0.0.1:1".into());
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    let recovery = new_recovery_registry(&dirs);
    let core = start(CoreConfig {
        dirs,
        settings,
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    })
    .expect("core starts");
    let api = core.api();
    App { core, api }
}

impl App {
    fn essay(&self, title: &str, text: &str) -> (DocId, PathBuf) {
        let meta = block_on(self.api.new_doc(None, title.into())).expect("new").meta;
        block_on(self.api.save_doc(meta.id, text.into(), SaveReason::Autosave)).expect("saved");
        (meta.id, meta.path)
    }

    fn stop(self) {
        block_on(self.api.shutdown(Duration::from_secs(3))).expect("shutdown");
        self.core.release_runtime(Duration::from_secs(1));
    }
}

const NOTE: &str = "Next: answer Lewis's objection";

#[test]
fn the_note_for_next_time_is_kept_outside_the_file_and_after_a_restart() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (doc, path) = app.essay("On holes", "# On holes\n\nA hole is where something else is not.\n");
    assert_eq!(block_on(app.api.where_stopped(doc)).expect("none yet"), None);
    block_on(app.api.set_where_stopped(doc, Some(NOTE.into()))).expect("left");
    assert_eq!(block_on(app.api.where_stopped(doc)).expect("read").as_deref(), Some(NOTE));
    let file = std::fs::read_to_string(&path).expect("the file");
    assert!(!file.contains("Lewis"), "never in the file: {file}");
    assert!(block_on(app.api.set_where_stopped(DocId::new(), Some("lost".into()))).is_err(), "no essay, no note");
    app.stop();

    let app = app_again(tmp.path());
    assert_eq!(block_on(app.api.where_stopped(doc)).expect("after a restart").as_deref(), Some(NOTE));
    block_on(app.api.set_where_stopped(doc, Some("   ".into()))).expect("emptied");
    assert_eq!(block_on(app.api.where_stopped(doc)).expect("read"), None, "an empty line takes it away");
    app.stop();
}

fn app_again(root: &Path) -> App {
    app(root)
}
