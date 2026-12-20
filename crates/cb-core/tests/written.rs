//! What the person wrote earlier about a paragraph: passages of their other essays. On the real core, in a temporary folder.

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

    /// The titles and the words.
    fn before(&self, doc: Option<DocId>, passage: &str) -> Vec<(String, String)> {
        let found = block_on(self.api.written_before(doc, passage.into())).expect("looked");
        found.into_iter().map(|p| (p.title, p.words)).collect()
    }
}

const NOW: &str = "A habit is a memory of the body, and forgetting one takes longer than learning it did.";
const THEN: &str = "What the body does not *forget* are its habits, which no resolution reaches.";

#[test]
fn passages_of_other_essays_about_the_same() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let (now, _) = app.essay("On habit", &format!("# On habit\n\n{NOW}\n\nThe habits of the body are a second memory, as I said above.\n"));
    let resolutions = format!("# Resolutions\n\nEvery year begins with a list, and the list is the best part of it.\n\n{THEN}\n\nBy March nobody remembers where the list was put.\n");
    let (_, path) = app.essay("Resolutions", &resolutions);
    app.essay("William James", "# William James\n\n> The habits of the body are its memory, and forgetting them is hard.\n\nHe wrote that in a chapter which everybody quotes and few have read.\n");
    app.essay("Clocks", "# Clocks\n\nOne thing takes longer than another, and a clock is how we say by how much it does.\n");

    let words = THEN.replace('*', "");
    assert_eq!(app.before(Some(now), NOW), [("Resolutions".into(), words.clone())], "not its own essay, and no quotation");
    assert_eq!(app.before(None, NOW).len(), 2, "a new essay has no file yet: all of them are others");
    assert!(app.before(Some(now), "One thing takes longer than another thing does, whatever one says.").is_empty());
    assert!(app.before(Some(now), "It is the way in which one takes it, and nothing else.").is_empty(), "ordinary words");
    assert!(app.before(Some(now), "Resolutions are made of sugar.").is_empty(), "one word in common may be chance");
    assert!(app.before(Some(now), "").is_empty());
    assert!(app.before(Some(now), THEN).iter().all(|(_, w)| *w != words), "not the passage itself");

    block_on(app.api.trash_path(path)).expect("trash");
    assert!(app.before(Some(now), NOW).is_empty(), "nothing from the trash");
    block_on(app.api.shutdown(Duration::from_secs(3))).expect("shutdown");
    app.core.release_runtime(Duration::from_secs(1));
}
