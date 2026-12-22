//! Working with the notes of the Common Book: changing one, the whole list, and putting notes to use in an essay.

mod common;

use cb_types::{Capture, EntryId, EntryOrigin, EntryPatch, HeadlinePref, Provenance};
use cb_ui_kit::Screen;
use cb_ui_screens::book::{BookView, NoteForm};
use cb_ui_screens::essay::Pane;
use cb_ui_screens::{BookScreen, EssayScreen};
use common::*;
use gpui_kit::{Entity, ScrollDelta, ScrollEvent, VisualTestContext, point, px};

fn note(text: &str) -> Capture {
    Capture {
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
    }
}

/// The page with these notes in it, newest last, and nothing open.
fn book_with(texts: &[&str]) -> (H, Entity<BookScreen>, Vec<EntryId>) {
    let mut h = open(Screen::Book);
    let ids: Vec<EntryId> = texts.iter().map(|t| futures_block(h.core.capture(note(t))).id).collect();
    let book = h.active::<BookScreen>();
    let all = ids.clone();
    h.settle("the notes", |cx| all.iter().all(|id| book.read(cx).entries.iter().any(|e| e.id == *id)));
    (h, book, ids)
}

/// The page with so many notes in it and no others, newest first.
fn book_of(count: usize) -> (H, Entity<BookScreen>, Vec<EntryId>) {
    let mut h = open_with(Screen::Book, |s| s.entries.clear());
    let made = (0..count).map(|n| futures_block(h.core.capture(note(&format!("Note number {n}.")))).id);
    let mut ids: Vec<EntryId> = made.collect();
    ids.reverse();
    let book = h.active::<BookScreen>();
    first_is(&mut h, &book, ids[0]);
    (h, book, ids)
}

/// Waits until this note is the first of the list.
fn first_is(h: &mut H, book: &Entity<BookScreen>, id: EntryId) {
    h.settle("the first note", |cx| book.read(cx).entries.first().is_some_and(|e| e.id == id));
}

fn change(h: &H, id: EntryId, patch: EntryPatch) {
    futures_block(h.core.patch_entry(id, patch));
}

fn pin(h: &H, id: EntryId, pinned: bool) {
    change(h, id, EntryPatch { pinned: Some(pinned), ..Default::default() });
}

/// Turns the wheel over the list, so many pixels down.
fn scroll(h: &mut H, down: f32) {
    let delta = ScrollDelta::Pixels(point(px(0.), px(-down)));
    let wheel = ScrollEvent { position: point(px(700.), px(500.)), delta, ..Default::default() };
    VisualTestContext::from_window(h.any(), &h.cx).simulate_event(wheel);
    h.render();
}

fn open_note(h: &mut H, book: &Entity<BookScreen>, id: EntryId) {
    h.with(book, |b, window, cx| {
        b.select(id, cx);
        b.focus.focus(window, cx);
    });
    h.settle("the note", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == id));
}

fn form(h: &mut H, book: &Entity<BookScreen>) -> Entity<NoteForm> {
    h.cx.update(|cx| book.read(cx).editing().cloned()).expect("the note is being changed")
}

#[test]
fn a_changed_note_shows_what_they_wrote() {
    let (mut h, book, ids) = book_with(&["Time is a river."]);
    open_note(&mut h, &book, ids[0]);
    h.press("e");
    let f = form(&mut h, &book);
    h.with(&f, |f, window, cx| {
        f.text.update(cx, |t, cx| t.set_value("Time is a lake.", window, cx));
        f.title.update(cx, |t, cx| t.set_value("Lakes", window, cx));
        f.add_tag("#time", window, cx);
        f.tag.update(cx, |t, cx| t.set_value("water", window, cx));
    });
    h.press("ctrl-enter");
    h.settle("the panel again", |cx| book.read(cx).editing().is_none());
    let d = futures_block(h.core.entry_detail(ids[0])).expect("the note");
    assert_eq!((d.summary.display_text.as_str(), d.summary.title.as_str()), ("Time is a lake.", "Lakes"));
    assert_eq!(d.headline, HeadlinePref::Original);
    assert_eq!(d.originals.len(), 2);
    let tags: Vec<_> = d.summary.tags.iter().map(|t| (t.name.as_str(), t.provenance)).collect();
    assert_eq!(tags, [("time", Provenance::User), ("water", Provenance::User)], "the one not entered yet too");
}

