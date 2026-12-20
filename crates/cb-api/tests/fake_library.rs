//! FakeCore's in-memory library: tree, documents, DocId-preserving moves, name clashes, read-only files, saves and
//! snapshots, external changes, recovery, folios, exports.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cb_api::{CoreApi, fake};
use cb_types::{
    CiteStyle, CollectionKind, CoreEvent, ExportFormat, Folio, InsertFormat, InsertTarget,
    LibraryNodeView, RecoveryChoice, SaveReason, kept,
};
use common::{capture, err, get, wait_for};

fn sample() -> (Arc<dyn CoreApi>, PathBuf) {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let root = script.library[0].path.parent().expect("root").to_path_buf();
    (fake::start(script), root)
}

fn find<'a>(nodes: &'a [LibraryNodeView], path: &Path) -> Option<&'a LibraryNodeView> {
    nodes.iter().find_map(|n| {
        if n.path == path {
            Some(n)
        } else {
            find(&n.children, path)
        }
    })
}

#[test]
fn tree_mirrors_the_script_and_settings_point_at_it() {
    let (api, root) = sample();
    assert_eq!(get(api.settings()).library_dir, root);
    let tree = get(api.library_tree());
    let names: Vec<&str> = tree.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(
        names,
        ["Archive", "Drafts", "Essays", "Reading log.md"],
        "folders first, then files, by name"
    );
    let archive = find(&tree, &root.join("Archive")).expect("archive");
    assert!(archive.cloud_only && archive.is_dir);
    let essay = find(&tree, &root.join("Essays").join("On Attention.md")).expect("essay");
    assert_eq!(essay.words, Some(1_200));
    assert!(!essay.is_dir && essay.children.is_empty());
}

#[test]
fn opening_assigns_one_docid_per_file() {
    let (api, root) = sample();
    let path = root.join("Essays").join("On Attention.md");
    let a = get(api.open_doc(path.clone()));
    let b = get(api.open_doc(path.clone()));
    assert_eq!(a.meta.id, b.meta.id);
    assert_eq!(a.meta.title, "On Attention");
    assert!(a.markdown && a.read_only.is_none() && a.recovery.is_none());
    assert!(a.text.starts_with("# On Attention"));
    let other = get(api.open_doc(root.join("Reading log.md")));
    assert_ne!(other.meta.id, a.meta.id);
    assert!(
        err(api.open_doc(root.join("Essays")))
            .title
            .contains("Not opened")
    );
    assert!(
        err(api.open_doc(root.join("missing.md")))
            .title
            .contains("Not found")
    );
}

#[test]
fn a_non_utf8_file_opens_read_only_and_refuses_saves() {
    let (api, root) = sample();
    let path = root.join("Drafts").join("old notes (1252).txt");
    let opened = get(api.open_doc(path.clone()));
    assert!(opened.read_only.is_some(), "lossy files open read-only");
    assert!(!opened.markdown, ".txt is plain text");
    assert!(opened.text.contains('\u{FFFD}'));
    assert!(
        err(api.save_doc(opened.meta.id, "edited".into(), SaveReason::Explicit))
            .detail
            .contains("Save As")
    );
    let copy = root.join("Drafts").join("old notes (utf-8).md");
    let saved = get(api.save_doc_as(opened.meta.id, "edited".into(), copy.clone()));
    assert_eq!(saved.meta.path, copy);
    let reopened = get(api.open_doc(copy));
    assert!(reopened.read_only.is_none());
}

