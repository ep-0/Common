//! The capture box and what comes into it from outside, the list of what to read, and the earlier note.

mod common;

use cb_text::passage::Selected;
use cb_types::{EntryKind, EntryQuery, SettingsEdit};
use cb_ui_kit::Screen;
use cb_ui_screens::BookScreen;
use cb_ui_screens::book::BookView;
use cb_ui_screens::earlier::Earlier;
use cb_ui_screens::reading::ReadingList;
use common::*;
use gpui_kit::test::TestWindowExt as _;

fn click_on(h: &mut H, id: &'static str) {
    let any = h.any();
    gpui_kit::AppContext::update_window(&mut h.cx, any, |_, window, cx| window.click(id, cx)).unwrap();
    h.render();
}

fn has(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n == name)
}

fn selected(text: &str) -> Selected {
    Selected { text: text.into(), window: "On Time.pdf - Adobe Acrobat Reader".into(), ..Selected::default() }
}

const PASSAGE: &str = "\u{201C}Time is a river.\u{201D}\n\u{2014} On Time\n\n";

#[test]
fn the_box_can_be_closed_and_cleared_and_no_word_is_lost() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    assert!(has(&mut h, "Close") && !has(&mut h, "Clear"));
    type_text(&mut h, "Half a thought");
    click_on(&mut h, "capture-close");
    assert!(!h.has_overlay());
    h.press("ctrl-j");
    assert_eq!(captured(&mut h), "Half a thought");
    click_on(&mut h, "capture-clear");
    assert_eq!(captured(&mut h), "");
    h.press("ctrl-z");
    assert_eq!(captured(&mut h), "Half a thought");
}

#[test]
fn what_is_selected_elsewhere_comes_into_an_empty_box_only() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    let cap = capture_box(&mut h);
    h.with(&cap, |o, window, cx| o.bring_in(&selected("Time is a river."), window, cx));
    assert_eq!(captured(&mut h), PASSAGE);
    // Nobody typed it, so it does not wait for the next box.
    drop(cap);
    h.close_overlay();
    h.press("ctrl-j");
    assert_eq!(captured(&mut h), "");

    // What was typed before the answer came stays as it is.
    type_text(&mut h, "My own words");
    let cap = capture_box(&mut h);
    h.with(&cap, |o, window, cx| o.bring_in(&selected("Time is a river."), window, cx));
    h.render();
    assert_eq!(captured(&mut h), "My own words");
    click_on(&mut h, "capture-offered");
    assert_eq!(captured(&mut h), format!("My own words\n\n{PASSAGE}"));
    h.press("ctrl-z");
    assert_eq!(captured(&mut h), "My own words");
}

#[test]
fn a_passage_is_kept_as_it_stands_with_the_thought_below_it() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    let cap = capture_box(&mut h);
    h.with(&cap, |o, window, cx| o.bring_in(&selected("Time is a river."), window, cx));
    type_text(&mut h, "Is it?");
    h.press("ctrl-enter");
    let core = h.core.clone();
    let newest = move || futures_block(core.query_entries(EntryQuery::default())).items.into_iter().next().expect("a note");
    let first = newest.clone();
    h.settle("the note", move |_| first().display_text.contains("Is it?"));
    let note = newest();
    assert_eq!((note.kind, note.display_text), (EntryKind::Excerpt, format!("{PASSAGE}Is it?")));
}

#[test]
fn a_reading_goes_on_the_list_is_read_and_can_be_put_back() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes", |cx| !book.read(cx).entries.is_empty());
    let id = h.cx.update(|cx| book.read(cx).entries.iter().find(|e| e.resources > 1).expect("a note with reading").id);
    h.with(&book, |b, _, cx| b.select(id, cx));
    h.settle("the note", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == id));
    let reading = h.cx.update(|cx| book.read(cx).detail.as_ref().expect("a note").resources[0].resource.clone());
    assert!(has(&mut h, &format!("Read later: {}", reading.title)));

    let list = h.cx.update(ReadingList::shared);
    h.settle("the list", |cx| list.read(cx).items.is_some());
    h.with(&list, |l, window, cx| l.toggle(&reading, None, window, cx));
    h.settle("on the list", |cx| list.read(cx).waiting(&reading).is_some());
    assert!(has(&mut h, &format!("On your list: {}", reading.title)));

    h.with(&book, |b, _, cx| b.set_view(BookView::ToRead, cx));
    h.render();
    assert!(has(&mut h, &format!("Mark as read: {}", reading.title)));
    let item = h.cx.update(|cx| list.read(cx).waiting(&reading).cloned().expect("it is there"));
    h.with(&list, |l, window, cx| l.mark_read(&item, window, cx));
    h.settle("read", |cx| list.read(cx).waiting(&reading).is_none());
    assert_eq!(h.cx.update(|cx| list.read(cx).items.as_ref().map(Vec::len)), Some(1), "it stays among what was read");
    h.with(&list, |l, window, cx| l.remove(&item, window, cx));
    h.settle("gone", |cx| list.read(cx).items.as_ref().is_some_and(Vec::is_empty));
    press_named(&mut h, &format!("Undo: put {} back", reading.title));
    h.settle("back", |cx| list.read(cx).waiting(&reading).is_some_and(|i| i.added_at == item.added_at));
}

#[test]
fn a_note_about_a_reading_leaves_what_waits_alone() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes", |cx| !book.read(cx).entries.is_empty());
    h.press("ctrl-j");
    type_text(&mut h, "Half a thought");
    h.close_overlay();
    let id = h.cx.update(|cx| book.read(cx).entries.iter().find(|e| e.resources > 0).expect("a note with reading").id);
    h.with(&book, |b, _, cx| b.select(id, cx));
    h.settle("the note", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == id));
    let reading = h.cx.update(|cx| book.read(cx).detail.as_ref().expect("a note").resources[0].resource.clone());
    let list = h.cx.update(ReadingList::shared);
    h.with(&list, |l, window, cx| l.toggle(&reading, None, window, cx));
    h.with(&book, |b, _, cx| b.set_view(BookView::ToRead, cx));
    h.settle("on the list", |cx| list.read(cx).waiting(&reading).is_some());

    press_named(&mut h, &format!("Write a note about {}", reading.title));
    assert_eq!(captured(&mut h), "");
    let cap = capture_box(&mut h);
    let about = h.cx.update(|cx| cap.read(cx).source.clone().expect("a source"));
    assert_eq!(about.work, reading.title);
    type_text(&mut h, "Worth reading twice");
    h.press("ctrl-enter");
    h.settle("kept", |cx| cap.read(cx).kept);
    h.press("ctrl-j");
    assert_eq!(captured(&mut h), "Half a thought");
}

#[test]
fn an_earlier_note_is_shown_until_it_is_hidden_or_turned_off() {
    let mut h = open(Screen::Welcome);
    let earlier = h.cx.update(Earlier::shared);
    h.settle("a note", |cx| earlier.read(cx).note.is_some());
    assert!(has(&mut h, "Hide for today"));
    press_named(&mut h, "Hide for today");
    assert!(!has(&mut h, "Hide for today"));
    assert_eq!(futures_block(h.core.earlier_note(false)), None, "not again today");
    assert!(futures_block(h.core.earlier_note(true)).is_some(), "unless it is asked for");

    let mut h = open(Screen::Welcome);
    let earlier = h.cx.update(Earlier::shared);
    h.settle("a note", |cx| earlier.read(cx).note.is_some());
    futures_block(h.core.update_settings(SettingsEdit::set("/ui/earlier_note", false.into())));
    for _ in 0..5 {
        h.render();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!has(&mut h, "Hide for today"));
}