#[test]
fn changes_wait_while_another_note_is_open_and_can_be_brought_back_after_cancel() {
    let (mut h, book, ids) = book_with(&["One note.", "Another note."]);
    open_note(&mut h, &book, ids[0]);
    h.press("e");
    let f = form(&mut h, &book);
    h.with(&f, |f, window, cx| f.text.update(cx, |t, cx| t.set_value("One note, changed.", window, cx)));
    let typed = |cx: &gpui_kit::App| f.read(cx).text.read(cx).value().to_string();
    open_note(&mut h, &book, ids[1]);
    assert!(h.cx.update(|cx| book.read(cx).editing().is_none()));
    open_note(&mut h, &book, ids[0]);
    assert_eq!(form(&mut h, &book), f);

    h.press("e");
    h.with(&f, |f, window, cx| gpui_kit::Focusable::focus_handle(f.text.read(cx), cx).focus(window, cx));
    h.press("escape");
    assert!(h.cx.update(|cx| book.read(cx).editing().is_none()), "Esc leaves the form");
    let now = futures_block(h.core.entry_detail(ids[0])).expect("the note");
    assert_eq!((now.summary.display_text.as_str(), now.originals.len()), ("One note.", 1));
    h.with(&book, |b, window, cx| b.bring_back_changes(window, cx));
    assert_eq!(h.cx.update(|cx| typed(cx)), "One note, changed.");

    // The window closes with the form open.
    for written in h.cx.update(|cx| cb_ui_screens::save_open_essays(cx)) {
        h.cx.run_until_parked();
        futures_block(written);
    }
    let now = futures_block(h.core.entry_detail(ids[0])).expect("the note");
    assert_eq!(now.summary.display_text, "One note, changed.");
}

#[test]
fn a_note_saved_in_the_trash_is_still_there_and_can_be_brought_back() {
    let (mut h, book, ids) = book_with(&["One note.", "Another note."]);
    open_note(&mut h, &book, ids[0]);
    h.press("e");
    let f = form(&mut h, &book);
    h.with(&f, |f, window, cx| f.text.update(cx, |t, cx| t.set_value("One note, changed.", window, cx)));
    h.with(&book, |b, window, cx| {
        b.focus.focus(window, cx);
        b.delete_selected(window, cx);
    });
    h.settle("the trash", |cx| book.read(cx).trashed == [ids[0]]);
    press_named(&mut h, "Show the note that is not saved");
    h.settle("its form", |cx| book.read(cx).editing() == Some(&f));
    h.with(&f, |f, window, cx| f.save(window, cx));
    h.settle("saved", |cx| book.read(cx).editing().is_none());
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        assert_eq!(book.read(cx).trashed, [ids[0]], "it was not brought back");
        assert_eq!(ws.read(cx).status_left, "Saved. The note is still in the trash");
    });
    press_named(&mut h, "Undo: bring the note back");
    let back = |cx: &gpui_kit::App| book.read(cx).entries.iter().any(|e| e.id == ids[0] && e.display_text == "One note, changed.");
    h.settle("the note with what they wrote", |cx| back(cx));

    // Brought back on the Trash page.
    h.with(&book, |b, window, cx| b.delete_selected(window, cx));
    h.settle("the trash again", |cx| book.read(cx).trashed == [ids[0]] && !back(cx));
    futures_block(h.core.restore_from_trash(cb_types::TrashRef::Note(ids[0])));
    h.settle("back", |cx| book.read(cx).trashed.is_empty() && back(cx));
}

