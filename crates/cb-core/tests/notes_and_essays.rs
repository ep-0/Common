//! Which essays use a note, and moving the essays to another folder, on the real core in a temp folder.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cb_api::CoreApi;
use cb_core::{CoreConfig, CoreHandle, KillSwitch, new_recovery_registry, start};
use cb_settings::{AppDirs, Secrets};
use cb_types::{
    Capture, CiteStyle, CollectionKind, DocId, EntryId, EntryOrigin, EntryPatch, InsertFormat, InsertTarget, SaveReason, Settings,
    StatedSource,
};
use futures::executor::block_on;

/// The core on the folders in `root`, which are the same from one start to the next.
fn core(root: &Path, change: impl FnOnce(&mut Settings)) -> (CoreHandle, Arc<dyn CoreApi>, Settings) {
    let dirs = AppDirs::under(&root.join("app")).0;
    dirs.ensure().expect("folders");
    let mut settings = cb_settings::recommended(&dirs);
    settings.library_dir = root.join("Essays");
    settings.models.allow_spawn = false;
    settings.models.ollama_url = Some("http://127.0.0.1:1".into());
    settings.models.embedding = None;
    settings.enrichment.auto_enrich = false;
    settings.network.offline = true;
    change(&mut settings);
    let recovery = new_recovery_registry(&dirs);
    let core = start(CoreConfig {
        dirs,
        settings: settings.clone(),
        secrets: Secrets::default(),
        worker_threads: 2,
        kill: KillSwitch::new(),
        recovery,
        env_ollama_host: None,
    })
    .expect("core starts");
    let api = core.api();
    (core, api, settings)
}

fn end(core: CoreHandle) {
    block_on(core.api().shutdown(Duration::from_secs(3))).expect("shutdown");
    core.release_runtime(Duration::from_secs(1));
}

fn note(api: &Arc<dyn CoreApi>, text: &str) -> EntryId {
    let note = Capture {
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
        enrich: true,
        context: None,
    };
    block_on(api.capture(note)).expect("note").id
}

fn save(api: &Arc<dyn CoreApi>, doc: DocId, text: &str) {
    block_on(api.save_doc(doc, text.into(), SaveReason::Explicit)).expect("saved");
}

fn used_in(api: &Arc<dyn CoreApi>, id: EntryId) -> Vec<String> {
    let note = block_on(api.entry_detail(id)).expect("detail").expect("the note");
    note.placements.into_iter().map(|p| p.doc_title).collect()
}

#[test]
fn a_note_is_used_while_its_words_are_in_the_essay() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (core, api, _) = core(tmp.path(), |_| {});
    let words = "What has been and what will be are not, and what is has no length at all.";
    let id = note(&api, words);
    let doc = block_on(api.new_doc(None, "On time".into())).expect("essay").meta.id;
    let own = InsertFormat::OwnWords { force_original: false };
    let payload = block_on(api.format_insert(InsertTarget::Entry(id), own, CiteStyle::Pandoc)).expect("insert");
    assert!(used_in(&api, id).is_empty());
    block_on(api.record_insertion(doc, payload)).expect("recorded");
    assert_eq!(used_in(&api, id), ["On time"]);

    save(&api, doc, &format!("So I begin.\n\n{words}\n"));
    assert_eq!(used_in(&api, id), ["On time"]);
    // People work on the words.
    save(&api, doc, "So I begin.\n\nWhat has been and what will be are not, and what is has no length.\n");
    assert_eq!(used_in(&api, id), ["On time"]);
    save(&api, doc, "So I begin.\n");
    assert!(used_in(&api, id).is_empty());
    // Undo, or cut and paste.
    save(&api, doc, &format!("{words}\n\nSo I begin.\n"));
    assert_eq!(used_in(&api, id), ["On time"]);
    end(core);
}

