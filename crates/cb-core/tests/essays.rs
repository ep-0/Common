//! Essays on the real core: exporting, titles, and where the app was left. Everything is in a temporary folder.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::AppDirs;
use cb_types::{
    Capture, CoreEvent, DocId, DocMeta, EntryId, EntryOrigin, ExportFormat, InsertFormat, InsertTarget, SaveReason, Secrets,
};
use futures::executor::block_on;

struct App {
    core: CoreHandle,
    api: Arc<dyn CoreApi>,
    library: PathBuf,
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
    let library = dirs.default_library.clone();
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
    App { core, api, library }
}

impl App {
    fn stop(self) {
        block_on(self.api.shutdown(Duration::from_secs(3))).expect("shutdown");
        self.core.release_runtime(Duration::from_secs(1));
    }

    fn essay(&self, title: &str, text: &str) -> DocMeta {
        let meta = block_on(self.api.new_doc(None, title.into())).expect("new").meta;
        block_on(self.api.save_doc(meta.id, text.into(), SaveReason::Autosave)).expect("saved");
        self.meta(meta.id)
    }

    fn meta(&self, doc: DocId) -> DocMeta {
        let recent = block_on(self.api.recent_docs(0)).expect("recent");
        recent.into_iter().find(|d| d.meta.id == doc).expect("listed").meta
    }
}

const TEXT: &str = "## What attention wants\n\nWe speak of *paying* attention, and <u>mean</u> it: **they answer** \
                    [it](https://example.org/a?b=1&c=2).\n\n> Attention is the rarest form of generosity.\n\n- A child\n\
                    - A reader\n\n1. First\n2. Second\n";

#[test]
fn an_essay_becomes_a_word_file_with_the_words_on_screen() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let essay = app.essay("On boredom", "An older text.");
    let api = &app.api;

    // The text given is what is written, whatever is in the essay's own file.
    let out = tmp.path().join("On boredom.docx");
    let at = block_on(api.export_doc(essay.id, TEXT.into(), ExportFormat::Docx, out.clone())).expect("exported");
    assert_eq!(at, out);
    assert_eq!(std::fs::read_to_string(&essay.path).expect("read"), "An older text.");
    let bytes = std::fs::read(&out).expect("written");
    assert!(bytes.starts_with(b"PK") && essay.path.starts_with(&app.library));
    if let Some(keep) = std::env::var_os("CB_KEEP_EXPORT") {
        std::fs::copy(&out, keep).expect("kept");
    }

    // A name without the ending gets it, and never replaces a file nobody was asked about.
    let again = block_on(api.export_doc(essay.id, TEXT.into(), ExportFormat::Docx, tmp.path().join("On boredom")));
    assert_eq!(again.expect("exported"), tmp.path().join("On boredom 2.docx"));

    let page = block_on(api.print_doc(essay.id, TEXT.into())).expect("a page to print");
    let html = std::fs::read_to_string(page).expect("read");
    assert!(html.contains("<h1>On boredom</h1>"), "{html}");
    assert!(html.contains("<u>mean</u>") && html.contains("<em>paying</em>"), "{html}");
    app.stop();
}

#[test]
fn ignored_words_belong_to_their_essay() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let first = app(tmp.path());
    let (a, b) = (first.essay("One", "grumph").id, first.essay("Two", "grumph").id);
    for word in ["grumph", "blorf", "grumph"] {
        block_on(first.api.ignore_word(a, word.into())).expect("kept");
    }
    first.stop();
    let again = app(tmp.path());
    assert_eq!(block_on(again.api.ignored_words(a)).expect("read"), ["grumph", "blorf"]);
    assert!(block_on(again.api.ignored_words(b)).expect("read").is_empty());
    again.stop();
}

fn name(meta: &DocMeta) -> String {
    meta.path.file_name().expect("a name").to_string_lossy().into_owned()
}