#[test]
fn the_whole_list_can_be_walked_while_notes_arrive() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    for n in 0..230 {
        futures_block(h.core.capture(note(&format!("Note number {n} about nothing much."))));
    }
    let all = |h: &H| {
        futures_block(h.core.query_entries(cb_types::EntryQuery {
            pinned_first: true,
            limit: 1000,
            ..Default::default()
        }))
    };
    let first = all(&h).items[0].id;
    h.settle("the newest", |cx| book.read(cx).entries.first().is_some_and(|e| e.id == first));
    assert!(h.cx.update(|cx| book.read(cx).entries.len()) < 230, "not all at once");

    let open = h.cx.update(|cx| book.read(cx).entries[80].id);
    open_note(&mut h, &book, open);
    h.with(&book, |b, window, cx| b.close_note(window, cx));
    for round in 0..8 {
        let before = h.cx.update(|cx| book.read(cx).entries.len());
        h.press("end");
        let total = all(&h).total as usize;
        h.settle("the next notes", |cx| {
            let now = book.read(cx).entries.len();
            now > before || now == total
        });
        if round == 1 {
            futures_block(h.core.capture(note("One that came meanwhile.")));
        }
    }
    let there = all(&h).items;
    h.settle("every note", |cx| book.read(cx).entries.len() == there.len());
    let shown: Vec<_> = h.cx.update(|cx| book.read(cx).entries.iter().map(|e| e.id).collect());
    assert_eq!(shown, there.iter().map(|e| e.id).collect::<Vec<_>>(), "each once, in order");

    // An open note stays open when others arrive, and the arrows go on from it.
    h.press("enter");
    h.settle("the last note", |cx| book.read(cx).detail.as_ref().is_some_and(|d| Some(d.summary.id) == shown.last().copied()));
    let pinned_count = h.cx.update(|cx| book.read(cx).entries.iter().take_while(|e| e.pinned).count());
    let new = futures_block(h.core.capture(note("Another one."))).id;
    h.settle("the new note", |cx| book.read(cx).entries.get(pinned_count).is_some_and(|e| e.id == new));
    assert_eq!(h.cx.update(|cx| book.read(cx).selected), shown.last().copied());
    h.with(&book, |b, window, cx| b.focus.focus(window, cx));
    h.press("up");
    assert_eq!(h.cx.update(|cx| book.read(cx).selected), shown.iter().rev().nth(1).copied());
}

#[test]
fn notes_set_aside_keep_their_order_and_come_back() {
    let mut h = open(Screen::Essay { doc: None });
    let essay = h.active::<EssayScreen>();
    let ids: Vec<EntryId> = ["First.", "Second.", "Third."].iter().map(|t| futures_block(h.core.capture(note(t))).id).collect();
    h.with(&essay, |e, _, cx| e.set_pane(Pane::Related, cx));
    let aside = h.cx.update(|cx| essay.read(cx).aside().clone());
    let order = |cx: &gpui_kit::App| aside.read(cx).notes.iter().map(|n| n.entry.id).collect::<Vec<_>>();
    // A new essay gets its file first.
    h.with(&essay, |e, window, cx| e.set_aside(ids.clone(), window, cx));
    h.settle("the notes", |cx| order(cx) == ids);
    let doc = h.cx.update(|cx| essay.read(cx).doc.as_ref().map(|d| d.id)).expect("a file");

    h.with(&aside, |a, window, cx| a.move_to(ids[2], 0, window, cx));
    h.with(&aside, |a, window, cx| a.take_out(ids[0], window, cx));
    h.settle("without it", |cx| order(cx) == [ids[2], ids[1]]);
    h.with(&aside, |a, window, cx| a.put_back(window, cx));
    h.settle("back in its place", |cx| order(cx) == [ids[2], ids[0], ids[1]]);
    let kept: Vec<EntryId> = futures_block(h.core.folio(doc)).notes.iter().map(|n| n.entry.id).collect();
    assert_eq!(kept, [ids[2], ids[0], ids[1]]);

    futures_block(h.core.delete_entry(ids[0], cb_types::DeleteMode::SoftDelete));
    h.settle("gone with the trash", |cx| order(cx) == [ids[2], ids[1]]);
    futures_block(h.core.delete_entry(ids[0], cb_types::DeleteMode::Restore));
    h.settle("and back", |cx| order(cx) == [ids[2], ids[0], ids[1]]);

    h.with(&essay, |e, window, cx| e.insert_note(ids[1], cb_types::EntryKind::Thought, window, cx));
    h.settle("marked as used", |cx| aside.read(cx).notes.iter().any(|n| n.entry.id == ids[1] && n.in_text));
}

