//! Headless smoke tests: every screen builds, loads from FakeCore and renders; the main action of
//! each screen works end to end against FakeCore (no disk, no Ollama).

mod common;

use std::time::Duration;

use cb_ui_kit::{Screen, Workspace};
use cb_ui_screens::settings::Page;
use cb_ui_screens::{
    BookScreen, CaptureOverlay, DialogueScreen, EssayScreen, HistoryScreen, SettingsScreen, WelcomeScreen,
};
use common::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, px, size};

#[test]
fn welcome_screen() {
    let mut h = open(Screen::Welcome);
    let _ = h.active::<WelcomeScreen>();
    h.render();
}

#[test]
fn essay_screen_open_edit_save_inspector_insert() {
    let mut h = open(Screen::Essay { doc: None });

    // Type a passage and save through CoreApi.
    let (essay, editor) = essay_with_text(&mut h);
    h.with(&editor, |v, window, cx| {
        v.load_markdown("# On boredom\n\nBoredom and attention shape the imagination of a writer.\n", window, cx)
    });
    h.with(&essay, |e, window, cx| e.save(cb_types::SaveReason::Explicit, window, cx));
    h.settle("saved", |cx| essay.read(cx).doc.as_ref().is_some_and(|d| d.word_count > 0));

    // The side panel is closed, and looks nothing up, until it is asked for.
    h.cx.update(|cx| {
        let e = essay.read(cx);
        assert!(!e.side_open && e.suggestions.is_empty());
    });
    h.with(&essay, |e, _, cx| e.toggle_side(cx));
    h.settle("related notes looked up", |cx| !essay.read(cx).suggestions.is_empty());
    h.with(&essay, |e, _, cx| e.toggle_side(cx));
    h.cx.update(|cx| assert!(!essay.read(cx).side_open));

    // Asking for a part of the panel opens it.
    for pane in [cb_ui_screens::essay::Pane::Sources, cb_ui_screens::essay::Pane::Discuss, cb_ui_screens::essay::Pane::Related] {
        h.with(&essay, |e, _, cx| e.set_pane(pane, cx));
        h.render();
        h.cx.update(|cx| assert!(essay.read(cx).side_open));
    }

    // Insert picker (Ctrl+;) opens as an overlay.
    h.with(&essay, |e, window, cx| e.open_insert_picker(window, cx));
    h.settle("insert picker open", |_| true);
    assert!(h.has_overlay());
    h.render();
    h.close_overlay();

    // Inserting a note from the book lands in the essay.
    let before = h.cx.update(|cx| editor.read(cx).save_markdown());
    let core = h.cx.update(|cx| cb_ui_kit::core(cx));
    let page = futures_block(core.query_entries(cb_types::EntryQuery { limit: 1, ..Default::default() }));
    let first = page.items.into_iter().next().expect("sample notes");
    h.with(&essay, |e, window, cx| e.insert_note(first.id, first.kind, window, cx));
    h.settle("note inserted", |cx| editor.read(cx).save_markdown() != before);
}

/// Opens the first note in the side panel and waits for it.
fn pick_first(h: &mut H, book: &Entity<BookScreen>) {
    h.with(book, |b, _, cx| {
        let first = b.entries[0].id;
        b.select(first, cx);
    });
    h.settle("note shown", |cx| book.read(cx).detail.is_some());
}

#[test]
fn book_screen_views_detail_history() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    h.cx.update(|cx| {
        let b = book.read(cx);
        assert!(b.selected.is_none() && b.detail.is_none(), "no note is open until one is picked");
    });
    pick_first(&mut h, &book);
    h.with(&book, |b, window, cx| b.close_note(window, cx));
    h.render();
    h.cx.update(|cx| assert!(book.read(cx).detail.is_none()));

    h.with(&book, |b, _, cx| b.set_view(cb_ui_screens::book::BookView::Quotes, cx));
    h.settle("quotes view", |cx| {
        let b = book.read(cx);
        !b.entries.is_empty()
            && b.entries.iter().all(|e| matches!(e.kind, cb_types::EntryKind::Quote | cb_types::EntryKind::Excerpt))
    });

    // ⋯ → Version history opens the dialog over the workspace.
    h.with(&book, |b, _, cx| b.set_view(cb_ui_screens::book::BookView::Thoughts, cx));
    h.settle("thoughts view", |cx| {
        let b = book.read(cx);
        !b.entries.is_empty() && b.entries.iter().all(|e| !matches!(e.kind, cb_types::EntryKind::Quote | cb_types::EntryKind::Excerpt))
    });
    pick_first(&mut h, &book);
    h.with(&book, |b, window, cx| b.open_history(window, cx));
    h.settle("history dialog", |_| true);
    assert!(h.has_overlay());
    h.render();
    h.close_overlay();
}

