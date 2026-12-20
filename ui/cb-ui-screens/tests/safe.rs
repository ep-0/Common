//! Backups in Settings, an essay handed over by a second copy of the app, and staying out of the way.

mod common;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use cb_ui_kit::Screen;
use cb_types::{Capture, EntryId, EntryOrigin, StageState};
use cb_ui_screens::anywhere::{CaptureWindow, WINDOW_SIZE};
use cb_ui_screens::settings::Page;
use cb_ui_screens::{BookScreen, SettingsScreen};
use cb_ui_screens::backups::{BackupsPage, set_restart};
use common::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, px, size};

fn backups(h: &mut H) -> Entity<BackupsPage> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.show_backups(window, cx));
    h.render();
    let settings = h.active::<SettingsScreen>();
    let page = h.cx.update(|cx| settings.read(cx).backups.clone());
    h.settle("the backups", |cx| page.read(cx).shown.is_some());
    page
}

/// Tab until the keyboard is on the control with this name, then press Enter.
fn press_control(h: &mut H, name: &str) {
    for _ in 0..80 {
        h.press("tab");
        if focused_name(h).as_deref() == Some(name) {
            h.press("enter");
            return;
        }
    }
    panic!("Tab does not reach {name}; there are {:?}", control_names(h));
}

fn focused_name(h: &mut H) -> Option<String> {
    let any = h.any();
    gpui_kit::VisualTestContext::from_window(any, &h.cx).simulate_accessibility_activation();
    h.render();
    h.render();
    let tree = h.cx.update_window(any, |_, window, _| window.debug_a11y_tree_json()).unwrap().expect("a tree");
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    tree["nodes"][tree["gpui_focus"].as_str()?]["aria"]["label"].as_str().map(str::to_owned)
}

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
        enrich: true,
        context: None,
    }
}

#[test]
fn a_backup_is_made_and_listed() {
    let mut h = open(Screen::Settings);
    let page = backups(&mut h);
    let before = h.cx.update(|cx| page.read(cx).shown.as_ref().unwrap().list.len());
    press_control(&mut h, "Back up now");
    h.settle("a new backup", |cx| page.read(cx).shown.as_ref().unwrap().list.len() == before + 1);
}

#[test]
fn going_back_asks_once_and_can_be_taken_back() {
    let mut h = open(Screen::Settings);
    let page = backups(&mut h);
    press_control(&mut h, "Restore");
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "Restore this backup?"), "{names:?}");
    assert!(!names.iter().any(|n| n == "Restart and restore"), "nothing here can restart the program");
    assert_eq!(futures_block(h.core.backups()).pending, None, "only asked so far");
    press_control(&mut h, "Cancel");
    assert_eq!(futures_block(h.core.backups()).pending, None);

    let restarted = Rc::new(Cell::new(0));
    let count = Rc::clone(&restarted);
    let core = h.core.clone();
    h.cx.update(|cx| {
        set_restart(cx, move |_, _| {
            // By then the request is written down, or the next start would not know of it.
            assert!(futures_block(core.backups()).pending.is_some());
            count.set(count.get() + 1);
        });
    });
    press_control(&mut h, "Restore");
    press_control(&mut h, "Restart and restore");
    h.settle("a restart", |_| restarted.get() == 1);
    h.settle("the request", |cx| page.read(cx).shown.as_ref().unwrap().pending.is_some());
    press_control(&mut h, "Don't restore");
    h.settle("no request", |cx| page.read(cx).shown.as_ref().unwrap().pending.is_none());
    assert_eq!(restarted.get(), 1);
}

#[test]
fn notes_of_an_older_copy_are_added_once() {
    let mut h = open(Screen::Settings);
    let page = backups(&mut h);
    for (folder, said) in [
        (r"D:\Old\CommonBook", "Added 12 notes and 1 dialogue."),
        (r"D:\Old\CommonBook", "You already have everything in that copy."),
        (r"D:\Pictures", "No other notes in that folder: Choose the folder named CommonBook or Common that holds the older notes."),
    ] {
        h.with(&page, |p, _, cx| p.bring_in(PathBuf::from(folder), cx));
        h.settle("an answer", |cx| page.read(cx).bring_in_says.is_some());
        assert_eq!(h.cx.update(|cx| page.read(cx).bring_in_says.clone().unwrap()), said);
    }
    assert!(control_names(&mut h).iter().any(|n| n == "Bring in notes from an older copy…"));
}

