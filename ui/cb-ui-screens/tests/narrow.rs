//! Pages at half width, as two of them side by side are, and what one page has to do with another that is in sight too
//! (docs/design/side-by-side.md).

mod common;

use cb_types::{DeleteMode, DocId, EntryKind, SaveReason};
use cb_ui_kit::{Screen, Workspace};
use cb_ui_screens::book::BookView;
use cb_ui_screens::essay::Pane;
use cb_ui_screens::{BookScreen, DialogueScreen, EssayScreen, HistoryScreen, SettingsScreen};
use common::*;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, ElementId, Entity, Focusable as _, px, size};

/// The narrowest page there is. The sidebar hides itself in a window like this, which leaves a margin of 8 px.
const NARROWEST: f32 = 360.;

/// Makes the window as narrow as that, at this text size.
fn narrow(h: &mut H, text: f32) {
    let look = cb_types::settings::UiSettings { ui_scale: text, ..Default::default() };
    h.cx.update(|cx| cb_ui_kit::theme::apply(&look, cx));
    wide(h, (NARROWEST + 8.) * text);
}

fn wide(h: &mut H, width: f32) {
    h.cx.simulate_window_resize(h.any(), size(px(width), px(900.)));
    h.render();
    h.render();
}

fn press_on(h: &mut H, id: impl Into<ElementId>) {
    let (any, id) = (h.any(), id.into());
    h.cx.update_window(any, |_, window, cx| window.click(id, cx)).unwrap();
    h.render();
}

/// Where the control is, from left to right, if it is there.
fn find(h: &mut H, id: impl Into<ElementId>) -> Option<(f32, f32)> {
    let (any, id) = (h.any(), id.into());
    let bounds = h.cx.update_window(any, |_, window, _| window.try_find(id).map(|e| e.bounds())).unwrap()?;
    Some((bounds.left().into(), bounds.right().into()))
}

/// Opens the menu of that button and chooses the item `down` rows below its first.
fn choose(h: &mut H, button: &'static str, down: usize) {
    press_on(h, button);
    for _ in 0..=down {
        h.press("down");
    }
    h.press("enter");
}

/// No control below the title strip reaches past an edge of the window.
fn all_in_reach(h: &mut H, page: &str) {
    let any = h.any();
    let (edge, strip, all) = h
        .cx
        .update_window(any, |_, window, _| {
            let all: Vec<_> = window.elements().into_iter().map(|e| (format!("{:?}", e.path().last()), e.bounds())).collect();
            (f32::from(window.viewport_size().width), 40. * cb_ui_kit::theme::scale(), all)
        })
        .unwrap();
    let mut seen = 0;
    for (name, bounds) in all.iter().filter(|(_, b)| f32::from(b.top()) >= strip && f32::from(b.size.width) > 0.) {
        let (left, right) = (f32::from(bounds.left()), f32::from(bounds.right()));
        assert!(left >= -0.5 && right <= edge + 0.5, "{page}: {name} goes from {left} to {right} in {edge}");
        seen += 1;
    }
    assert!(seen > 0, "{page} has controls");
}

fn open_screen(h: &mut H, screen: Screen) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(screen, window, cx));
    h.render();
}

/// An essay called `title` in a tab of its own.
fn essay(h: &mut H, title: &str, text: &str) -> (Entity<EssayScreen>, DocId) {
    let doc = futures_block(h.core.new_doc(None, title.into())).meta.id;
    futures_block(h.core.save_doc(doc, text.into(), SaveReason::Autosave));
    open_screen(h, Screen::Essay { doc: Some(doc) });
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some() && !essay.read(cx).editor.read(cx).save_markdown().is_empty());
    (essay, doc)
}

fn text_of(h: &mut H, essay: &Entity<EssayScreen>) -> String {
    h.cx.update(|cx| essay.read(cx).editor.read(cx).save_markdown())
}

/// Opens the first note of that kind in the Common Book, the page in use.
fn open_note(h: &mut H, kind: EntryKind) -> Entity<BookScreen> {
    let book = h.active::<BookScreen>();
    h.settle("notes", |cx| book.read(cx).entries.iter().any(|e| e.kind == kind));
    let id = h.cx.update(|cx| book.read(cx).entries.iter().find(|e| e.kind == kind).unwrap().id);
    h.with(&book, |b, _, cx| b.select(id, cx));
    h.settle("the note", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == id));
    book
}