#[test]
fn moves_keep_the_docid_emit_doc_moved_and_dedupe_names() {
    let (api, root) = sample();
    let events = api.subscribe();
    let drafts = root.join("Drafts");
    let talk = drafts.join("Notes toward a talk.md");
    let doc = get(api.open_doc(talk.clone())).meta.id;

    // Renaming keeps the extension when the new name has none.
    let renamed = get(api.rename_path(talk.clone(), "A talk".into()));
    assert_eq!(renamed, drafts.join("A talk.md"));
    let moved = wait_for(
        &events,
        Duration::from_secs(2),
        |e| matches!(e, CoreEvent::DocMoved { doc: d, .. } if *d == doc),
    );
    let Some(CoreEvent::DocMoved {
        from, to, trashed, ..
    }) = moved
    else {
        panic!("no DocMoved")
    };
    assert_eq!(
        (from, to.clone(), trashed),
        (talk.clone(), renamed.clone(), false)
    );

    // A clash gets " 2".
    let clash = get(api.new_doc(Some(drafts.clone()), "A talk".into()));
    assert_eq!(clash.meta.path, drafts.join("A talk 2.md"));

    // Moving the whole folder moves the document inside it.
    let essays = root.join("Essays");
    let new_home = get(api.move_path(drafts.clone(), essays.clone()));
    assert_eq!(new_home, essays.join("Drafts"));
    let inside = new_home.join("A talk.md");
    assert_eq!(get(api.open_doc(inside.clone())).meta.id, doc);
    assert!(
        err(api.move_path(essays.clone(), new_home.clone()))
            .title
            .contains("Not moved")
    );
    assert!(
        err(api.rename_path(root.clone(), "x".into()))
            .title
            .contains("Not found"),
        "the root can't be renamed"
    );
    assert!(
        err(api.rename_path(inside.clone(), "  ".into()))
            .title
            .contains("Not renamed")
    );

    // Trash keeps the id too, and hides the file from the tree.
    let trashed_path = get(api.trash_path(inside.clone()));
    assert!(trashed_path.starts_with(root.join(".trash")));
    let t = wait_for(
        &events,
        Duration::from_secs(2),
        |e| matches!(e, CoreEvent::DocMoved { trashed: true, doc: d, .. } if *d == doc),
    );
    assert!(t.is_some());
    assert!(find(&get(api.library_tree()), &trashed_path).is_none());
    assert!(get(api.library_tree()).iter().all(|n| n.name != ".trash"));
    let recent = |id| get(api.recent_docs(0)).into_iter().find(|r| r.meta.id == id);
    assert!(recent(doc).is_none(), "what is in the trash is not listed");
    let back = get(api.move_path(trashed_path, essays));
    assert_eq!(recent(doc).expect("listed again").meta.path, back);
}

#[test]
fn saves_snapshots_and_external_changes() {
    let (api, root) = sample();
    let path = root.join("Reading log.md");
    let opened = get(api.open_doc(path.clone()));
    let doc = opened.meta.id;
    assert!(!get(api.text_in_file(doc)).changed);
    let auto = get(api.save_doc(
        doc,
        "# Reading log\n\nOne book.\n".into(),
        SaveReason::Autosave,
    ));
    assert!(!auto.snapshot, "autosaves take no snapshot");
    assert_eq!(auto.meta.word_count, 5);
    let explicit = get(api.save_doc(
        doc,
        "# Reading log\n\nTwo books.\n".into(),
        SaveReason::Explicit,
    ));
    assert!(explicit.snapshot);
    let same = get(api.save_doc(
        doc,
        "# Reading log\n\nTwo books.\n".into(),
        SaveReason::Explicit,
    ));
    assert!(!same.snapshot, "an unchanged text takes no second snapshot");
    let snaps = get(api.snapshots(doc));
    assert_eq!(snaps.iter().map(|s| s.reason.as_str()).collect::<Vec<_>>(), [kept::SAVED, kept::OPENED]);
    assert_eq!(
        get(api.snapshot_text(doc, snaps[0].id)),
        "# Reading log\n\nTwo books.\n"
    );
    assert_eq!(get(api.snapshot_text(doc, snaps[1].id)), opened.text, "as it was before it was changed");
    // Another program writes the file (here: an export onto the same path).
    get(api.export_doc(
        doc,
        "# Reading log\n\nChanged elsewhere.\n".into(),
        ExportFormat::Markdown,
        path.clone(),
    ));
    let there = get(api.text_in_file(doc));
    assert_eq!((there.text.as_str(), there.changed), ("# Reading log\n\nChanged elsewhere.\n", true));
    assert!(err(api.save_doc(doc, "Mine.\n".into(), SaveReason::Autosave)).is_changed_elsewhere());
    assert_eq!(get(api.text_in_file(doc)).text, there.text, "it stays");
    assert_eq!(get(api.open_essay(doc)).recovery.expect("kept").journal_text, "Mine.\n");
    assert!(!get(api.text_in_file(doc)).changed, "reloading takes the disk text");
    let print = get(api.print_doc(doc, "# Print <me>".into()));
    assert!(print.extension().is_some_and(|e| e == "html"));
    let html_dest = root.join("Reading log.html");
    get(api.export_doc(doc, "a < b".into(), ExportFormat::Html, html_dest.clone()));
    assert!(
        find(&get(api.library_tree()), &html_dest).is_some(),
        "exports into the library appear in the tree"
    );
    assert!(
        err(api.export_doc(
            doc,
            "x".into(),
            ExportFormat::Markdown,
            root.join("No such folder").join("x.md")
        ))
        .title
        .contains("Not found")
    );
}