#[test]
fn the_source_of_a_quotation_follows_its_text_until_they_give_one() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (core, api, _) = core(tmp.path(), |_| {});
    let id = note(&api, "\"We suffer more often in imagination than in reality.\" \u{2014} Seneca, Letters, 13");
    let now = |api: &Arc<dyn CoreApi>| block_on(api.entry_detail(id)).expect("detail").expect("the note");
    assert_eq!(now(&api).source.in_words().as_deref(), Some("Seneca, Letters, 13"));
    let text = "\"We suffer more often in imagination than in reality.\" \u{2014} Seneca, Moral Letters, 13";
    block_on(api.edit_original(id, text.into())).expect("edited");
    let d = now(&api);
    assert_eq!((d.summary.display_text.as_str(), d.source.work.as_deref()), (text, Some("Moral Letters")));
    let theirs = StatedSource { author: Some("Seneca".into()), work: Some("Letters to Lucilius, Book 2".into()), place: None };
    let patch = EntryPatch { source: Some(theirs.clone()), ..EntryPatch::default() };
    block_on(api.patch_entry(id, patch)).expect("source");
    block_on(api.edit_original(id, text.replace("Moral ", "The "))).expect("edited again");
    assert_eq!(now(&api).source, theirs, "what they gave stays");
    // A comma in a title does not cut it.
    let quoted = block_on(api.insert_cited(InsertTarget::Entry(id), InsertFormat::BlockQuote, vec![])).expect("insert");
    let footnote = quoted.footnote_definition.expect("a footnote");
    assert!(footnote.contains("*Letters to Lucilius, Book 2*"), "{footnote}");
    end(core);
}

#[test]
fn a_thought_beside_a_passage_is_no_part_of_the_quotation() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (core, api, _) = core(tmp.path(), |_| {});
    let passage = |text: &str, work: Option<&str>| {
        let kept = Capture {
            id: EntryId::new(),
            text: text.into(),
            origin: EntryOrigin::QuickCapture,
            kind_hint: Some((cb_types::EntryKind::Excerpt, cb_types::Provenance::User)),
            author: None,
            work: work.map(str::to_owned),
            locator: None,
            user_source: None,
            tags: vec![],
            private: false,
            enrich: false,
            context: None,
        };
        let id = block_on(api.capture(kept)).expect("note").id;
        block_on(api.insert_cited(InsertTarget::Entry(id), InsertFormat::BlockQuote, vec![])).expect("insert")
    };
    let words = "\u{201C}Nothing happens to time itself.\u{201D}";
    // From a window without a name, and from a document whose name is not read as one.
    let nameless = passage(&format!("{words}\n\nIs that so?"), None);
    assert_eq!(nameless.text, "> Nothing happens to time itself.");
    let named = passage(&format!("My thought first.\n\n{words}\n\u{2014} On time\n\nIs that so?"), Some("On time"));
    assert!(named.text.starts_with("> Nothing happens to time itself.[^"), "{}", named.text);
    assert!(!named.text.contains("that so") && !named.text.contains("thought first"), "{}", named.text);
    assert!(named.footnote_definition.is_some_and(|n| n.contains("On time")));
    // Without marks all of it was selected.
    assert_eq!(passage("Nothing happens to time itself.", None).text, "> Nothing happens to time itself.");
    end(core);
}

#[test]
fn a_source_given_in_the_same_save_as_a_new_text_stays() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (core, api, _) = core(tmp.path(), |_| {});
    let text = "\"We suffer more often in imagination than in reality.\" \u{2014} Senecca, Letters";
    let given = StatedSource { author: Some("Seneca".into()), work: Some("Moral Letters".into()), place: Some("13".into()) };
    for _ in 0..10 {
        let id = note(&api, text);
        // Both at once, as the form of a note writes them.
        let patched = api.patch_entry(id, EntryPatch { source: Some(given.clone()), ..EntryPatch::default() });
        let edited = api.edit_original(id, text.replace("Senecca", "Seneca"));
        block_on(patched).expect("source");
        block_on(edited).expect("text");
        let now = block_on(api.entry_detail(id)).expect("detail").expect("the note");
        assert_eq!(now.source, given);
    }
    end(core);
}