#[test]
fn a_title_is_kept_as_it_was_typed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let first = app(tmp.path());
    let api = &first.api;
    let essay = first.essay("What is time?", "Time passes.");
    assert_eq!((essay.title.as_str(), name(&essay).as_str()), ("What is time?", "What is time.md"));

    // Only a mark more: the file stays where it is, and everyone hears of it.
    let events = api.subscribe();
    block_on(api.rename_path(essay.path.clone(), "What is time??".into())).expect("renamed");
    let told = loop {
        match block_on(events.next()).expect("events") {
            CoreEvent::DocMoved { title, from, to, .. } => break (title, from == to),
            _ => {}
        }
    };
    assert_eq!(told, ("What is time??".to_owned(), true));

    let to = block_on(api.rename_path(essay.path.clone(), "Being: \"why\"?".into())).expect("renamed");
    let essay = first.meta(essay.id);
    assert_eq!((essay.title.as_str(), name(&essay).as_str()), ("Being: \"why\"?", "Being- 'why'.md"));
    assert_eq!(to, essay.path);

    // Saving, the search, deleting and bringing back, and the next start leave it alone.
    let saved = block_on(api.save_doc(essay.id, "Nothing nothings.".into(), SaveReason::Explicit)).expect("saved");
    assert_eq!(saved.meta.title, essay.title);
    let hits = block_on(api.search_everything("nothings".into(), 5)).expect("search");
    assert_eq!(hits.iter().map(|h| h.title.as_str()).collect::<Vec<_>>(), ["Being: \"why\"?"]);
    let trashed = block_on(api.trash_path(to.clone())).expect("trashed");
    block_on(api.move_path(trashed, first.library.clone())).expect("back");
    let page = block_on(api.print_doc(essay.id, "Nothing.".into())).expect("a page");
    let html = std::fs::read_to_string(page).expect("read");
    assert!(html.contains("<h1>Being: &quot;why&quot;?</h1>") || html.contains("<h1>Being: \"why\"?</h1>"), "{html}");
    first.stop();

    let second = app(tmp.path());
    let opened = block_on(second.api.open_doc(to.clone())).expect("opens").meta;
    assert_eq!((opened.id, opened.title.as_str()), (essay.id, "Being: \"why\"?"));

    // Renamed in Explorer: the new file name is its title.
    let elsewhere = to.with_file_name("On nothing.md");
    std::fs::rename(&to, &elsewhere).expect("renamed outside");
    let opened = block_on(second.api.open_doc(elsewhere)).expect("opens").meta;
    assert_eq!(opened.title, "On nothing");
    second.stop();
}

#[test]
fn essays_from_before_titles_were_kept_show_their_file_name() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let library = tmp.path().join("library");
    std::fs::create_dir_all(&library).expect("library");
    std::fs::write(library.join("On boredom 2.md"), "Boredom.").expect("written");
    let app = app(tmp.path());
    let opened = block_on(app.api.open_doc(library.join("On boredom 2.md"))).expect("opens").meta;
    assert_eq!(opened.title, "On boredom 2");
    let saved = block_on(app.api.save_doc(opened.id, "More.".into(), SaveReason::Autosave)).expect("saved").meta;
    assert_eq!((saved.title.as_str(), &saved.path), ("On boredom 2", &opened.path));
    app.stop();
}

/// The Markdown files in a folder, with what is in them.
fn files(dir: &Path) -> Vec<(String, String)> {
    let Ok(all) = std::fs::read_dir(dir) else { return Vec::new() };
    let paths = all.map(|e| e.expect("an entry").path()).filter(|p| p.is_file());
    let mut files: Vec<_> = paths
        .map(|p| (p.file_name().expect("a name").to_string_lossy().into_owned(), std::fs::read_to_string(&p).expect("read")))
        .collect();
    files.sort();
    files
}

#[test]
fn a_new_essay_has_one_file_whatever_is_asked_at_once() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let api = &app.api;

    // Nothing was typed: no file, also when it is closed.
    block_on(api.close_doc(DocId::new(), None, None)).expect("closed");
    block_on(api.close_doc(DocId::new(), Some("  \n".into()), None)).expect("closed");
    assert_eq!(files(&app.library), []);

    // The first letter, the next ones and the closing, none waiting for the one before. The last words win.
    for n in 0..20 {
        let draft = DocId::new();
        let saves: Vec<_> =
            (1..8).map(|k| api.save_new_doc(draft, format!("Essay {n}, {}", "word ".repeat(k)), SaveReason::Autosave)).collect();
        let last = format!("# Essay {n}\n\nThe last word.");
        block_on(api.close_doc(draft, Some(last.clone()), Some(format!("Essay {n}")))).expect("closed");
        let made: std::collections::HashSet<_> =
            saves.into_iter().map(|s| block_on(s).expect("saved").meta.id).collect();
        assert_eq!(made.len(), 1);
        let meta = app.meta(*made.iter().next().expect("one"));
        assert_eq!(meta.title, format!("Essay {n}"));
        assert_eq!(std::fs::read_to_string(&meta.path).expect("read"), last);
    }
    assert_eq!(files(&app.library).len(), 20);
    app.stop();
}