#[test]
fn three_readings_then_more() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    let id = h.cx.update(|cx| book.read(cx).entries.iter().find(|e| e.resources > 0).expect("a note with reading").id);
    h.with(&book, |b, _, cx| b.select(id, cx));
    h.settle("note shown", |cx| book.read(cx).detail.is_some());
    h.with(&book, |b, _, cx| {
        let list = &mut b.detail.as_mut().unwrap().resources;
        let one = list[0].clone();
        *list = (1..=5)
            .map(|n| {
                let mut r = one.clone();
                r.resource.id = cb_types::ResourceId::new();
                r.resource.title = format!("Reading {n}");
                r
            })
            .collect();
        cx.notify();
    });
    let shown = |names: &[String]| names.iter().filter(|n| n.starts_with("Reading ")).count();
    let names = control_names(&mut h);
    assert_eq!(shown(&names), 3, "{names:?}");
    assert!(names.iter().any(|n| n == "More readings"), "{names:?}");
    h.with(&book, |b, _, cx| b.show_all_readings(true, cx));
    let names = control_names(&mut h);
    assert_eq!(shown(&names), 5, "{names:?}");
    assert!(names.iter().any(|n| n == "Fewer readings"), "{names:?}");
}

#[test]
fn capture_overlay_keeps_a_note() {
    let mut h = open(Screen::Capture);
    assert!(h.has_overlay(), "Capture opens as an overlay");
    h.render();
    h.close_overlay();

    // Ctrl+J opens it again.
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.press("ctrl-j", cx)).unwrap();
    h.cx.run_until_parked();
    assert!(h.has_overlay());
    h.close_overlay();

    // Keeping (Ctrl+Enter's handler) stores the note through CoreApi.
    let cap = h.cx.update_window(any, |_, window, cx| cx.new(|cx| CaptureOverlay::new(window, cx))).unwrap();
    h.with(&cap, |c, window, cx| {
        c.set_text("Attention is the rarest form of generosity.", window, cx);
        c.submit(window, cx);
    });
    h.settle("kept", |cx| cap.read(cx).kept);
}

#[test]
fn dialogue_screen_start_and_stream() {
    let mut h = open(Screen::Dialogue { id: None });
    let dlg = h.active::<DialogueScreen>();
    h.render();
    h.with(&dlg, |d, window, cx| {
        d.set_draft("Is boredom a precondition for original thought?", window, cx);
        d.send(None, window, cx);
    });
    h.settle("dialogue started with a reply", |cx| {
        let d = dlg.read(cx);
        d.view.as_ref().is_some_and(|v| v.turns.len() >= 2) && !d.is_busy()
    });
}

#[test]
fn settings_models_recalibrate() {
    let mut h = open(Screen::Settings);
    let st = h.active::<SettingsScreen>();
    h.settle("models listed", |cx| !st.read(cx).models.is_empty() && st.read(cx).status.is_some());
    h.with(&st, |s, window, cx| s.recalibrate(window, cx));
    h.settle("calibrated", |cx| st.read(cx).calibration.is_some());
}

#[test]
fn essay_version_history_screen() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    let doc = h.cx.update(|cx| essay.read(cx).doc.clone().unwrap());
    let ws = h.ws.clone();
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| {
        ws.update(cx, |w, cx| w.open(Screen::History { doc: doc.id, title: doc.title.clone() }, window, cx))
    })
    .unwrap();
    let _ = h.active::<HistoryScreen>();
    h.render();
}

#[test]
fn book_delete_moves_to_trash_and_undo_restores() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    pick_first(&mut h, &book);
    let gone = h.cx.update(|cx| book.read(cx).selected).expect("a selection");
    h.with(&book, |b, window, cx| b.delete_selected(window, cx));
    h.settle("row removed, next selected", |cx| {
        let b = book.read(cx);
        !b.entries.iter().any(|e| e.id == gone) && b.selected.is_some_and(|s| s != gone)
    });
    h.render();
    h.with(&book, |b, window, cx| b.undo_delete(window, cx));
    h.settle("restored", |cx| book.read(cx).entries.iter().any(|e| e.id == gone));
}

#[test]
fn a_held_delete_takes_one_note_and_undo_brings_every_note_back() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    let before = h.cx.update(|cx| book.read(cx).entries.len());
    pick_first(&mut h, &book);
    h.with(&book, |b, window, cx| b.focus.focus(window, cx));
    h.render();

    h.press("delete");
    for _ in 0..5 {
        h.repeat("delete");
    }
    h.settle("one note in the trash", |cx| !book.read(cx).trashed.is_empty() && book.read(cx).detail.is_some());
    for _ in 0..5 {
        h.repeat("delete");
        std::thread::sleep(Duration::from_millis(10));
    }
    h.cx.update(|cx| assert_eq!(book.read(cx).trashed.len(), 1, "a held key deletes one note"));

    h.press("delete");
    h.settle("two notes in the trash", |cx| book.read(cx).trashed.len() == 2);
    h.with(&book, |b, window, cx| b.undo_delete(window, cx));
    h.settle("both notes back", |cx| book.read(cx).trashed.is_empty() && book.read(cx).entries.len() == before);
}

#[test]
fn shortcuts_work_after_the_focused_control_is_gone() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    pick_first(&mut h, &book);
    h.with(&book, |b, window, cx| b.panel.focus(window, cx));
    h.render();
    // The panel goes away without handing the keyboard on, as a menu item does that closes its own menu.
    h.with(&book, |b, _, cx| {
        b.selected = None;
        b.detail = None;
        cx.notify();
    });
    h.render();
    h.render();
    h.press("ctrl-p");
    assert!(h.has_overlay(), "Ctrl+P still opens the palette");
}