#[test]
fn recovery_journal_is_offered_on_open_and_cleared_by_a_save() {
    let (api, root) = sample();
    let path = root.join("Essays").join("The Uses of Boredom.md");
    let doc = get(api.open_doc(path.clone())).meta.id;
    let registry = api.recovery();
    registry.update(doc, path.clone(), Arc::from("unsaved draft"), 3);
    registry.update(doc, path.clone(), Arc::from("older revision"), 2);
    assert_eq!(registry.flush_all_sync(), 1);
    assert_eq!(
        registry.flush_all_sync(),
        0,
        "an unchanged slot is not journaled twice"
    );
    let reopened = get(api.open_doc(path.clone()));
    let item = reopened.recovery.expect("the journal is offered on open");
    assert_eq!(
        item.journal_text, "unsaved draft",
        "older revisions never replace newer text"
    );
    assert_eq!(
        get(api.resolve_recovery(doc, RecoveryChoice::Restore)).as_deref(),
        Some("unsaved draft")
    );
    assert_eq!(
        get(api.recovery_items()).len(),
        1,
        "Restore keeps the journal until the next save"
    );
    get(api.save_doc(doc, "unsaved draft".into(), SaveReason::Explicit));
    registry.saved(doc, 3);
    assert!(
        get(api.recovery_items()).is_empty(),
        "a save clears the journal"
    );
    assert!(
        err(api.resolve_recovery(doc, RecoveryChoice::Restore))
            .title
            .contains("Not found")
    );
    assert_eq!(
        get(api.resolve_recovery(doc, RecoveryChoice::Discard)),
        None
    );
}

#[test]
fn folios_hold_what_is_set_aside_and_stay_while_their_document_exists() {
    let (api, root) = sample();
    let opened = get(api.new_doc(Some(root.join("Essays")), "On Habit".into()));
    assert_eq!((opened.meta.title.as_str(), opened.text.as_str()), ("On Habit", ""));
    let doc = opened.meta.id;
    let e = capture(&api, "Habits are attention made cheap");
    let payload = get(api.format_insert(
        InsertTarget::Entry(e.id),
        InsertFormat::InlineQuote,
        CiteStyle::Mla,
    ));
    get(api.record_insertion(doc, payload.clone()));
    get(api.record_insertion(doc, payload));
    let detail = get(api.entry_detail(e.id)).expect("entry");
    assert_eq!(
        detail.placements.len(),
        1,
        "recording the same insertion twice houses it once"
    );
    assert_eq!(detail.summary.placed_in_docs, 1);
    assert_eq!(get(api.folio(doc)), Folio::default(), "using a note does not set it aside");
    let folio = get(api.create_collection("On Habit".into(), CollectionKind::Folio { doc }));
    let other = capture(&api, "Attention is a muscle");
    get(api.add_to_collection(folio.id, e.id));
    get(api.add_to_collection(folio.id, other.id));
    get(api.reorder_collection(folio.id, other.id, None));
    let aside = |api: &dyn CoreApi| -> Vec<_> {
        get(api.folio(doc)).notes.iter().map(|n| (n.entry.id, n.in_text)).collect()
    };
    assert_eq!(aside(&*api), [(other.id, false), (e.id, true)]);
    get(api.delete_entry(other.id, cb_types::DeleteMode::SoftDelete));
    assert_eq!(aside(&*api), [(e.id, true)]);
    get(api.delete_entry(other.id, cb_types::DeleteMode::Restore));
    assert_eq!(aside(&*api), [(other.id, false), (e.id, true)], "back in its place");
    assert!(
        err(api.remove_collection(folio.id))
            .title
            .contains("Not removed")
    );
    let same = get(api.create_collection("Another".into(), CollectionKind::Folio { doc }));
    assert_eq!((same.id, same.name.as_str()), (folio.id, "On Habit"), "an essay has one");
    assert!(
        err(api.record_insertion(
            cb_types::DocId::new(),
            get(api.format_insert(
                InsertTarget::Entry(e.id),
                InsertFormat::Link,
                CiteStyle::Mla
            ))
        ))
        .title
        .contains("Not found")
    );
    let smart = get(api.create_collection(
        "Habits".into(),
        CollectionKind::Smart {
            query: "habits attention".into(),
        },
    ));
    assert_eq!(
        get(api.collections())
            .iter()
            .find(|c| c.id == smart.id)
            .map(|c| c.count),
        Some(1)
    );
    assert!(
        err(api.add_to_collection(smart.id, e.id))
            .title
            .contains("Not added")
    );
}

