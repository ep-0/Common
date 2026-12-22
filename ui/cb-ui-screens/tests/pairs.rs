//! Two unrelated notes of the Common Book side by side: which ones are drawn, and the ways to that page and out of it.

mod common;

use std::time::Duration;

use cb_types::{DeleteMode, EntryDetail, EntryId, EntryKind, EntrySummary, Timestamp};
use cb_ui_kit::Screen;
use cb_ui_screens::BookScreen;
use common::*;
use gpui_kit::{App, Entity};

/// So many copies of the longest note of this kind in the sample, all written that many days ago.
fn notes(sample: &[EntryDetail], kind: EntryKind, count: usize, days: u64, pinned: bool) -> Vec<EntryDetail> {
    let of_kind = sample.iter().filter(|e| e.summary.kind == kind);
    let like = of_kind.max_by_key(|e| e.summary.display_text.len()).expect("one of the kind");
    let created_at = Timestamp::now() - Duration::from_secs(days * 86_400);
    let copy = |n: usize| {
        let mut d = like.clone();
        d.related.clear();
        d.near_duplicates.clear();
        d.placements.clear();
        d.summary = EntrySummary {
            id: EntryId::new(),
            cite_key: format!("{kind:?}-{n}"),
            created_at,
            pinned,
            archived: false,
            tags: Vec::new(),
            ..d.summary
        };
        d
    };
    (0..count).map(copy).collect()
}

/// A Common Book with so many quotations of a year ago, and so many thoughts of today. A quotation and a thought are much
/// further apart than two of either, so one of each is drawn whenever both are among the notes drawn from: 80 at most.
fn book_of(quotes: usize, pinned: bool, thoughts: usize) -> (H, Entity<BookScreen>) {
    let mut h = open_with(Screen::Book, |s| {
        let mut all = notes(&s.entries, EntryKind::Quote, quotes, 365, pinned);
        all.extend(notes(&s.entries, EntryKind::Thought, thoughts, 0, false));
        s.entries = all;
    });
    let book = h.active::<BookScreen>();
    h.settle("the first hundred", |cx| book.read(cx).entries.len() == 100);
    (h, book)
}

/// The two notes that are shown.
fn drawn(book: &BookScreen, cx: &App) -> Option<[EntrySummary; 2]> {
    let (a, b) = book.pairing.as_ref()?.read(cx).pair()?;
    Some([a.clone(), b.clone()])
}

fn ids(of: Option<[EntrySummary; 2]>) -> [EntryId; 2] {
    of.expect("two notes").map(|e| e.id)
}

fn shown(h: &mut H, book: &Entity<BookScreen>) -> Option<[EntrySummary; 2]> {
    h.cx.update(|cx| drawn(book.read(cx), cx))
}

/// Opens the page; gives back the pair it begins with, drawn from the notes of the list before all of them are read.
fn pair_two(h: &mut H, book: &Entity<BookScreen>) -> Option<[EntrySummary; 2]> {
    h.with(book, |b, window, cx| {
        b.start_pairing(window, cx);
        drawn(b, cx)
    })
}

/// Types into the palette and takes what is found.
fn command(h: &mut H, name: &str) {
    h.press("ctrl-p");
    type_text(h, name);
    h.press("enter");
}

#[test]
fn a_pair_stays_when_all_the_notes_are_read() {
    // The pinned quotations are at the top of the list, and 260 notes are newer.
    let (mut h, book) = book_of(30, true, 260);
    let first = pair_two(&mut h, &book).expect("a pair at once");
    assert!(first.iter().any(|e| e.kind == EntryKind::Quote));
    h.render();
    assert_eq!(ids(shown(&mut h, &book)), ids(Some(first.clone())));

    // A screen reader says each of them whole.
    let names = control_names(&mut h);
    for e in first {
        assert!(e.display_text.len() > 60, "{}", e.display_text);
        assert!(names.iter().any(|n| n.starts_with("Open ") && n.ends_with(e.display_text.as_str())), "{names:?}");
    }
}