#[test]
fn a_note_outside_the_list_stays_open() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    let quote = |k| matches!(k, cb_types::EntryKind::Quote | cb_types::EntryKind::Excerpt);
    let thought = h.cx.update(|cx| book.read(cx).entries.iter().find(|e| !quote(e.kind)).expect("a thought").id);
    h.with(&book, |b, _, cx| b.set_view(cb_ui_screens::book::BookView::Quotes, cx));
    h.settle("quotes view", |cx| {
        let b = book.read(cx);
        !b.entries.is_empty() && b.entries.iter().all(|e| quote(e.kind))
    });
    // As from the Related list of a quote; then the list is read again (a pin, a new note).
    h.with(&book, |b, _, cx| b.select(thought, cx));
    h.settle("note shown", |cx| book.read(cx).detail.is_some());
    h.with(&book, |b, _, cx| {
        b.entries.clear();
        b.reload(cx);
    });
    h.settle("list read again", |cx| !book.read(cx).entries.is_empty());
    h.cx.update(|cx| assert_eq!(book.read(cx).selected, Some(thought)));

    // A note that was in the list and no longer is has gone away: its panel closes.
    let listed = h.cx.update(|cx| book.read(cx).entries[0].id);
    h.with(&book, |b, _, cx| b.select(listed, cx));
    h.settle("note shown", |cx| book.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == listed));
    let core = h.cx.update(|cx| cb_ui_kit::core(cx));
    futures_block(core.delete_entry(listed, cb_types::DeleteMode::SoftDelete));
    h.settle("panel closed", |cx| book.read(cx).selected.is_none());
}

#[test]
fn escape_closes_the_menu_before_the_note() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    pick_first(&mut h, &book);
    h.with(&book, |b, window, cx| {
        b.menu_open = true;
        b.panel.focus(window, cx);
        cx.notify();
    });
    h.render();
    h.press("escape");
    h.cx.update(|cx| assert!(!book.read(cx).menu_open && book.read(cx).detail.is_some()));
    h.press("escape");
    h.cx.update(|cx| assert!(book.read(cx).detail.is_none()));
    h.press("ctrl-p");
    assert!(h.has_overlay());
}

#[test]
fn a_message_that_was_not_sent_comes_back() {
    let mut h = open(Screen::Dialogue { id: None });
    let dlg = h.active::<DialogueScreen>();
    h.render();
    let first = "Is boredom a precondition for original thought, or only for daydreams about it?";
    h.with(&dlg, |d, window, cx| {
        d.set_draft(first, window, cx);
        d.send(None, window, cx);
    });
    h.settle("a reply", |cx| dlg.read(cx).view.as_ref().is_some_and(|v| v.turns.len() >= 2) && !dlg.read(cx).is_busy());
    // The dialogue and its tab are called by how it began.
    let title = "Is boredom a precondition for original thought, or only for…";
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        assert_eq!(dlg.read(cx).view.as_ref().unwrap().title, title);
        let ws = ws.read(cx);
        assert_eq!(ws.tabs[ws.active.unwrap()].title, title);
    });

    // A dialogue the core does not know: sending fails.
    h.with(&dlg, |d, window, cx| {
        d.view.as_mut().unwrap().id = cb_types::DialogueId::new();
        d.set_draft("A long thought.", window, cx);
        d.send(None, window, cx);
    });
    h.settle("the failure is told", |cx| dlg.read(cx).error.is_some());
    h.cx.update(|cx| {
        assert!(!dlg.read(cx).is_busy());
        assert_eq!(dlg.read(cx).composer.read(cx).value().to_string(), "A long thought.");
    });

    // Also when the next one was begun meanwhile.
    h.with(&dlg, |d, window, cx| {
        d.send(None, window, cx);
        d.set_draft("And another", window, cx);
    });
    h.settle("the failure is told again", |cx| dlg.read(cx).error.is_some());
    h.cx.update(|cx| {
        let composer = dlg.read(cx).composer.read(cx);
        assert_eq!(composer.value().to_string(), "A long thought.\n\nAnd another");
        assert_eq!(composer.cursor(), composer.value().len(), "the caret is at the end");
    });
}

#[test]
fn typing_in_a_dialog_never_reaches_the_essay() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let before = h.cx.update(|cx| editor.read(cx).save_markdown());
    h.press("ctrl-j");
    assert!(h.has_overlay());
    // All over the capture box: its text, its menu row, its edges.
    for (x, y) in [(500., 290.), (720., 300.), (900., 330.), (720., 400.), (650., 420.), (820., 420.)] {
        click(&mut h, x, y);
        let any = h.any();
        h.cx.update_window(any, |_, window, cx| window.input("typed", cx)).unwrap();
        h.render();
    }
    h.cx.update(|cx| assert_eq!(editor.read(cx).save_markdown(), before));
}

