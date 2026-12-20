//! No words are lost: an essay that another program changes, text that was not saved, older versions, and passages put
//! aside.

mod common;

use cb_types::{DocId, ExportFormat, SaveReason, kept};
use cb_ui_kit::Screen;
use cb_ui_richtext::RichTextView;
use cb_ui_screens::{EssayScreen, HistoryScreen};
use common::{H, control_names, futures_block, open, path_of, press_named, type_text};
use gpui_kit::{Entity, Focusable as _};

/// An open essay whose file says `text`, with the keyboard in it.
fn essay(h: &mut H, text: &str) -> (Entity<EssayScreen>, Entity<RichTextView>, DocId) {
    let doc = futures_block(h.core.new_doc(None, "On waiting".into())).meta.id;
    futures_block(h.core.save_doc(doc, text.into(), SaveReason::Autosave));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    (essay, editor, doc)
}

/// Another program writes the essay's file.
fn elsewhere(h: &mut H, doc: DocId, text: &str) {
    let path = path_of(h, doc);
    futures_block(h.core.export_doc(doc, text.into(), ExportFormat::Markdown, path));
}

fn text(h: &mut H, editor: &Entity<RichTextView>) -> String {
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

fn in_file(h: &mut H, doc: DocId) -> String {
    futures_block(h.core.text_in_file(doc)).text
}

fn versions(h: &mut H, doc: DocId) -> Vec<(String, String)> {
    let all = futures_block(h.core.snapshots(doc));
    all.into_iter().map(|s| (s.reason, futures_block(h.core.snapshot_text(doc, s.id)))).collect()
}

fn asks(h: &mut H, what: &str) -> bool {
    control_names(h).iter().any(|n| n == what)
}

#[test]
fn a_text_changed_elsewhere_is_asked_about() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, "Mine.\n");
    elsewhere(&mut h, doc, "Theirs.\n");
    type_text(&mut h, "Still ");
    h.press("ctrl-s");
    h.settle("the question", |cx| cb_ui_kit::Workspace::global(cx).is_some() && essay.read(cx).is_asking());
    assert!(asks(&mut h, "Use that version") && asks(&mut h, "Keep mine"));
    assert_eq!(in_file(&mut h, doc), "Theirs.\n");

    h.with(&essay, |e, window, cx| e.use_that_version(window, cx));
    h.settle("their text", |cx| editor.read(cx).save_markdown() == "Theirs.\n");
    h.settle("nothing to ask", |cx| !essay.read(cx).is_asking());
    assert!(versions(&mut h, doc).contains(&(kept::OURS.into(), "Still Mine.\n".into())));

    // One step back, and that is what is saved from then on.
    h.press("ctrl-z");
    assert_eq!(text(&mut h, &editor), "Still Mine.\n");
    h.press("ctrl-s");
    h.settle("saved", |cx| essay.read(cx).is_saved());
    assert_eq!(in_file(&mut h, doc), "Still Mine.\n");
}

#[test]
fn keeping_mine_writes_it() {
    let mut h = open(Screen::Book);
    let (essay, _, doc) = essay(&mut h, "Mine.\n");
    elsewhere(&mut h, doc, "Theirs.\n");
    type_text(&mut h, "Still ");
    h.settle("asked by itself", |cx| essay.read(cx).is_asking());
    type_text(&mut h, "all ");
    h.with(&essay, |e, window, cx| e.keep_mine(window, cx));
    h.settle("saved", |cx| !essay.read(cx).is_asking() && essay.read(cx).is_saved());
    assert_eq!(in_file(&mut h, doc), "Still all Mine.\n");
    assert!(versions(&mut h, doc).contains(&(kept::ELSEWHERE.into(), "Theirs.\n".into())));
}

#[test]
fn a_text_with_nothing_unsaved_follows_its_file() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, "One.\n\nTwo.\n");
    elsewhere(&mut h, doc, "One.\n\nTwo, and more.\n");
    h.with(&essay, |e, window, cx| e.look_outside(window, cx));
    h.settle("the new text", |cx| editor.read(cx).save_markdown().contains("and more"));
    assert!(h.cx.update(|cx| essay.read(cx).is_saved() && !essay.read(cx).is_asking()));
}

#[test]
fn closing_while_it_is_asked_keeps_the_text_for_the_next_time() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, "Mine.\n");
    elsewhere(&mut h, doc, "Theirs.\n");
    type_text(&mut h, "Still ");
    drop((essay, editor));
    h.press("ctrl-w");
    h.settle("closed", |cx| cb_ui_kit::Workspace::global(cx).is_some_and(|ws| ws.read(cx).told().is_some()));
    assert_eq!(in_file(&mut h, doc), "Theirs.\n");

    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).is_asking());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    assert_eq!(text(&mut h, &editor), "Theirs.\n");
    h.with(&essay, |e, window, cx| e.bring_back_unsaved(window, cx));
    h.settle("saved", |cx| essay.read(cx).is_saved());
    assert_eq!(in_file(&mut h, doc), "Still Mine.\n");
}