#[test]
fn a_file_given_to_the_app_opens_once() {
    let mut h = open(Screen::Book);
    let path = futures_block(h.core.new_doc(None, "On attention".into())).meta.path;
    for _ in 0..2 {
        let (ws, path, any) = (h.ws.clone(), path.clone(), h.any());
        h.cx.update_window(any, |_, window, cx| cb_ui_screens::open_file(&ws, path, window, cx)).unwrap();
        let ws = h.ws.clone();
        h.settle("the essay", |cx| matches!(ws.read(cx).active_screen(), Some(Screen::Essay { doc: Some(_) })));
        let ws = h.ws.clone();
        h.with(&ws, |ws, window, cx| ws.open(Screen::Book, window, cx));
    }
    assert_eq!(tab_count(&mut h), 2, "the notes and one essay");
    let (ws, any) = (h.ws.clone(), h.any());
    let gone = PathBuf::from(r"C:\nowhere\gone.md");
    h.cx.update_window(any, |_, window, cx| cb_ui_screens::open_file(&ws, gone, window, cx)).unwrap();
    let ws = h.ws.clone();
    h.settle("what went wrong", |cx| ws.read(cx).told().is_some());
    assert_eq!(tab_count(&mut h), 2);
}

#[test]
fn a_note_that_waits_for_the_pc_says_so() {
    let mut h = open_with(Screen::Book, |script| script.on_battery = true);
    let book = h.active::<BookScreen>();
    let note = futures_block(h.core.capture(note("I think walking helps me think."))).id;
    h.settle("the note in the list", |cx| book.read(cx).entries.iter().any(|e| e.id == note));
    h.with(&book, |b, _, cx| b.select(note, cx));
    h.settle("the note", |cx| book.read(cx).detail.is_some());
    let says = "Will be reworded when the PC is plugged in.";
    assert!(control_names(&mut h).iter().any(|n| n == says), "{:?}", control_names(&mut h));

    // Turned off in Settings, it goes on.
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.show_local_ai(window, cx));
    h.render();
    let settings = h.active::<SettingsScreen>();
    let pause = h.cx.update(|cx| settings.read(cx).pause.clone());
    h.settle("the setting", |cx| pause.read(cx).on == Some(true));
    press_control(&mut h, "Pause when the PC is busy");
    let saved = futures_block(h.core.settings());
    assert!(!saved.enrichment.pause_when_busy);
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Book, window, cx));
    h.settle("the note to go on", |cx| !book.read(cx).detail.as_ref().unwrap().stages.iter().any(|s| matches!(s.state, StageState::Waiting(_))));
    assert!(!control_names(&mut h).iter().any(|n| n == says));
}

/// The box in a window of its own, as the shortcut opens it. The window here is the page's; only who closes it matters.
fn own_window(h: &mut H, closed: &Rc<Cell<u32>>) -> Entity<CaptureWindow> {
    let (any, closed) = (h.any(), Rc::clone(closed));
    h.cx.update_window(any, |_, window, cx| {
        cx.new(|cx| CaptureWindow::new(Rc::new(move |_, _| closed.set(closed.get() + 1)), window, cx))
    })
    .unwrap()
}

#[test]
fn what_is_typed_goes_along_between_the_page_and_the_window() {
    let mut h = open(Screen::Book);
    h.press("ctrl-j");
    type_text(&mut h, "Time is");
    let closed = Rc::new(Cell::new(0));
    let window = own_window(&mut h, &closed);
    h.render();
    assert!(!h.has_overlay(), "one box at a time");
    let overlay = h.cx.update(|cx| window.read(cx).overlay.clone());
    h.with(&overlay, |o, window, cx| {
        assert_eq!(o.text(cx), "Time is");
        o.set_text("Time is a river", window, cx);
    });
    assert!(h.cx.update(|cx| cb_ui_screens::save_open_note(cx)).is_some(), "written when the app closes");
    h.press("ctrl-j");
    h.render();
    assert_eq!(captured(&mut h), "Time is a river");
    assert_eq!(closed.get(), 1);
    drop((window, overlay));
    h.render();
    h.press("escape");
    assert_eq!(futures_block(h.core.load_draft()).expect("kept").text, "Time is a river");
}