#[test]
fn typing_in_the_find_bar_never_reaches_the_essay() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let before = h.cx.update(|cx| editor.read(cx).save_markdown());
    let focus = h.cx.update(|cx| gpui_kit::Focusable::focus_handle(editor.read(cx), cx));
    h.with(&editor, |_, window, cx| window.focus(&focus, cx));
    h.render();
    h.press("ctrl-f");
    // The bar lies at the top right of the text column, its field at its left end.
    for x in [800., 900., 1000.] {
        for y in [185., 195., 203.] {
            click(&mut h, x, y);
            let any = h.any();
            h.cx.update_window(any, |_, window, cx| window.input("x", cx)).unwrap();
            h.render();
        }
    }
    h.cx.update(|cx| assert_eq!(editor.read(cx).save_markdown(), before));
    // Beside the bar the press is for the text.
    click(&mut h, 700., 400.);
    h.with(&editor, |_, window, _| assert!(focus.is_focused(window)));
}

#[test]
fn closing_a_dialog_goes_back_to_where_the_keyboard_was() {
    let mut h = open(Screen::Book);
    let book = h.active::<BookScreen>();
    h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
    pick_first(&mut h, &book);
    h.with(&book, |b, window, cx| b.panel.focus(window, cx));
    h.render();
    h.press("tab");
    let any = h.any();
    let focused = |h: &mut H| h.cx.update_window(any, |_, window, cx| window.focused(cx)).unwrap();
    let was = focused(&mut h);
    h.press("ctrl-j");
    assert_ne!(focused(&mut h), was);
    h.press("escape");
    assert!(!h.has_overlay());
    assert_eq!(focused(&mut h), was);
}

#[test]
fn shortcuts_for_pages_wait_until_a_dialog_is_closed() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let before = h.cx.update(|cx| editor.read(cx).save_markdown());
    h.press("ctrl-j");
    let active = |h: &mut H| {
        let ws = h.ws.clone();
        h.cx.update(|cx| ws.read(cx).active)
    };
    for key in ["ctrl-w", "ctrl-n", "ctrl-e", "ctrl-tab", "ctrl-shift-tab", "ctrl-,"] {
        h.press(key);
        type_text(&mut h, "x");
        assert_eq!((tab_count(&mut h), active(&mut h)), (1, Some(0)), "{key}");
    }
    assert_eq!(captured(&mut h), "xxxxxx");
    h.press("escape");
    h.press("ctrl-e");
    assert_eq!(tab_count(&mut h), 2, "and they work again");
    h.cx.update(|cx| assert_eq!(editor.read(cx).save_markdown(), before));
}

#[test]
fn a_page_that_opens_behind_a_dialog_leaves_it_the_keyboard() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    h.with(&essay, |e, _, cx| e.set_pane(cb_ui_screens::essay::Pane::Discuss, cx));
    h.press("ctrl-j");
    type_text(&mut h, "one ");
    h.with(&h.ws.clone(), |ws, window, cx| ws.open(Screen::Book, window, cx));
    h.render();
    type_text(&mut h, "two");
    assert_eq!(captured(&mut h), "one two");
    h.press("escape");
    let book = h.active::<BookScreen>();
    let any = h.any();
    let on_the_book = h.cx.update_window(any, |_, window, cx| book.read(cx).focus.contains_focused(window, cx)).unwrap();
    assert!(on_the_book, "closing the dialog goes to the page in front");
}

#[test]
fn a_thought_is_not_lost_when_the_box_closes() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    type_text(&mut h, "Time is");
    let first = capture_box(&mut h);
    h.press("ctrl-j");
    assert_eq!(capture_box(&mut h), first, "the same box");
    drop(first);
    type_text(&mut h, " a river");
    // Looking something up closes the box, and so do Escape and a click beside it.
    h.press("ctrl-p");
    h.press("escape");
    h.press("ctrl-j");
    assert_eq!(captured(&mut h), "Time is a river");
    type_text(&mut h, "?");
    h.press("escape");
    let draft = futures_block(h.core.load_draft()).expect("kept for the next start");
    assert_eq!(draft.text, "Time is a river?");

    // The next start of the program.
    h.cx.update(|cx| cb_ui_screens::register(cx));
    h.press("ctrl-j");
    assert_eq!(captured(&mut h), "Time is a river?");
    let pending = h.cx.update(|cx| cb_ui_screens::save_open_note(cx));
    assert!(pending.is_some(), "closing the window writes it too");

    // Once it is kept, or emptied by hand, the next box is empty.
    h.press("ctrl-enter");
    let ws = h.ws.clone();
    h.settle("kept", |cx| !ws.read(cx).has_overlay());
    h.press("ctrl-j");
    assert_eq!(captured(&mut h), "");
    h.cx.update(|cx| assert!(cb_ui_screens::save_open_note(cx).is_none()));
    assert_eq!(futures_block(h.core.load_draft()), None);
    type_text(&mut h, "x");
    h.press("escape");
    h.press("ctrl-j");
    h.press("backspace");
    h.press("escape");
    assert_eq!(futures_block(h.core.load_draft()), None);
}

/// The whole thought is in sight while it is written, and the buttons stay on the page.
#[test]
fn the_capture_box_grows_with_the_thought() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    let overlay = capture_box(&mut h);
    let mut lines_for = |lines: usize| {
        let text = vec!["A line."; lines].join("\n");
        h.with(&overlay, |o, window, cx| o.set_text(&text, window, cx));
        h.render();
        h.render();
        h.cx.update(|cx| {
            let box_ = overlay.read(cx).input().read(cx);
            (box_.text_bounds().expect("drawn").size.height / box_.line_height().expect("a line")).round() as usize
        })
    };
    assert_eq!(lines_for(2), 4);
    assert_eq!(lines_for(15), 15);
    let most = lines_for(200);
    assert!((20..=28).contains(&most), "as many as the page has room for: {most}");
    assert_eq!(lines_for(1), 4);
}