#[test]
fn spell_config_and_new_docs_in_missing_folders() {
    let (api, root) = sample();
    let spell = get(api.spell_config());
    assert_eq!(spell.language, "en_US");
    // cb-spell creates the user dictionary's folder when a word is learned: it must never point into the (sample)
    // library, which is a real path on the C: drive (§5.2 keeps it at <data>\dict\user.dic).
    assert!(spell.dictionary.is_none());
    assert!(
        !spell.user_dict.starts_with(&root) && spell.user_dict.starts_with(std::env::temp_dir()),
        "user dictionary at {}",
        spell.user_dict.display()
    );
    assert!(
        spell
            .user_dict
            .ends_with(Path::new("dict").join("user.dic"))
    );
    assert!(
        err(api.new_doc(Some(root.join("Nowhere")), "x".into()))
            .title
            .contains("Not found")
    );
    assert!(err(api.create_folder(root.clone(), "Ideas: new?".into())).detail.contains("can't contain"));
    let folder = get(api.create_folder(root.clone(), " Ideas new. ".into()));
    assert_eq!(folder, root.join("Ideas new"));
    let untitled = get(api.new_doc(Some(folder.clone()), "   ".into()));
    assert_eq!(untitled.meta.path, folder.join("Untitled.md"));
}

#[test]
fn reserved_names_are_refused_and_names_compare_without_case() {
    let (api, root) = sample();
    let essays = root.join("Essays");
    for name in [
        ".trash", ".TRASH", "NUL", "com1", "Lpt9.txt", "con.md", ". .", "..",
    ] {
        let e = err(api.create_folder(root.clone(), name.into()));
        assert!(e.title.contains("another name"), "{name:?}: {e}");
        let e = err(api.rename_path(essays.clone(), name.into()));
        assert!(e.title.contains("another name"), "{name:?}: {e}");
    }
    assert!(
        find(&get(api.library_tree()), &essays).is_some(),
        "refused renames change nothing"
    );
    assert_eq!(
        get(api.create_folder(root.clone(), "COM10".into())),
        root.join("COM10"),
        "only COM1-COM9 are device names"
    );

    // NTFS: "essays" is the same folder as "Essays".
    assert!(err(api.create_folder(root.clone(), "essays".into())).is_name_taken());
    let attention = essays.join("On Attention.md");
    let doc = get(api.open_doc(attention.clone())).meta.id;
    let renamed = get(api.rename_path(essays.clone(), "ESSAYS".into()));
    assert_eq!(
        renamed,
        root.join("ESSAYS"),
        "a case-only rename keeps the name"
    );
    assert_eq!(
        get(api.open_doc(renamed.join("On Attention.md"))).meta.id,
        doc
    );

    // A title that is a device name still makes a document, under a name Windows accepts.
    let con = get(api.new_doc(Some(root.clone()), "Con".into()));
    assert_eq!(con.meta.path, root.join("Con_.md"));
}