#[test]
fn an_essay_begins_with_the_picked_notes_in_their_order() {
    let (mut h, book, ids) = book_with(&[
        "“It is not that we have a short time to live.” — Seneca, On the Shortness of Life",
        "Time may be nothing but change.",
        "“Life is long if you know how to use it.” — Seneca, On the Shortness of Life",
    ]);
    open_note(&mut h, &book, ids[2]);
    h.with(&book, |b, _, cx| {
        b.pick(ids[1], cx);
        b.pick(ids[0], cx);
        // One that cannot be read any more.
        let mut gone = b.picked[1].clone();
        (gone.id, gone.title) = (EntryId::new(), "Lost".into());
        b.picked.insert(1, gone);
    });
    h.render();
    assert!(control_names(&mut h).iter().any(|n| n == "New essay from these"));
    h.with(&book, |b, window, cx| b.essay_from_picked(window, cx));
    h.settle("the essay", |cx| book.read(cx).picked.is_empty());
    let essay = h.active::<EssayScreen>();
    h.settle("its file", |cx| essay.read(cx).doc.is_some());
    let (text, caret, title) = h.cx.update(|cx| {
        let e = essay.read(cx);
        (e.editor.read(cx).save_markdown(), e.editor.read(cx).place().0, e.title())
    });
    let at = |words: &str| text.find(words).unwrap_or_else(|| panic!("{words:?} is missing in {text}"));
    assert!(text.starts_with("> Life is long"), "{text}");
    assert!(at("Life is long") < at("Time may be") && at("Time may be") < at("short time to live"), "{text}");
    let notes: Vec<&str> = text.lines().filter(|l| l.starts_with("[^")).collect();
    assert_eq!(notes.len(), 2, "each quotation has its own footnote: {text}");
    let marks: Vec<&str> = notes.iter().map(|l| &l[..=l.find(']').expect("a label")]).collect();
    assert!(marks[0] != marks[1] && marks.iter().all(|m| text.matches(m).count() == 2), "{text}");
    assert_eq!((caret, title.as_ref()), (0, "Untitled"), "no note names the essay");
    let workspace = h.ws.clone();
    h.settle("what is missing", |cx| workspace.read(cx).told().is_some_and(|t| t.contains("Lost")));
    let doc = h.cx.update(|cx| essay.read(cx).doc.as_ref().map(|d| d.id));
    for id in ids {
        let d = futures_block(h.core.entry_detail(id)).expect("the note");
        assert_eq!(d.placements.iter().map(|p| Some(p.doc)).collect::<Vec<_>>(), [doc], "its use is recorded");
    }
}

#[test]
fn notes_are_picked_with_the_keyboard_and_the_mouse() {
    let (mut h, book, ids) = book_with(&["Third.", "Second.", "First."]);
    let picked = |h: &mut H| h.cx.update(|cx| book.read(cx).picked.iter().map(|e| e.id).collect::<Vec<_>>());
    open_note(&mut h, &book, ids[2]);
    h.press("shift-down");
    h.press("shift-down");
    assert_eq!(picked(&mut h), [ids[2], ids[1], ids[0]]);
    h.press("shift-up");
    assert_eq!(picked(&mut h), [ids[2], ids[1]]);
    h.press("delete");
    let all = cb_types::EntryQuery { limit: 500, ..Default::default() };
    let there = futures_block(h.core.query_entries(all)).items;
    assert!(ids.iter().all(|id| there.iter().any(|e| e.id == *id)), "none of several is deleted");
    h.press("ctrl-space");
    assert_eq!(picked(&mut h), [ids[2]]);
    h.cx.update(|cx| assert_eq!(book.read(cx).selected, Some(ids[2]), "one note is shown as always"));
    h.press("ctrl-space");
    h.press("escape");
    assert!(picked(&mut h).is_empty());
}