#[test]
fn a_click_above_the_capture_box_closes_it() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    type_text(&mut h, "a");
    click(&mut h, 720., 275.);
    assert!(h.has_overlay(), "inside the box");
    type_text(&mut h, "b");
    assert_eq!(captured(&mut h), "ab");
    click(&mut h, 720., 180.);
    assert!(!h.has_overlay());
}

#[test]
fn tab_closes_a_menu_in_a_dialog() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    h.press("tab");
    let any = h.any();
    let focused = |h: &mut H| h.cx.update_window(any, |_, window, cx| window.focused(cx)).unwrap();
    let button = focused(&mut h);
    for key in ["tab", "shift-tab"] {
        h.press("enter");
        assert_ne!(focused(&mut h), button, "the menu is open");
        h.press(key);
        assert_eq!(focused(&mut h), button, "{key}");
        assert!(h.has_overlay());
    }
    h.press("tab");
    assert_ne!(focused(&mut h), button, "and then it goes on");
}

#[test]
fn enter_twice_starts_one_dialogue() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    h.with(&essay, |e, _, cx| e.set_pane(cb_ui_screens::essay::Pane::Discuss, cx));
    h.render();
    let question = h.cx.update(|cx| essay.read(cx).discuss.clone());
    h.with(&question, |q, window, cx| q.focus(window, cx));
    type_text(&mut h, "What is boredom?");
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| {
        window.press("enter", cx);
        window.press("enter", cx);
    })
    .unwrap();
    let ws = h.ws.clone();
    h.settle("a dialogue", |cx| ws.read(cx).tabs.len() > 1);
    for _ in 0..10 {
        h.cx.executor().advance_clock(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(5));
        h.render();
    }
    assert_eq!(tab_count(&mut h), 2);
    // And the next one starts again.
    h.with(&question, |q, window, cx| q.set_value("And why?", window, cx));
    h.with(&ws, |ws, window, cx| ws.activate(0, window, cx));
    h.with(&question, |q, window, cx| q.focus(window, cx));
    h.render();
    h.press("enter");
    h.settle("another dialogue", |cx| ws.read(cx).tabs.len() == 3);
}

#[test]
fn the_question_about_a_section_can_have_lines() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    h.with(&essay, |e, _, cx| e.set_pane(cb_ui_screens::essay::Pane::Discuss, cx));
    h.render();
    let question = h.cx.update(|cx| essay.read(cx).discuss.clone());
    h.with(&question, |q, window, cx| q.focus(window, cx));
    type_text(&mut h, "What is boredom?");
    h.press("shift-enter");
    type_text(&mut h, "And what is it not?");
    assert_eq!(h.cx.update(|cx| question.read(cx).value().to_string()), "What is boredom?\nAnd what is it not?");
    let any = h.any();
    let focused = |h: &mut H| h.cx.update_window(any, |_, window, cx| window.focused(cx)).unwrap();
    let text = focused(&mut h);
    h.press("tab");
    assert_ne!(focused(&mut h), text, "Tab goes on to the button");
    h.press("shift-tab");
    h.press("enter");
    let ws = h.ws.clone();
    h.settle("a dialogue", |cx| ws.read(cx).tabs.len() > 1);
}

#[test]
fn tab_moves_on_from_a_text_box() {
    // In the capture box it goes round the box.
    let mut h = open(Screen::Book);
    let any = h.any();
    h.press("ctrl-j");
    let focused = |h: &mut H| h.cx.update_window(any, |_, window, cx| window.focused(cx)).unwrap();
    let text = focused(&mut h);
    let mut seen = vec![text.clone()];
    for _ in 0..12 {
        h.press("tab");
        let f = focused(&mut h);
        if f == text {
            break;
        }
        assert!(!seen.contains(&f), "a loop that leaves out the text box");
        seen.push(f);
    }
    assert!((3..=6).contains(&seen.len()), "text, kind and Keep: {}", seen.len());
    assert_eq!(focused(&mut h), text, "and comes back");
    h.press("shift-tab");
    assert_eq!(focused(&mut h), *seen.last().unwrap());
    h.press("escape");
    assert!(!h.has_overlay());

    // In a dialogue it goes on to the buttons, and the text is not indented.
    let mut h = open(Screen::Dialogue { id: None });
    let dlg = h.active::<DialogueScreen>();
    h.with(&dlg, |d, window, cx| {
        d.set_draft("What is time?", window, cx);
        let focus = gpui_kit::Focusable::focus_handle(d.composer.read(cx), cx);
        window.focus(&focus, cx);
    });
    h.render();
    let any = h.any();
    let focused = |h: &mut H| h.cx.update_window(any, |_, window, cx| window.focused(cx)).unwrap();
    let text = focused(&mut h);
    h.press("tab");
    assert_ne!(focused(&mut h), text);
    h.press("shift-tab");
    assert_eq!(focused(&mut h), text);
    h.cx.update(|cx| assert_eq!(dlg.read(cx).composer.read(cx).value().to_string(), "What is time?"));
}