#[test]
fn every_file_is_on_the_shelf_once_also_one_that_came_later() {
    let (api, root) = sample();
    let shelf = get(api.shelf());
    let essays = shelf.folders.iter().position(|f| f.path == root.join("Essays")).expect("the folder");
    let attention = shelf.essays.iter().find(|e| e.path == root.join("Essays").join("On Attention.md")).expect("there");
    assert_eq!(attention.folder.map(|ix| ix as usize), Some(essays));
    assert_eq!(get(api.shelf()), shelf);

    // An export is how a file comes in from outside here. It is older than what is begun in the app.
    let later = root.join("Essays").join("Untitled.md");
    get(api.export_doc(attention.id, String::new(), cb_types::ExportFormat::Markdown, later.clone()));
    let now = get(api.shelf());
    assert_eq!(now.essays.len(), shelf.essays.len() + 1);
    let theirs = now.essays.iter().find(|e| e.path == later).expect("there").id;
    get(api.close_doc(theirs, None, None));
    assert_eq!(get(api.shelf()), now, "a blank one of another program stays");
    let ours = get(api.save_new_doc(cb_types::DocId::new(), "Ours.".into(), SaveReason::Autosave)).meta.id;
    assert_eq!(get(api.shelf()).essays.first().map(|e| e.id), Some(ours));
}

#[test]
fn save_as_never_gives_two_documents_one_file() {
    let (api, root) = sample();
    let log = get(api.open_doc(root.join("Reading log.md"))).meta.id;
    let talk_path = root.join("Drafts").join("Notes toward a talk.md");
    let talk = get(api.open_doc(talk_path.clone())).meta.id;
    let e = err(api.save_doc_as(log, "mine".into(), talk_path.clone()));
    assert!(e.detail.contains("Another document"), "{e}");
    let e = err(api.save_doc_as(
        log,
        "mine".into(),
        root.join("Drafts").join("NOTES TOWARD A TALK.md"),
    ));
    assert!(
        e.detail.contains("Another document"),
        "case does not matter: {e}"
    );
    assert_eq!(get(api.open_doc(talk_path)).meta.id, talk);
    // Saving onto its own file is a plain save.
    let own = get(api.save_doc_as(log, "mine".into(), root.join("Reading log.md")));
    assert_eq!(own.meta.id, log);
}

#[test]
fn sample_placements_point_at_the_library_documents() {
    let mut script = fake::sample_script();
    script.latency = Duration::ZERO;
    let root = script.library[0].path.parent().expect("root").to_path_buf();
    let placed: Vec<(cb_types::EntryId, cb_types::DocId, String)> = script
        .entries
        .iter()
        .flat_map(|e| {
            e.placements
                .iter()
                .map(|p| (e.summary.id, p.doc, p.doc_title.clone()))
        })
        .collect();
    let api = fake::start(script);
    let opened = get(api.open_doc(root.join("Essays").join("On Attention.md")));
    let in_attention: Vec<_> = placed
        .iter()
        .filter(|(_, _, title)| title == "On Attention")
        .collect();
    assert!(
        !in_attention.is_empty(),
        "the sample places entries in On Attention"
    );
    assert!(
        in_attention
            .iter()
            .all(|(_, doc, _)| *doc == opened.meta.id),
        "placements and the opened document share one DocId"
    );
    let folio = get(api.collections())
        .into_iter()
        .find(|c| {
            c.kind
                == CollectionKind::Folio {
                    doc: opened.meta.id,
                }
        })
        .expect("the placed document has a folio");
    assert_eq!(folio.name, "On Attention");
    assert!(folio.count > 0);
    let opened_before = get(api.recent_docs(0));
    assert_eq!(
        opened_before.len(),
        1,
        "pre-bound documents are not recent until opened"
    );
}