#[test]
fn only_an_essay_without_a_word_and_a_name_is_put_away() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let api = &app.api;
    let trash = app.library.join(".trash");

    // From before: made by the app and never written in.
    let empty = app.essay("Untitled", "");
    block_on(api.close_doc(empty.id, None, None)).expect("closed");
    assert!(files(&app.library).is_empty());
    assert_eq!(files(&trash), [("Untitled.md".to_owned(), String::new())]);

    // Named, or with words in the file that the window does not know of, it stays.
    let named = app.essay("Notes for Ana", "");
    block_on(api.close_doc(named.id, None, None)).expect("closed");
    let other = app.essay("Untitled", "");
    std::fs::write(&other.path, "Written elsewhere.").expect("written");
    block_on(api.close_doc(other.id, None, None)).expect("closed");
    let left = files(&app.library);
    assert_eq!(left.iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["", "Written elsewhere."]);

    // A name a person gave is kept, whatever the first line says.
    block_on(api.name_after_text(other.id, "Written elsewhere".into())).expect("named");
    assert_eq!(name(&app.meta(other.id)), "Written elsewhere.md");
    block_on(api.rename_path(app.meta(other.id).path, "Mine".into())).expect("renamed");
    block_on(api.name_after_text(other.id, "Something else".into())).expect("left alone");
    assert_eq!(app.meta(other.id).title, "Mine");
    app.stop();
}

#[test]
fn what_was_open_is_remembered_without_what_is_gone() {
    use cb_types::{SessionState, TabState};
    let tmp = tempfile::tempdir().expect("tempdir");
    let first = app(tmp.path());
    let (a, b) = (first.essay("One", "1"), first.essay("Two", "2"));
    let kind = || TabState::ESSAY.to_owned();
    let tab = |target: String, caret| TabState { kind: kind(), target, caret, scroll_y: 1.5, right: false };
    let draft = DocId::new();
    let made = first.api.save_new_doc(draft, "Three".into(), SaveReason::Autosave);
    let session = SessionState {
        tabs: vec![tab(a.id.to_string(), 1), tab(b.id.to_string(), 0), tab(draft.to_string(), 5)],
        active: 1,
        library_visible: false,
        ..SessionState::default()
    };
    // The third one got its file only now.
    block_on(first.api.save_session(session)).expect("kept");
    let made = block_on(made).expect("made").meta;
    // A renamed essay is the same one; a deleted one is not there.
    block_on(first.api.rename_path(a.path, "Uno".into())).expect("renamed");
    std::fs::remove_file(&b.path).expect("gone");
    first.stop();

    let second = app(tmp.path());
    let back = block_on(second.api.session()).expect("the session");
    assert_eq!(back.tabs, [tab(a.id.to_string(), 1), tab(made.id.to_string(), 5)]);
    assert_eq!((back.active, back.library_visible), (0, false), "the one before the one that is gone");
    // Side by side: the only one on the left is gone, and the other has the whole width.
    let alone = tab(b.id.to_string(), 0);
    let beside = TabState { right: true, ..tab(a.id.to_string(), 1) };
    let tabs = vec![alone, beside];
    let session = SessionState { tabs, beside: Some(1), left_share: 0.3, ..SessionState::default() };
    block_on(second.api.save_session(session)).expect("kept");
    let back = block_on(second.api.session()).expect("the session");
    assert_eq!((back.tabs, back.active, back.beside, back.left_share), (vec![tab(a.id.to_string(), 1)], 0, None, 0.3));
    assert_eq!(block_on(second.api.open_essay(a.id)).expect("opens").meta.title, "Uno");
    second.stop();
}