#[test]
fn the_year_of_a_reading_is_cited_and_a_number_typed_as_the_place_is_a_page() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (core, api, _) = core(tmp.path(), |_| {});
    let reading = cb_types::NoteSource {
        author: Some("Derek Parfit and Mary Warnock and Anthony Kenny and Peter Singer".into()),
        work: "Reasons and Persons".into(),
        year: Some(1984),
    };
    // As the box keeps a note that was begun from a reading.
    let note = Capture {
        id: EntryId::new(),
        text: "Identity is not what matters in survival.".into(),
        origin: EntryOrigin::QuickCapture,
        kind_hint: Some((cb_types::EntryKind::Quote, cb_types::Provenance::User)),
        author: reading.author.clone(),
        work: Some(reading.work.clone()),
        locator: None,
        user_source: Some(reading.line()),
        tags: vec![],
        private: false,
        enrich: false,
        context: None,
    };
    let id = block_on(api.capture(note)).expect("note").id;
    let footnote = || {
        let quoted = block_on(api.insert_cited(InsertTarget::Entry(id), InsertFormat::BlockQuote, vec![])).expect("insert");
        quoted.footnote_definition.expect("a footnote")
    };
    let full = "Derek Parfit et al., *Reasons and Persons* (1984)";
    assert!(footnote().contains(&format!("{full}.")), "{}", footnote());

    let given = |work: &str| {
        let source = StatedSource { author: reading.author.clone(), work: Some(work.into()), place: Some("1780".into()) };
        block_on(api.patch_entry(id, EntryPatch { source: Some(source), ..EntryPatch::default() })).expect("source");
    };
    given("Reasons and Persons");
    assert!(footnote().contains(&format!("{full}, 1780.")), "{}", footnote());
    // Another work is of another year.
    given("On What Matters");
    assert!(footnote().contains("*On What Matters*, 1780."), "{}", footnote());
    end(core);
}

#[test]
fn essays_move_at_the_next_start_and_replace_nothing() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let there = tmp.path().join("Elsewhere");
    std::fs::create_dir_all(&there).expect("folder");
    std::fs::write(there.join("On time.md"), "Someone else's.").expect("file");
    let (first, api, _) = core(tmp.path(), |_| {});
    let doc = block_on(api.new_doc(None, "On time".into())).expect("essay").meta;
    save(&api, doc.id, "Mine.\n");
    let deleted = block_on(api.new_doc(None, "What is time?".into())).expect("essay").meta;
    block_on(api.trash_path(deleted.path)).expect("deleted");
    block_on(api.keep_essays_in(there.clone(), true)).expect("asked");
    assert!(doc.path.exists(), "nothing moves while the app is open");
    let folder = block_on(api.settings()).expect("settings").library_dir;
    end(first);

    let (second, api, _) = core(tmp.path(), |s| s.library_dir = folder);
    let recent = block_on(api.recent_docs(10)).expect("recent");
    let moved = recent.iter().find(|d| d.meta.id == doc.id).expect("the same essay");
    let now = block_on(api.essays_folder()).expect("folder").now;
    assert!(moved.meta.path.starts_with(&now), "{:?} is not in {now:?}", moved.meta.path);
    assert_eq!(std::fs::read_to_string(&moved.meta.path).expect("text").trim(), "Mine.");
    assert_eq!(std::fs::read_to_string(there.join("On time.md")).expect("text"), "Someone else's.");
    // What was deleted is known by its title there too, and comes back.
    let item = block_on(api.trash()).expect("trash").pop().expect("in it");
    assert!(item.title == "What is time?" && item.deleted_at.is_some(), "{item:?}");
    block_on(api.restore_from_trash(item.what)).expect("restored");
    let back = block_on(api.open_essay(deleted.id)).expect("there").meta;
    assert_eq!((back.title.as_str(), back.path.parent()), ("What is time?", Some(now.as_path())));
    end(second);
}

#[test]
fn an_empty_essay_with_notes_set_aside_for_it_is_not_put_away() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let (core, api, _) = core(tmp.path(), |_| {});
    let id = note(&api, "Time is a river.");
    let meta = block_on(api.new_doc(None, "Untitled".into())).expect("essay").meta;
    let folio = block_on(api.create_collection("Untitled".into(), CollectionKind::Folio { doc: meta.id })).expect("folio");
    block_on(api.add_to_collection(folio.id, id)).expect("set aside");
    block_on(api.close_doc(meta.id, None, None)).expect("closed");
    assert!(meta.path.exists(), "the notes gathered for it can be found");
    let aside = block_on(api.folio(meta.id)).expect("folio");
    assert_eq!(aside.notes.iter().map(|n| (n.entry.id, n.in_text)).collect::<Vec<_>>(), [(id, false)]);

    block_on(api.remove_from_collection(folio.id, id)).expect("taken out");
    block_on(api.close_doc(meta.id, None, None)).expect("closed");
    assert!(!meta.path.exists());
    end(core);
}