/// The window over another program is as high as its text needs, never higher than the screen, and gets lower again.
#[test]
fn the_window_for_a_thought_grows_with_it() {
    let mut h = open(Screen::Book);
    let usual = size(px(WINDOW_SIZE.0), px(WINDOW_SIZE.1));
    let win = h.cx.open_window(usual, |window, cx| CaptureWindow::new(Rc::new(|_, _| ()), window, cx));
    let overlay = win.update(&mut h.cx, |w, _, _| w.overlay.clone()).unwrap();
    let mut height_for = |lines: usize| {
        let text = vec!["A line."; lines].join("\n");
        win.update(&mut h.cx, |_, window, cx| overlay.update(cx, |o, cx| o.set_text(&text, window, cx))).unwrap();
        for _ in 0..3 {
            h.cx.run_until_parked();
            h.cx.update_window(win.into(), |_, window, cx| window.render_frame(cx)).unwrap();
        }
        win.update(&mut h.cx, |_, window, cx| {
            let below = window.display(cx).expect("a screen").visible_bounds().bottom() - window.bounds().bottom();
            (window.bounds().size.height, below)
        })
        .unwrap()
    };
    assert_eq!(height_for(3).0, usual.height);
    let (twelve, twenty) = (height_for(12).0, height_for(20).0);
    assert!(twelve > usual.height, "{twelve:?}");
    assert_eq!(twenty - twelve, px(8. * 20.), "a line more, a line higher");
    let (_, below) = height_for(300);
    assert!(below >= px(0.), "it ends on the screen: {below:?}");
    assert_eq!(height_for(1).0, usual.height);
}

#[test]
fn the_shortcut_is_changed_and_turned_off_in_settings() {
    let mut h = open(Screen::Settings);
    let settings = h.active::<SettingsScreen>();
    h.with(&settings, |s, _, cx| {
        s.page = Page::Writing;
        cx.notify();
    });
    let picker = h.cx.update(|cx| settings.read(cx).shortcut.clone());
    h.settle("the shortcut", |cx| picker.read(cx).now == Some(Some("ctrl-alt-j".into())));
    press_control(&mut h, "Change the shortcut, now Ctrl+Alt+J");
    // Copying has to go on working everywhere.
    h.press("ctrl-c");
    h.press("ctrl-shift-k");
    h.settle("a new shortcut", |cx| picker.read(cx).now == Some(Some("ctrl-shift-k".into())));
    press_control(&mut h, "Change the shortcut, now Ctrl+Shift+K");
    h.press("escape");
    h.press("ctrl-alt-l");
    press_control(&mut h, "Write down a thought from any program");
    h.settle("off", |cx| picker.read(cx).now == Some(None));
    assert_eq!(futures_block(h.core.settings()).capture.global_hotkey, None);
}

fn say(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n == name)
}