type Step = Box<dyn Fn(&mut Workspace, &mut gpui_kit::Window, &mut gpui_kit::Context<Workspace>)>;

#[test]
fn the_sidebar_does_not_depend_on_the_tabs() {
    let mut h = open(Screen::Book);
    let ws = h.ws.clone();
    h.settle("lists loaded", |cx| !ws.read(cx).recent_dialogues.is_empty());
    let before = listed(&mut h);

    // A new essay is listed with its first word, at the top, also with another one open.
    h.press("ctrl-n");
    type_text(&mut h, "Untitled");
    h.settle("the first is listed", |cx| ws.read(cx).essays.len() == before.len() + 1);
    h.press("ctrl-n");
    type_text(&mut h, "Untitled 2");
    h.settle("the second is listed", |cx| ws.read(cx).essays.len() == before.len() + 2);
    let now = listed(&mut h);
    assert_eq!(now[2..], before[..]);
    assert_eq!(&now[..2], ["Untitled 2", "Untitled"]);

    // Opening an older one, going elsewhere and closing everything leave the list as it is.
    let first = h.cx.update(|cx| ws.read(cx).essays[1].id);
    let steps: [(&str, Step); 4] = [
        ("open", Box::new(move |ws, window, cx| ws.open(Screen::Essay { doc: Some(first) }, window, cx))),
        ("elsewhere", Box::new(|ws, window, cx| ws.open(Screen::Settings, window, cx))),
        ("close one", Box::new(|ws, window, cx| ws.close_tab(1, window, cx))),
        ("close all", Box::new(|ws, window, cx| while !ws.tabs.is_empty() { ws.close_tab(0, window, cx) })),
    ];
    for (what, step) in steps {
        h.with(&ws, |ws, window, cx| step(ws, window, cx));
        h.render();
        h.with(&ws, |ws, _, cx| ws.refresh_lists(cx));
        h.render();
        assert_eq!(listed(&mut h), now, "{what}");
        h.cx.update(|cx| assert!(ws.read(cx).essays_open && !ws.read(cx).dialogues_open, "{what}"));
    }
}

#[test]
fn closing_a_tab_behind_keeps_the_page_in_front() {
    let mut h = open(Screen::Book);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        ws.open(Screen::Settings, window, cx);
        ws.open(Screen::Welcome, window, cx);
        ws.activate(1, window, cx);
        ws.close_tab(0, window, cx);
    });
    h.cx.update(|cx| assert_eq!(ws.read(cx).active_screen(), Some(&Screen::Settings)));
    h.with(&ws, |ws, window, cx| ws.close_tab(1, window, cx));
    h.cx.update(|cx| assert_eq!(ws.read(cx).active_screen(), Some(&Screen::Settings)));
}

#[test]
fn a_middle_click_closes_a_tab() {
    let mut h = open(Screen::Book);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Settings, window, cx));
    h.render();
    let press = |h: &mut H, button| {
        // The first tab, behind the one in front. The sidebar is 240 wide.
        let at = gpui_kit::point(px(290.), px(20.));
        let mut vcx = gpui_kit::VisualTestContext::from_window(h.any(), &h.cx);
        vcx.simulate_mouse_down(at, button, gpui_kit::Modifiers::default());
        vcx.simulate_mouse_up(at, button, gpui_kit::Modifiers::default());
        h.render();
    };
    press(&mut h, gpui_kit::MouseButton::Right);
    h.cx.update(|cx| assert_eq!(ws.read(cx).tabs.len(), 2));
    // Its menu lies over it now.
    h.press("escape");
    press(&mut h, gpui_kit::MouseButton::Middle);
    h.cx.update(|cx| {
        assert_eq!(ws.read(cx).tabs.len(), 1);
        assert_eq!(ws.read(cx).active_screen(), Some(&Screen::Settings));
    });
}

#[test]
fn an_essay_is_named_in_place() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let ws = h.ws.clone();
    h.settle("listed", |cx| !ws.read(cx).essays.is_empty());
    let text = h.cx.update(|cx| gpui_kit::Focusable::focus_handle(editor.read(cx), cx));
    h.with(&editor, |_, window, cx| window.focus(&text, cx));
    h.render();
    let titles = |h: &mut H| {
        h.cx.update(|cx| {
            let tab = ws.read(cx).tabs[0].title.to_string();
            (essay.read(cx).title().to_string(), tab, ws.read(cx).essays[0].title.to_string())
        })
    };
    let all = |t: &str| (t.to_string(), t.to_string(), t.to_string());

    // F2, typing over the old name, Enter.
    h.press("f2");
    h.cx.update(|cx| assert!(essay.read(cx).name_box().is_some()));
    type_text(&mut h, "On boredom");
    h.press("enter");
    h.settle("renamed", |cx| ws.read(cx).essays[0].title == "On boredom");
    assert_eq!(titles(&mut h), all("On boredom"));
    h.with(&editor, |_, window, _| assert!(text.is_focused(window), "the keyboard is back in the text"));

    // Escape leaves it, and so does a name of nothing.
    h.press("f2");
    type_text(&mut h, "Something else");
    h.press("escape");
    h.cx.update(|cx| assert!(essay.read(cx).name_box().is_none()));
    h.press("f2");
    h.press("backspace");
    h.press("enter");
    h.render();
    assert_eq!(titles(&mut h), all("On boredom"));

    // Clicking elsewhere keeps what was typed.
    h.press("f2");
    type_text(&mut h, "On attention");
    click(&mut h, 800., 600.);
    h.settle("renamed again", |cx| ws.read(cx).essays[0].title == "On attention");
    assert_eq!(titles(&mut h), all("On attention"));

    // From the sidebar.
    let id = h.cx.update(|cx| ws.read(cx).essays[0].id);
    h.with(&ws, |ws, window, cx| ws.rename_in_sidebar(id, window, cx));
    h.render();
    type_text(&mut h, "On time");
    h.press("enter");
    h.settle("renamed in the sidebar", |cx| ws.read(cx).essays[0].title == "On time");
    assert_eq!(titles(&mut h), all("On time"));
    h.cx.update(|cx| assert!(!editor.read(cx).save_markdown().contains("On time"), "nothing went into the text"));
}