#[test]
fn nothing_is_out_of_reach_on_the_narrowest_page() {
    for text in [1., 1.3, 1.6] {
        let mut h = open(Screen::Welcome);
        narrow(&mut h, text);
        all_in_reach(&mut h, "welcome");

        let long = "What the clock does not measure, and why that matters to whoever waits";
        let (one, doc) = essay(&mut h, long, "# Waiting\n\nOne waits for something.\n");
        all_in_reach(&mut h, "an essay");
        for pane in [Pane::Outline, Pane::Argument, Pane::Related, Pane::Sources, Pane::Discuss] {
            h.with(&one, |e, _, cx| e.set_pane(pane, cx));
            h.render();
            all_in_reach(&mut h, "an essay with its side panel");
        }
        h.with(&one, |e, _, cx| e.toggle_side(cx));
        h.press("ctrl-f");
        all_in_reach(&mut h, "the bar for finding");
        h.press("ctrl-h");
        all_in_reach(&mut h, "the bar for replacing");
        h.press("escape");
        h.press("f2");
        all_in_reach(&mut h, "the box for the name");
        h.press("escape");

        add(&mut h, &one, "Really. ");
        open_screen(&mut h, Screen::History { doc, title: long.into() });
        let history = h.active::<HistoryScreen>();
        h.settle("the versions", |cx| history.read(cx).shown.is_some());
        all_in_reach(&mut h, "the versions");

        open_screen(&mut h, Screen::Dialogue { id: None });
        all_in_reach(&mut h, "a new dialogue");
        type_text(&mut h, &format!("{}https://example.org/{}", "Why is a heap a heap? ".repeat(20), "x".repeat(300)));
        h.press("ctrl-enter");
        let talk = h.active::<DialogueScreen>();
        h.settle("a reply", |cx| !talk.read(cx).is_busy());
        all_in_reach(&mut h, "a dialogue");

        open_screen(&mut h, Screen::Book);
        let book = open_note(&mut h, EntryKind::Quote);
        all_in_reach(&mut h, "an open note");
        h.with(&book, |b, window, cx| b.edit_note(window, cx));
        h.render();
        all_in_reach(&mut h, "a note being changed");
        h.press("escape");
        h.with(&book, |b, window, cx| b.close_note(window, cx));
        h.render();
        all_in_reach(&mut h, "the Common Book");

        open_screen(&mut h, Screen::Settings);
        let settings = h.active::<SettingsScreen>();
        h.settle("the settings", |cx| settings.read(cx).ui.is_some());
        for page in ["Local AI", "Backups"] {
            press_named(&mut h, page);
            all_in_reach(&mut h, page);
        }

        let note = h.cx.update(|cx| book.read(cx).entries[0].id);
        futures_block(h.core.delete_entry(note, DeleteMode::SoftDelete));
        open_screen(&mut h, Screen::Trash);
        for _ in 0..100 {
            h.render();
            if find(&mut h, ("restore", 0usize)).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(find(&mut h, ("trash-more", 0usize)).is_some() && find(&mut h, ("delete-for-good", 0usize)).is_none());
        all_in_reach(&mut h, "the trash");
    }
}

#[test]
fn the_lessons_fit_on_the_narrowest_page() {
    let mut h = open(Screen::Welcome);
    let course = futures_block(h.core.add_lessons(cb_text::lessons::INCLUDED[0].text.into(), None));
    for text in [1., 1.6] {
        narrow(&mut h, text);
        open_screen(&mut h, Screen::Lessons { id: None });
        all_in_reach(&mut h, "the books");
        open_screen(&mut h, Screen::Lessons { id: Some(course) });
        for _ in 0..100 {
            h.render();
            if find(&mut h, "lesson-chapters").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(find(&mut h, "lesson-chapters").is_some(), "the chapters are in a menu");
        all_in_reach(&mut h, "the page about the book");
        h.press("pagedown");
        choose(&mut h, "lesson-chapters", 2);
        all_in_reach(&mut h, "a chapter");
    }
}

#[test]
fn what_the_row_of_formats_has_no_room_for_is_in_its_menu() {
    let mut h = open(Screen::Welcome);
    let (one, _) = essay(&mut h, "Waiting", "One waits.\n");
    assert!(find(&mut h, "tb-more").is_none(), "there is room for all of them");
    narrow(&mut h, 1.);
    let editor = h.cx.update(|cx| one.read(cx).editor.clone());
    let focus = h.cx.update(|cx| editor.read(cx).focus_handle(cx));
    h.with(&editor, |_, window, cx| window.focus(&focus, cx));
    // Underline, Strikethrough, Link, Footnote, and then the lists.
    choose(&mut h, "tb-more", 4);
    assert_eq!(text_of(&mut h, &one), "- One waits.\n");
    assert!(h.with(&editor, |_, window, _| focus.is_focused(window)), "the keyboard stays in the text");
}

#[test]
fn the_side_panel_lies_over_the_text_or_gives_way() {
    let mut h = open(Screen::Welcome);
    let (one, _) = essay(&mut h, "Waiting", "# Waiting\n\nOne waits.\n\n## Longer\n\nAnd waits.\n");
    let open = |h: &mut H| h.cx.update(|cx| one.read(cx).side_open);
    h.with(&one, |e, _, cx| e.set_pane(Pane::Outline, cx));
    h.render();

    // Beside the text there is no room for it any more, until the page is wide again.
    narrow(&mut h, 1.);
    assert!(!open(&mut h));
    wide(&mut h, 1440.);
    assert!(open(&mut h));

    // Opened there it lies over the text, and leaves when a place in the text was chosen.
    narrow(&mut h, 1.);
    press_on(&mut h, "essay-side");
    assert!(open(&mut h));
    h.settle("the headings", |_| true);
    let tab = |h: &mut H| control_names(h).iter().any(|n| n == "Longer");
    assert!(tab(&mut h));
    press_named(&mut h, "Longer");
    assert!(!open(&mut h));
    press_on(&mut h, "essay-side");
    click(&mut h, 12., 600.);
    assert!(!open(&mut h), "a click on the text beside it goes back to that");

    // Closed by hand after it gave way, it stays closed.
    wide(&mut h, 1440.);
    press_on(&mut h, "essay-side");
    assert!(open(&mut h));
    narrow(&mut h, 1.);
    press_on(&mut h, "essay-side");
    assert!(open(&mut h));
    press_on(&mut h, "essay-side");
    wide(&mut h, 1440.);
    assert!(!open(&mut h));
}

/// Looking for readings goes online and replaces the list somebody is working with, so it waits to be asked for.
#[test]
fn the_side_panel_comes_back_with_the_readings_it_had() {
    let mut h = open(Screen::Welcome);
    let (one, _) = essay(&mut h, "Waiting", "One waits for something to come.\n\nBoredom and attention are older.\n");
    h.with(&one, |e, _, cx| e.set_pane(Pane::Sources, cx));
    h.settle("the readings", |cx| one.read(cx).sources.len() > 1);
    let readings = h.cx.update(|cx| one.read(cx).sources.clone());
    let editor = h.cx.update(|cx| one.read(cx).editor.clone());
    h.with(&editor, |v, window, cx| v.go_to_place(50, 0., window, cx));
    narrow(&mut h, 1.);
    h.cx.update(|cx| assert!(!one.read(cx).side_open));
    wide(&mut h, 1440.);
    h.cx.update(|cx| assert!(one.read(cx).side_open));
    // Other readings would be there after half a second.
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        h.render();
    }
    h.cx.update(|cx| assert!(one.read(cx).sources == readings));
}

#[test]
fn an_open_note_covers_the_list_and_closing_it_goes_back() {
    let mut h = open(Screen::Book);
    let book = open_note(&mut h, EntryKind::Quote);
    let (left, _) = find(&mut h, "close-note").expect("the panel beside the list");
    assert!(left > 1300.);
    narrow(&mut h, 1.);
    let (_, right) = find(&mut h, "insert-in-essay").expect("the note");
    assert!(right < NARROWEST);
    press_on(&mut h, "close-note");
    h.cx.update(|cx| assert!(book.read(cx).selected.is_none()));
    assert!(find(&mut h, "insert-in-essay").is_none());
}

#[test]
fn the_views_that_do_not_fit_are_in_a_menu() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    assert!(find(&mut h, "book-more-views").is_none());
    narrow(&mut h, 1.);
    choose(&mut h, "book-more-views", 1);
    h.cx.update(|cx| assert_eq!(book.read(cx).view, BookView::ToRead));
}