#[test]
fn pinning_a_note_keeps_it_at_the_top() {
    let (mut h, book, ids) = book_with(&["An older note to pin.", "A newer note."]);
    pin(&h, ids[0], true);
    h.settle("pinned floats to top", |cx| book.read(cx).entries.first().is_some_and(|e| e.id == ids[0]));
    pin(&h, ids[0], false);
    h.settle("unpinned leaves top", |cx| book.read(cx).entries.first().is_some_and(|e| e.id != ids[0]));
}

#[test]
fn the_list_does_not_go_along_with_a_note_that_is_pinned_or_unpinned() {
    let (mut h, book, ids) = book_of(80);
    let top = |h: &mut H| h.cx.update(|cx| book.read(cx).top_note());
    // The pinned note is the top row, a few pixels up, and goes back to where it was written.
    pin(&h, ids[50], true);
    first_is(&mut h, &book, ids[50]);
    scroll(&mut h, 5.);
    assert_eq!(top(&mut h), Some(ids[50]));
    pin(&h, ids[50], false);
    first_is(&mut h, &book, ids[0]);
    assert_eq!(top(&mut h), Some(ids[0]), "the row after it");

    // The other way round, from the middle of the list.
    scroll(&mut h, 1500.);
    let at = top(&mut h).and_then(|top| ids.iter().position(|id| *id == top)).expect("a row");
    assert!((20..60).contains(&at), "{at}");
    pin(&h, ids[at], true);
    first_is(&mut h, &book, ids[at]);
    assert_eq!(top(&mut h), Some(ids[at + 1]));
    pin(&h, ids[at], false);
    first_is(&mut h, &book, ids[0]);
    assert_eq!(top(&mut h), Some(ids[at + 1]), "a pin further up moves nothing in sight");

    // A note that was pinned where it stands keeps its place when another one arrives under it.
    scroll(&mut h, -5000.);
    scroll(&mut h, 5.);
    pin(&h, ids[0], true);
    h.settle("the pin", |cx| book.read(cx).entries[0].pinned);
    let new = futures_block(h.core.capture(note("One that came meanwhile."))).id;
    h.settle("the new note", |cx| book.read(cx).entries[1].id == new);
    assert_eq!(top(&mut h), Some(ids[0]));
}

#[test]
fn an_open_note_pushed_out_of_the_archived_ones_stays_open() {
    let (mut h, book, ids) = book_of(122);
    // The two newest are archived later. Pins do not put the archived notes in order.
    let archive = |h: &H, id| change(h, id, EntryPatch { archived: Some(true), ..Default::default() });
    for id in &ids[2..] {
        archive(&h, *id);
    }
    let last = ids[101];
    pin(&h, last, true);
    h.render();
    h.with(&book, |b, _, cx| b.set_view(BookView::Archived, cx));
    h.settle("the first hundred", |cx| book.read(cx).entries.len() == 100);
    assert_eq!(h.cx.update(|cx| book.read(cx).entries.last().map(|e| (e.id, e.pinned))), Some((last, true)));
    open_note(&mut h, &book, last);

    archive(&h, ids[1]);
    archive(&h, ids[0]);
    h.with(&book, |b, _, cx| b.reload(cx));
    first_is(&mut h, &book, ids[0]);
    h.cx.update(|cx| {
        let b = book.read(cx);
        assert!(!b.entries.iter().any(|e| e.id == last), "there was no room for it");
        assert_eq!(b.selected, Some(last));
        assert!(b.detail.is_some());
    });
}