/// What `insert_cited` would put in the essay.
fn cited(app: &App, target: InsertTarget, format: InsertFormat, before: &[&str]) -> String {
    let before = before.iter().map(|l| (*l).to_owned()).collect();
    let p = block_on(app.api.insert_cited(target, format, before)).expect("formatted");
    p.footnote_definition.map_or(p.text.clone(), |note| format!("{}\n\n{note}", p.text))
}

#[test]
fn a_quotation_brings_its_source_and_the_works_are_listed_once() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let note = |text: &str| {
        let c = Capture {
            id: EntryId::new(),
            text: text.into(),
            origin: EntryOrigin::QuickCapture,
            kind_hint: None,
            author: None,
            work: None,
            locator: None,
            user_source: None,
            tags: vec![],
            private: false,
            enrich: false,
            context: None,
        };
        let s = block_on(app.api.capture(c)).expect("kept");
        (InsertTarget::Entry(s.id), s.cite_key)
    };
    let (fear, fear_key) = note("\u{201c}We suffer more often in imagination.\u{201d} \u{2014} Seneca, Moral Letters, p. 13");
    let (time, time_key) = note("\u{201c}It is not that we have a short time.\u{201d} \u{2014} Seneca, Moral Letters, p. 1");
    let (thought, _) = note("Boredom is a hunger for attention.");

    let first = cited(&app, fear, InsertFormat::BlockQuote, &[]);
    assert_eq!(first, format!("> We suffer more often in imagination.[^{fear_key}]\n\n[^{fear_key}]: Seneca, *Moral Letters*, 13."));
    let second = cited(&app, time, InsertFormat::Footnote, &["1", &fear_key]);
    assert_eq!(second, format!("[^{time_key}]\n\n[^{time_key}]: Seneca, *Moral Letters*, 1."));
    assert_eq!(cited(&app, thought, InsertFormat::OwnWords { force_original: false }, &[]), "Boredom is a hunger for attention.");
    assert!(block_on(app.api.insert_cited(thought, InsertFormat::Footnote, vec![])).is_err(), "nothing is made up");

    // A reading from beside the essay, in no note, is known again.
    let reading = cb_types::Resource {
        id: cb_types::ResourceId::new(),
        kind: cb_types::ResourceKind::Paper,
        title: "The Bored Mind".into(),
        authors: vec!["John Eastwood".into(), "Alexandra Frischen".into()],
        year: Some(2012),
        venue: Some("Perspectives".into()),
        doi: Some("10.1177/1745".into()),
        url: "https://example.org/bored".into(),
        oa_url: None,
        snippet: None,
        citations: None,
        hits: vec![],
    };
    let full = block_on(app.api.cite_reading(reading.clone(), vec![])).expect("cited");
    assert!(full.contains("John Eastwood and Alexandra Frischen, \u{201c}The Bored Mind,\u{201d} *Perspectives* (2012), "), "{full}");
    let label = full[2..full.find(']').expect("a mark")].to_owned();
    let short = block_on(app.api.cite_reading(reading, vec![label.clone()])).expect("cited");
    assert!(short.ends_with(": Eastwood and Frischen, \u{201c}Bored Mind.\u{201d}"), "{short}");
    assert!(short.starts_with(&format!("[^{label}]")), "{short}");

    let text = format!("{first}\n\nA[^{time_key}] b[^{label}] c[^7].\n\n[^{time_key}]: x\n\n[^{label}]: y\n\n[^7]: z\n");
    let essay = app.essay("On fear", &text);
    let made = block_on(app.api.bibliography(essay.id, text)).expect("made");
    let works: Vec<&str> = made.works.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(works.len(), 2, "{works:?}");
    assert!(works[0].starts_with("Eastwood, John, and Alexandra Frischen.") && works[1] == "Seneca. *Moral Letters*.", "{works:?}");
    // What was made before is remembered when it is no longer cited.
    let later = block_on(app.api.bibliography(essay.id, "Nothing.".into())).expect("made");
    assert!(later.works.is_empty() && later.written.len() == 2);
    app.stop();
}