/// Writes `words` at the beginning, and saves them.
fn add(h: &mut H, essay: &Entity<EssayScreen>, words: &str) {
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    h.with(&editor, |v, window, cx| v.insert_at_caret(words, window, cx));
    h.with(essay, |e, window, cx| e.save(SaveReason::Explicit, window, cx));
    h.settle("saved", |cx| essay.read(cx).is_saved());
}

/// "Waiting" with two versions, its page and, in use, its history.
fn two_versions(h: &mut H) -> (Entity<EssayScreen>, Entity<HistoryScreen>) {
    let (one, doc) = essay(h, "Waiting", "The first draft.\n");
    add(h, &one, "No longer ");
    open_screen(h, Screen::History { doc, title: "Waiting".into() });
    let history = h.active::<HistoryScreen>();
    h.settle("two versions", |cx| history.read(cx).snapshots.len() > 1 && history.read(cx).shown.is_some());
    (one, history)
}

#[test]
fn a_version_is_chosen_in_the_menu_and_restored_in_the_open_essay() {
    let mut h = open(Screen::Welcome);
    let (one, history) = two_versions(&mut h);
    assert!(find(&mut h, "versions").is_none(), "they are in a list");
    narrow(&mut h, 1.);
    let last = h.cx.update(|cx| history.read(cx).snapshots.len() - 1);
    choose(&mut h, "versions", last);
    h.settle("the first draft", |cx| {
        let history = history.read(cx);
        history.shown.as_ref().is_some_and(|s| s.0 == history.snapshots[last].id)
    });
    press_on(&mut h, "restore");
    h.settle("restored", |cx| one.read(cx).editor.read(cx).save_markdown() == "The first draft.\n");
}