#[test]
fn a_restored_version_is_the_text_in_the_open_essay() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, "Old.\n");
    type_text(&mut h, "Not so ");
    h.press("ctrl-s");
    h.settle("saved", |cx| essay.read(cx).is_saved());
    type_text(&mut h, "very ");
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        ws.open(Screen::History { doc, title: "On waiting".into() }, window, cx);
    });
    let history = h.active::<HistoryScreen>();
    h.settle("versions", |cx| history.read(cx).shown.is_some());
    let first = h.cx.update(|cx| history.read(cx).snapshots.last().expect("the first one").id);
    h.with(&history, |s, window, cx| {
        s.select(first, window, cx);
        // The one shown until now is not what was chosen.
        s.restore(window, cx);
    });
    h.settle("shown", |cx| history.read(cx).shown.as_ref().is_some_and(|s| s.0 == first));
    h.with(&history, |s, window, cx| s.restore(window, cx));
    h.settle("restored", |cx| editor.read(cx).save_markdown() == "Old.\n" && essay.read(cx).is_saved());
    assert_eq!(in_file(&mut h, doc), "Old.\n");
    assert_eq!(versions(&mut h, doc)[0], (kept::BEFORE_RESTORE.into(), "Not so very Old.\n".into()));
    h.press("ctrl-z");
    assert_eq!(text(&mut h, &editor), "Not so very Old.\n");
}

#[test]
fn a_passage_is_put_aside_and_put_back() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, "Keep this. *Not* this.\n");
    let focus = h.cx.update(|cx| editor.read(cx).focus_handle(cx));
    h.with(&editor, |_, window, cx| window.focus(&focus, cx));
    h.press("ctrl-a");
    h.press("ctrl-shift-x");
    h.settle("out of the text", |cx| editor.read(cx).save_markdown().trim().is_empty());
    let aside = futures_block(h.core.cuttings(doc));
    assert_eq!(aside.len(), 1);
    assert!(aside[0].text.contains("*Not* this."), "{}", aside[0].text);

    let cuttings = h.cx.update(|cx| essay.read(cx).cuttings.clone());
    let passage = h.cx.update(|cx| cuttings.read(cx).list[0].clone());
    h.with(&essay, |e, window, cx| e.put_back(passage, window, cx));
    h.settle("saved", |cx| essay.read(cx).is_saved());
    assert_eq!(text(&mut h, &editor).trim(), "Keep this. *Not* this.");
    for _ in 0..200 {
        if futures_block(h.core.cuttings(doc)).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(futures_block(h.core.cuttings(doc)).is_empty());

    // Taken out of the text once more, it is put aside once more.
    h.press("ctrl-z");
    h.press("ctrl-s");
    h.settle("listed again", |cx| cuttings.read(cx).list.len() == 1);
    let id = h.cx.update(|cx| cuttings.read(cx).list[0].id);
    h.with(&cuttings, |p, window, cx| p.delete(id, window, cx));
    h.settle("deleted", |cx| cuttings.read(cx).deleted == Some(id));
    h.with(&cuttings, |p, window, cx| p.undo_delete(window, cx));
    h.settle("back", |cx| cuttings.read(cx).deleted.is_none());
    assert_eq!(futures_block(h.core.cuttings(doc)).len(), 1);
}

#[test]
fn passages_taken_out_again_are_listed_whatever_is_typed_next() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, "One. Two.\n");
    let focus = h.cx.update(|cx| editor.read(cx).focus_handle(cx));
    h.with(&editor, |_, window, cx| window.focus(&focus, cx));
    for n in 1..=2 {
        // The last word, with the space before it.
        h.press("ctrl-end");
        for _ in 0..5 {
            h.press("shift-left");
        }
        h.press("ctrl-shift-x");
        let cuttings = h.cx.update(|cx| essay.read(cx).cuttings.clone());
        h.settle("out of the text", |cx| cuttings.read(cx).list.len() == n);
        h.press("ctrl-end");
        type_text(&mut h, " More");
        h.settle("typed", |cx| editor.read(cx).save_markdown().contains("More"));
    }
    let cuttings = h.cx.update(|cx| essay.read(cx).cuttings.clone());
    let passages = h.cx.update(|cx| cuttings.read(cx).list.clone());
    for passage in passages {
        h.with(&essay, |e, window, cx| e.put_back(passage, window, cx));
        h.settle("saved", |cx| essay.read(cx).is_saved());
    }
    h.settle("off the list", |cx| cuttings.read(cx).list.is_empty());
    // Both, and then a word before anything is written.
    h.press("ctrl-z");
    h.press("ctrl-z");
    type_text(&mut h, "x");
    h.settle("listed again", |cx| cuttings.read(cx).list.len() == 2);
    h.press("ctrl-s");
    h.settle("saved again", |cx| essay.read(cx).is_saved());
    for _ in 0..200 {
        if futures_block(h.core.cuttings(doc)).len() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(futures_block(h.core.cuttings(doc)).len(), 2);
}

#[test]
fn an_essay_with_a_gap_goes_out_only_when_asked_twice() {
    let mut h = open(Screen::Book);
    let (essay, editor, _) = essay(&mut h, "One [?find the page] two.\n");
    h.with(&essay, |e, window, cx| e.export_to_word(window, cx));
    h.render();
    assert!(asks(&mut h, "Go to it") && asks(&mut h, "Export anyway"));
    assert!(!h.cx.did_prompt_for_new_path());
    press_named(&mut h, "Go to it");
    h.render();
    assert_eq!(h.cx.update(|cx| editor.read(cx).editor.selected_text()), "[?find the page]");
    assert!(!asks(&mut h, "Export anyway"));
    h.with(&essay, |e, window, cx| e.export_to_word(window, cx));
    h.render();
    press_named(&mut h, "Export anyway");
    h.render();
    assert!(h.cx.did_prompt_for_new_path() && !asks(&mut h, "Export anyway"));
}