#[test]
fn a_book_read_beside_the_essay_is_cited_as_a_work() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let file = tmp.path().join("scan_12.pdf");
    std::fs::write(&file, b"%PDF-1.7").expect("a file");
    let book = block_on(app.api.open_book(file)).expect("opened");
    block_on(app.api.name_book(book.id, Some("Metaphysics".into()), Some("Aristotle".into()))).expect("named");

    let full = block_on(app.api.cite_book(book.id, "p. 214".into(), vec![])).expect("cited");
    assert_eq!(full, "[^aristotle-metaphysics_b]\n\n[^aristotle-metaphysics_b]: Aristotle, *Metaphysics*, 214.");
    let short = block_on(app.api.cite_book(book.id, "1028a10\u{2013}15".into(), vec!["aristotle-metaphysics_b".into()]))
        .expect("cited");
    assert!(short.ends_with(": Aristotle, *Metaphysics* 1028a10\u{2013}15."), "{short}");
    assert_eq!(block_on(app.api.cited_book("aristotle-metaphysics_b".into())).expect("looked up"), Some(book.id));
    assert_eq!(block_on(app.api.cited_book("aristotle-metaphysics".into())).expect("looked up"), None);

    // Another file with the same title is another work.
    let other = tmp.path().join("other.pdf");
    std::fs::write(&other, b"%PDF-1.7").expect("a file");
    let second = block_on(app.api.open_book(other)).expect("opened");
    block_on(app.api.name_book(second.id, Some("Metaphysics".into()), Some("Aristotle".into()))).expect("named");
    let again = block_on(app.api.cite_book(second.id, "p. 3".into(), vec![])).expect("cited");
    assert!(again.starts_with("[^aristotle-metaphysics_b2]"), "{again}");

    let text = format!("\u{201c}All men by nature\u{201d}{full}\n");
    let essay = app.essay("On knowing", &text);
    let made = block_on(app.api.bibliography(essay.id, text)).expect("made");
    let works: Vec<&str> = made.works.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(works, ["Aristotle. *Metaphysics*."], "{works:?}");
    app.stop();
}

#[test]
fn a_book_named_after_it_was_cited_stays_one_work() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = app(tmp.path());
    let file = tmp.path().join("scan_12.pdf");
    std::fs::write(&file, b"%PDF-1.7").expect("a file");
    let book = block_on(app.api.open_book(file)).expect("opened");
    let first = block_on(app.api.cite_book(book.id, "p. 3".into(), vec![])).expect("cited");
    assert!(first.ends_with("]: *scan\\_12*, 3."), "unnamed, it is cited by the name of its file: {first}");
    let key = first.trim_start_matches("[^").split(']').next().unwrap_or_default().to_owned();

    // Named afterwards, the bibliography has the name it has now.
    block_on(app.api.name_book(book.id, Some("Metaphysics".into()), Some("Aristotle".into()))).expect("named");
    let text = format!("One{first}\n");
    let essay = app.essay("On first things", &text);
    let named = block_on(app.api.bibliography(essay.id, text)).expect("made");
    let works: Vec<&str> = named.works.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(works, ["Aristotle. *Metaphysics*."], "{works:?}");

    // Cited again, it keeps its key, and the two footnotes are one work.
    let second = block_on(app.api.cite_book(book.id, "p. 4".into(), vec![])).expect("cited");
    assert!(second.starts_with(&format!("[^{key}]")), "{second}");
    assert!(second.ends_with("]: Aristotle, *Metaphysics*, 4."), "{second}");
    let text = format!("One{first}\n\nTwo{second}\n");
    let both = block_on(app.api.bibliography(essay.id, text)).expect("made");
    assert_eq!(both.works.len(), 1, "{:?}", both.works);
    assert_eq!(block_on(app.api.cited_book(key)).expect("looked up"), Some(book.id));

    // The places of an EPUB, which has no pages, stay as they are.
    for (place, note) in [("bk. VII", "Aristotle, *Metaphysics*, bk. VII."), ("bk. I, ch. 2", "Aristotle, *Metaphysics*, bk. I, ch. 2.")] {
        let cited = block_on(app.api.cite_book(book.id, place.into(), vec![])).expect("cited");
        assert!(cited.ends_with(&format!("]: {note}")), "{place}: {cited}");
    }
    app.stop();
}