/// New notes one at a time: every action goes on to the next note, and the last one can be taken back.
#[test]
fn new_notes_are_gone_through_one_at_a_time() {
    let mut h = open(Screen::Book);
    let ids: Vec<EntryId> = ["Time is a river.", "Walking helps.", "Attention is rare."]
        .map(|text| futures_block(h.core.capture(note(text))).id)
        .into();
    let book = h.active::<BookScreen>();
    h.with(&book, |b, window, cx| b.start_review(window, cx));
    let review = h.cx.update(|cx| book.read(cx).review.clone()).expect("the page");
    h.settle("the new notes", |cx| review.read(cx).notes.as_ref().is_some_and(|n| ids.iter().all(|id| n.contains(id))));
    // Only these three.
    h.with(&review, |r, _, cx| {
        r.notes = Some(ids.clone());
        cx.notify();
    });
    let showing = |h: &mut H, at: usize| {
        let (review, id) = (review.clone(), ids[at]);
        h.settle("the next note", move |cx| review.read(cx).detail.as_ref().is_some_and(|d| d.summary.id == id));
    };
    h.with(&review, |r, _, cx| r.back(cx));
    h.with(&review, |r, window, cx| r.keep(window, cx));
    showing(&mut h, 1);
    assert!(!futures_block(h.core.entry_detail(ids[0])).unwrap().summary.in_inbox);
    h.press("a");
    showing(&mut h, 2);
    assert!(futures_block(h.core.entry_detail(ids[1])).unwrap().summary.archived);
    h.press("ctrl-z");
    showing(&mut h, 1);
    let back = futures_block(h.core.entry_detail(ids[1])).unwrap().summary;
    assert!(back.in_inbox && !back.archived, "{back:?}");
    h.press("backspace");
    showing(&mut h, 0);

    // While a note is changed the letters are letters, and leaving the page keeps the change.
    h.press("e");
    h.render();
    let input = h.cx.update(|cx| review.read(cx).editing().cloned()).expect("a text box");
    h.with(&input, |i, window, cx| i.set_value("Time is a lake.", window, cx));
    h.press("escape");
    assert!(h.cx.update(|cx| review.read(cx).editing().is_some()), "Esc drops nothing that was typed");
    assert!(h.cx.update(|cx| cb_ui_screens::save_open_edit(cx)).is_some(), "written when the app closes");
    drop((input, review.clone()));
    h.with(&book, |b, _, cx| {
        b.review = None;
        cx.notify();
    });
    drop(review);
    h.render();
    h.render();
    let core = h.core.clone();
    h.settle("the change", move |_| {
        let d = futures_block(core.entry_detail(ids[0])).unwrap();
        d.originals.iter().any(|o| o.text == "Time is a lake.") && d.originals.iter().any(|o| o.text == "Time is a river.")
    });
}

#[test]
fn the_reading_panel_says_that_offline_mode_is_on() {
    let mut h = open(Screen::Book);
    futures_block(h.core.update_settings(cb_types::SettingsEdit::set("/network/offline", true.into())));
    let book = h.active::<BookScreen>();
    let id = futures_block(h.core.capture(note("Attention is the rarest and purest form of generosity."))).id;
    h.settle("the note in the list", |cx| book.read(cx).entries.iter().any(|e| e.id == id));
    h.with(&book, |b, _, cx| b.select(id, cx));
    h.settle("the note", |cx| book.read(cx).detail.is_some());
    h.settle("offline", |cx| cb_ui_screens::online::is_offline(cx));
    h.render();
    assert!(!say(&mut h, "Look again"), "nothing can be looked for");
    press_control(&mut h, "Turn off Offline mode");
    h.settle("online", |cx| !cb_ui_screens::online::is_offline(cx));
    assert!(!futures_block(h.core.settings()).network.offline);
}

/// No model: notes wait as they were written, and Local AI gets one.
#[test]
fn without_a_model_notes_are_kept_and_one_can_be_downloaded() {
    let mut h = open_with(Screen::Settings, |script| script.no_models = true);
    let id = futures_block(h.core.capture(note("I think walking helps me think."))).id;
    let d = futures_block(h.core.entry_detail(id)).unwrap();
    assert_eq!(d.summary.display_text, "I think walking helps me think.");
    let waits = |d: &cb_types::EntryDetail| d.stages.iter().any(|s| matches!(s.state, StageState::Waiting(_)));
    assert!(waits(&d));
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.show_local_ai(window, cx));
    let settings = h.active::<SettingsScreen>();
    h.settle("the state", |cx| settings.read(cx).status.as_ref().is_some_and(|s| s.missing_model.is_some()));
    press_control(&mut h, "Download");
    h.settle("the model", |cx| settings.read(cx).status.as_ref().is_some_and(|s| s.missing_model.is_none()));
    let core = h.core.clone();
    h.settle("the note to go on", move |_| !waits(&futures_block(core.entry_detail(id)).unwrap()));
}