#[test]
fn the_menu_of_an_essay_in_the_sidebar() {
    let mut h = open(Screen::Essay { doc: None });
    essay_with_text(&mut h);
    let ws = h.ws.clone();
    h.settle("listed", |cx| !ws.read(cx).essays.is_empty());
    let right_click = |h: &mut H| {
        let at = gpui_kit::point(px(80.), px(180.));
        let mut vcx = gpui_kit::VisualTestContext::from_window(h.any(), &h.cx);
        vcx.simulate_mouse_down(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
        vcx.simulate_mouse_up(at, gpui_kit::MouseButton::Right, gpui_kit::Modifiers::default());
        h.render();
        h.render();
    };
    right_click(&mut h);
    h.press("down");
    h.press("enter");
    h.render();
    h.cx.update(|cx| assert!(ws.read(cx).name_box().is_some(), "Rename is first"));
    type_text(&mut h, "Named from the menu");
    h.press("enter");
    h.settle("renamed", |cx| ws.read(cx).essays[0].title == "Named from the menu");

    let n = listed(&mut h).len();
    right_click(&mut h);
    // Below "Rename" and "Move to…".
    h.press("down");
    h.press("down");
    h.press("down");
    h.press("enter");
    h.settle("deleted", |cx| ws.read(cx).essays.len() == n - 1);
}

#[test]
fn a_deleted_essay_comes_back_with_its_last_words() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let ws = h.ws.clone();
    h.settle("listed", |cx| !ws.read(cx).essays.is_empty());
    let n = listed(&mut h).len();
    let focus = h.cx.update(|cx| gpui_kit::Focusable::focus_handle(editor.read(cx), cx));
    h.with(&editor, |_, window, cx| window.focus(&focus, cx));
    type_text(&mut h, "LAST WORDS ");
    h.with(&essay, |e, window, cx| e.delete(window, cx));
    drop((essay, editor));
    h.settle("deleted", |cx| ws.read(cx).essays.len() == n - 1);
    h.cx.update(|cx| {
        assert!(ws.read(cx).tabs.is_empty(), "its tab closed");
        assert_eq!(ws.read(cx).last_deleted().as_deref(), Some("Untitled"));
    });

    h.with(&ws, |ws, window, cx| ws.undo_delete(window, cx));
    h.settle("back", |cx| ws.read(cx).essays.len() == n && !ws.read(cx).tabs.is_empty());
    let essay = h.active::<EssayScreen>();
    h.settle("open again", |cx| essay.read(cx).doc.is_some());
    h.cx.update(|cx| {
        assert_eq!(essay.read(cx).title(), "Untitled");
        assert!(essay.read(cx).editor.read(cx).save_markdown().contains("LAST WORDS"));
        assert!(ws.read(cx).last_deleted().is_none());
    });
}

#[test]
fn closing_a_tab_saves_the_last_words() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let ws = h.ws.clone();
    let doc = h.cx.update(|cx| essay.read(cx).doc.as_ref().unwrap().id);
    let focus = h.cx.update(|cx| gpui_kit::Focusable::focus_handle(editor.read(cx), cx));
    h.with(&editor, |_, window, cx| window.focus(&focus, cx));
    type_text(&mut h, "LAST WORDS ");
    drop((essay, editor));
    h.with(&ws, |ws, window, cx| ws.close_tab(0, window, cx));
    h.render();
    let path = path_of(&mut h, doc);
    wait_on_disk(&mut h, &path, "LAST WORDS");
}

#[test]
fn closing_the_window_saves_every_essay() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    let doc = h.cx.update(|cx| essay.read(cx).doc.as_ref().unwrap().id);
    let focus = h.cx.update(|cx| gpui_kit::Focusable::focus_handle(editor.read(cx), cx));
    h.with(&editor, |_, window, cx| window.focus(&focus, cx));
    type_text(&mut h, "LAST WORDS ");
    h.press("ctrl-n");
    h.cx.update(|cx| assert_eq!(cb_ui_screens::save_open_essays(cx).len(), 1, "also one behind another"));
    let path = path_of(&mut h, doc);
    wait_on_disk(&mut h, &path, "LAST WORDS");
}