#[test]
fn another_pair_is_drawn_when_a_note_of_it_is_gone() {
    let (mut h, book) = book_of(30, true, 100);
    let of_quotes = |e: &&EntrySummary| e.kind == EntryKind::Quote;
    let quotes: Vec<EntryId> = h.cx.update(|cx| book.read(cx).entries.iter().filter(of_quotes).map(|e| e.id).collect());
    assert_eq!(quotes.len(), 30);
    // The list has not heard of it yet.
    for id in &quotes {
        futures_block(h.core.delete_entry(*id, DeleteMode::SoftDelete));
    }
    let first = ids(pair_two(&mut h, &book));
    assert!(first.iter().any(|id| quotes.contains(id)));
    h.render();
    let now = ids(shown(&mut h, &book));
    assert!(!now.iter().any(|id| quotes.contains(id)), "two that are there");
}

#[test]
fn notes_older_than_the_newest_250_are_drawn_too() {
    let (mut h, book) = book_of(300, false, 251);
    let first = pair_two(&mut h, &book).expect("a pair at once");
    assert!(first.iter().all(|e| e.kind == EntryKind::Thought), "the list begins with the thoughts");
    h.render();
    h.press("r");
    let next = shown(&mut h, &book).expect("another pair");
    assert!(next.iter().any(|e| e.kind == EntryKind::Quote), "one from a year ago");
}

#[test]
fn an_earlier_note_opens_in_place_of_the_pair() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("the notes", |cx| book.read(cx).entries.len() > 2);
    pair_two(&mut h, &book).expect("a pair");
    h.render();
    command(&mut h, "An earlier note");
    h.settle("the note", |cx| book.read(cx).detail.is_some());
    assert!(control_names(&mut h).iter().any(|n| n == "Insert in essay"), "its panel is in sight");
    assert!(h.cx.update(|cx| book.read(cx).pairing.is_none()));
}

#[test]
fn the_shortcut_and_the_palette_work_on_the_pair_and_among_the_new_notes() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("the notes", |cx| book.read(cx).entries.len() > 2);
    pair_two(&mut h, &book);
    h.render();
    let page = |h: &mut H| h.cx.update(|cx| book.read(cx).pairing.as_ref().map(Entity::entity_id));
    let (same, one) = (page(&mut h), ids(shown(&mut h, &book)));
    h.press("ctrl-alt-r");
    let two = ids(shown(&mut h, &book));
    assert_ne!(one, two, "the shortcut draws another pair");
    command(&mut h, "Put two notes together");
    assert_ne!(two, ids(shown(&mut h, &book)), "and so does the palette");
    assert_eq!(page(&mut h), same, "on the same page, which knows what was seen");

    command(&mut h, "Go through new notes");
    assert_eq!(page(&mut h), None);
    let review = h.cx.update(|cx| book.read(cx).review.clone()).expect("the new notes");
    h.settle("a new note", |cx| review.read(cx).detail.is_some());
    let id = h.cx.update(|cx| review.read(cx).detail.as_ref().map(|d| d.summary.id)).expect("a new note");

    // A pair from there. What was being changed is kept.
    h.with(&review, |r, window, cx| r.start_edit(window, cx));
    let input = h.cx.update(|cx| review.read(cx).editing().cloned()).expect("a text box");
    h.with(&input, |i, window, cx| i.set_value("Something else altogether.", window, cx));
    drop((input, review));
    h.press("ctrl-alt-r");
    assert!(page(&mut h).is_some() && h.cx.update(|cx| book.read(cx).review.is_none()));
    h.render();
    let core = h.core.clone();
    h.settle("the change", move |_| {
        let d = futures_block(core.entry_detail(id)).expect("the note");
        d.originals.iter().any(|o| o.text == "Something else altogether.")
    });

    command(&mut h, "Go through new notes");
    assert_eq!(page(&mut h), None);
    command(&mut h, "Put two notes together");
    assert!(page(&mut h).is_some());
}