#[test]
fn the_versions_in_sight_follow_what_is_saved() {
    let mut h = open(Screen::Welcome);
    let (one, history) = two_versions(&mut h);
    let before = h.cx.update(|cx| history.read(cx).snapshots.clone());
    let shown = h.cx.update(|cx| history.read(cx).shown.as_ref().unwrap().0);
    // It is saved on the other side, while the history stays in sight.
    add(&mut h, &one, "And ");
    h.settle("one more version", |cx| history.read(cx).snapshots.len() > before.len());
    h.cx.update(|cx| assert_eq!(history.read(cx).shown.as_ref().unwrap().0, shown, "the one shown stays"));
}

#[test]
fn a_note_goes_into_the_essay_in_sight_or_the_one_used_last() {
    let mut h = open(Screen::Welcome);
    let (one, _) = essay(&mut h, "One", "First.\n");
    let (two, _) = essay(&mut h, "Two", "Second.\n");
    open_screen(&mut h, Screen::Book);
    open_note(&mut h, EntryKind::Quote);
    press_on(&mut h, "insert-in-essay");
    h.settle("in the second", |cx| two.read(cx).editor.read(cx).save_markdown().contains("> "));
    assert_eq!(text_of(&mut h, &one), "First.\n");

    // Now the first is in front, and beside the Common Book if there are two sides.
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let first = ws.tabs.iter().position(|t| t.title == "One").expect("the first essay");
        ws.activate(first, window, cx);
    });
    h.render();
    h.with(&ws, |ws: &mut Workspace, window, cx| ws.open_beside(Screen::Book, window, cx));
    h.render();
    let second = text_of(&mut h, &two);
    press_on(&mut h, "insert-in-essay");
    h.settle("in the first", |cx| one.read(cx).editor.read(cx).save_markdown().contains("> "));
    assert_eq!(text_of(&mut h, &two), second);
}

#[test]
fn only_the_page_in_use_says_how_many_words_it_has() {
    let mut h = open(Screen::Welcome);
    let (one, _) = essay(&mut h, "One", "First.\n");
    let editor = h.cx.update(|cx| one.read(cx).editor.clone());
    h.with(&editor, |v, window, cx| v.insert_at_caret("And more. ", window, cx));
    h.render();
    let ws = h.ws.clone();
    let line = |h: &mut H| h.cx.update(|cx| ws.read(cx).status_left.to_string());
    assert_eq!(line(&mut h), "3 words");
    open_screen(&mut h, Screen::Book);
    h.with(&ws, |ws, _, cx| ws.set_status("Archived", cx));
    add(&mut h, &one, "Still ");
    assert_eq!(line(&mut h), "Archived");
}

#[test]
fn a_note_that_was_saved_leaves_the_keyboard_where_it_is() {
    let mut h = open(Screen::Welcome);
    let (one, _) = essay(&mut h, "One", "First.\n");
    open_screen(&mut h, Screen::Book);
    let book = open_note(&mut h, EntryKind::Quote);
    h.with(&book, |b, window, cx| b.edit_note(window, cx));
    h.render();
    let form = h.cx.update(|cx| book.read(cx).editing().cloned()).expect("the form");
    let title = h.cx.update(|cx| form.read(cx).title.clone());
    h.with(&title, |t, window, cx| t.set_value("Another title", window, cx));
    h.render();
    let (ws, editor) = (h.ws.clone(), h.cx.update(|cx| one.read(cx).editor.clone()));
    let focus = h.cx.update(|cx| editor.read(cx).focus_handle(cx));
    // The other page is clicked before the note is saved.
    h.with(&form, |f, window, cx| f.save(window, cx));
    h.with(&ws, |ws, window, cx| {
        let first = ws.tabs.iter().position(|t| t.title == "One").expect("the essay");
        ws.activate(first, window, cx);
        window.focus(&focus, cx);
    });
    h.settle("the note is saved", |cx| book.read(cx).editing().is_none());
    assert!(h.with(&editor, |_, window, _| focus.is_focused(window)));
}

#[test]
fn the_settings_have_their_pages_over_them_on_a_narrow_page() {
    let mut h = open(Screen::Settings);
    let settings = h.active::<SettingsScreen>();
    h.settle("the settings", |cx| settings.read(cx).ui.is_some());
    narrow(&mut h, 1.);
    press_named(&mut h, "Writing");
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "Line width: Wide"), "{names:?}");
    all_in_reach(&mut h, "the page about writing");
}