#[test]
fn larger_text_does_not_hide_the_sidebar() {
    let mut h = open(Screen::Settings);
    let st = h.active::<SettingsScreen>();
    h.settle("settings loaded", |cx| st.read(cx).ui.is_some());
    h.with(&st, |s, window, cx| s.set_text_size(1.5, window, cx));
    h.settle("larger text", |cx| st.read(cx).ui.as_ref().is_some_and(|u| (u.ui_scale - 1.5).abs() < 1e-3));
    let ws = h.ws.clone();
    h.cx.update(|cx| assert!(ws.read(cx).sidebar_shown(), "a window of 1440 px has room"));

    // A narrow window hides it until it is asked for.
    h.cx.simulate_window_resize(h.any(), size(px(900.), px(700.)));
    h.render();
    h.cx.update(|cx| assert!(!ws.read(cx).sidebar_shown()));
    h.press("ctrl-\\");
    h.cx.update(|cx| assert!(ws.read(cx).sidebar_shown()));
    h.press("ctrl-\\");
    h.cx.update(|cx| assert!(!ws.read(cx).sidebar_shown()));
}

#[test]
fn theme_and_text_size_are_saved_and_applied() {
    use cb_types::settings::ThemeChoice;
    let mut h = open(Screen::Settings);
    let st = h.active::<SettingsScreen>();
    h.settle("settings loaded", |cx| st.read(cx).ui.is_some());
    h.with(&st, |s, window, cx| s.set_theme(ThemeChoice::Light, window, cx));
    h.settle("light look", |cx| st.read(cx).ui.as_ref().is_some_and(|u| u.theme == ThemeChoice::Light));
    h.with(&st, |s, window, cx| s.set_text_size(1.15, window, cx));
    h.settle("larger text", |cx| st.read(cx).ui.as_ref().is_some_and(|u| (u.ui_scale - 1.15).abs() < 1e-3));
    let saved = {
        let core = h.cx.update(|cx| cb_ui_kit::core(cx));
        futures_block(core.settings())
    };
    assert_eq!(saved.ui.theme, ThemeChoice::Light);
    assert_eq!(saved.ui.ui_scale, 1.15);
    for page in [Page::Appearance, Page::LocalAi, Page::About] {
        h.with(&st, |s, _, cx| {
            s.page = page;
            cx.notify();
        });
        h.render();
    }
}

/// Every control a screen reader can reach has a name, on every screen.
#[test]
fn every_control_has_a_name() {
    const CONTROLS: [&str; 12] = [
        "Button", "Tab", "Link", "RadioButton", "MenuItem", "ListItem", "TextInput", "MultilineTextInput",
        "SearchInput", "CheckBox", "Switch", "ComboBox",
    ];
    let screens = [
        Screen::Welcome,
        Screen::Essay { doc: None },
        Screen::Book,
        Screen::Dialogue { id: None },
        Screen::Settings,
        Screen::Capture,
    ];
    for screen in screens {
        let what = format!("{screen:?}");
        let mut h = open(screen.clone());
        let any = h.any();
        gpui_kit::VisualTestContext::from_window(any, &h.cx).simulate_accessibility_activation();
        match screen {
            Screen::Book => {
                let book = h.active::<BookScreen>();
                h.settle("notes listed", |cx| !book.read(cx).entries.is_empty());
                pick_first(&mut h, &book);
            }
            Screen::Essay { .. } => {
                let essay = h.active::<EssayScreen>();
                h.with(&essay, |e, _, cx| e.toggle_side(cx));
            }
            _ => {}
        }
        h.render();
        h.render();
        let tree = h.cx.update_window(any, |_, window, _| window.debug_a11y_tree_json()).unwrap().expect("a tree");
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        let nodes = tree["nodes"].as_object().expect("nodes");
        let mut controls = 0;
        for node in nodes.values() {
            let aria = &node["aria"];
            if !CONTROLS.contains(&aria["role"].as_str().unwrap_or_default()) {
                continue;
            }
            controls += 1;
            let name = aria["label"].as_str().unwrap_or_default();
            assert!(!name.trim().is_empty(), "{what}: a control without a name: {node:#}");
        }
        assert!(controls >= 5, "{what}: {controls} controls in the tree");
    }
}

/// A glyph that is missing from the bundled icons is drawn as an empty space, so check every one the code names.
#[test]
fn every_icon_used_is_bundled() {
    use gpui_kit::AssetSource as _;
    let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut names = std::collections::BTreeSet::new();
    for dir in ["cb-ui-kit/src", "cb-ui-richtext/src", "cb-ui-screens/src"] {
        for f in std::fs::read_dir(ui.join(dir)).unwrap() {
            let path = f.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for part in text.split("IconName::").skip(1) {
                let name: String = part.chars().take_while(char::is_ascii_alphanumeric).collect();
                if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    names.insert(name);
                }
            }
        }
    }
    assert!(names.len() > 20, "{names:?}");
    for name in names {
        let mut file = String::new();
        for (i, ch) in name.chars().enumerate() {
            if i > 0 && (ch.is_ascii_uppercase() || ch.is_ascii_digit()) {
                file.push('-');
            }
            file.push(ch.to_ascii_lowercase());
        }
        let found = cb_ui_screens::ScreenAssets.load(&format!("icons/{file}.svg"));
        assert!(matches!(found, Ok(Some(_))), "IconName::{name} (icons/{file}.svg) is not bundled");
    }
}
