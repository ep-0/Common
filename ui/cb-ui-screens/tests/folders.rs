//! Folders of essays in the sidebar: made, named, moved, deleted and brought back, with the mouse and without.

mod common;

use std::path::{Path, PathBuf};

use cb_types::{DocId, LibraryNodeView};
use cb_ui_kit::{Screen, ScreenView};
use cb_ui_screens::EssayScreen;
use common::*;
use gpui_kit::{AppContext as _, Modifiers, MouseButton, point, px};

/// "Time" with "On time" in it, and "On boredom" in no folder. Gives the folder for essays.
fn with_time(h: &mut H) -> PathBuf {
    let root = futures_block(h.core.shelf()).root;
    let time = futures_block(h.core.create_folder(root.clone(), "Time".into()));
    futures_block(h.core.new_doc(Some(time), "On time".into()));
    futures_block(h.core.new_doc(None, "On boredom".into()));
    let ws = h.ws.clone();
    h.with(&ws, |ws, _, cx| ws.refresh_lists(cx));
    until(h, &["> Time", "On boredom"]);
    root
}

fn rows(h: &mut H) -> Vec<String> {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).rows_as_text())
}

/// Waits until the sidebar lists these, top to bottom.
fn until(h: &mut H, wanted: &[&str]) {
    let ws = h.ws.clone();
    let mut last = Vec::new();
    for _ in 0..300 {
        h.cx.run_until_parked();
        last = h.cx.update(|cx| ws.read(cx).rows_as_text());
        if last == wanted {
            return h.render();
        }
        h.cx.executor().advance_clock(std::time::Duration::from_millis(100));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the sidebar lists {last:?}, not {wanted:?}");
}

fn unfold(h: &mut H, folder: &Path) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, _, cx| ws.unfold(folder, true, cx));
    h.render();
}

fn told(h: &mut H) -> String {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).told().map(ToString::to_string).unwrap_or_default())
}

fn doc(h: &mut H, title: &str) -> (DocId, PathBuf) {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).essays.iter().find(|e| e.title == title).map(|e| (e.id, e.path.clone()))).expect("listed")
}

/// The middle of the row `ix` below "Essays"; -1 is "Essays" itself.
fn at(ix: i32) -> gpui_kit::Point<gpui_kit::Pixels> {
    point(px(90.), px(180. + 30. * ix as f32))
}

fn drag(h: &mut H, from: i32, to: i32) {
    let mut vcx = gpui_kit::VisualTestContext::from_window(h.any(), &h.cx);
    let none = Modifiers::default();
    vcx.simulate_mouse_down(at(from), MouseButton::Left, none);
    vcx.simulate_mouse_move(at(from) + point(px(0.), px(4.)), MouseButton::Left, none);
    vcx.simulate_mouse_move(at(to), MouseButton::Left, none);
    vcx.simulate_mouse_up(at(to), MouseButton::Left, none);
    h.render();
}

/// Opens the menu of the row the keyboard is on, and chooses the item that stands at `ix`.
fn choose(h: &mut H, ix: usize) {
    h.press("shift-f10");
    h.render();
    for _ in 0..ix {
        h.press("down");
    }
    h.press("enter");
    h.render();
}

#[test]
fn without_a_folder_there_is_only_the_list() {
    let mut h = open(Screen::Book);
    futures_block(h.core.new_doc(None, "On time".into()));
    futures_block(h.core.new_doc(None, "On boredom".into()));
    let ws = h.ws.clone();
    h.with(&ws, |ws, _, cx| ws.refresh_lists(cx));
    until(&mut h, &["On boredom", "On time"]);
    // The one at the top is where it always was, and opens with a click.
    click(&mut h, 90., 180.);
    let essay = h.active::<EssayScreen>();
    h.settle("open", |cx| essay.read(cx).doc.is_some());
    h.cx.update(|cx| assert_eq!(essay.read(cx).title(), "On boredom"));
}

#[test]
fn folders_are_made_and_named_without_a_mouse() {
    let mut h = open(Screen::Book);
    let root = futures_block(h.core.shelf()).root;
    let ws = h.ws.clone();
    h.settle("read", |cx| ws.read(cx).folders().is_empty());

    // The plus of "Essays", and "New folder" in its menu. Escape leaves nothing behind.
    let new_folder = |h: &mut H, name: &str| {
        press_named(h, "New essay or folder");
        h.render();
        h.press("down");
        h.press("down");
        h.press("enter");
        h.render();
        h.render();
        type_text(h, name);
    };
    new_folder(&mut h, "Tim");
    assert_eq!(rows(&mut h), ["[name]"]);
    h.press("escape");
    assert!(rows(&mut h).is_empty());
    new_folder(&mut h, "Time");
    h.press("enter");
    until(&mut h, &["> Time"]);

    // The keyboard is on it: one inside, from its menu, and back out of it with the arrow keys.
    choose(&mut h, 2);
    until(&mut h, &["v Time", "  [name]"]);
    type_text(&mut h, "Kant");
    h.press("enter");
    until(&mut h, &["v Time", "  > Kant"]);
    h.press("left");
    h.press("left");
    until(&mut h, &["> Time"]);
    h.press("right");
    h.press("right");
    until(&mut h, &["v Time", "  > Kant"]);

    // F2, and a name Windows does not allow: it says why, and what was typed is still there.
    h.press("f2");
    type_text(&mut h, "Kant: early");
    h.press("enter");
    assert!(told(&mut h).contains("can't contain"), "{}", told(&mut h));
    let typed = h.cx.update(|cx| ws.read(cx).name_box().map(|b| b.read(cx).input().read(cx).value().to_string()));
    assert_eq!(typed.as_deref(), Some("Kant: early"));
    type_text(&mut h, "Early Kant");
    h.press("enter");
    until(&mut h, &["v Time", "  > Early Kant"]);

    // A name that is taken, whatever its case.
    new_folder(&mut h, "time");
    h.press("enter");
    h.settle("refused", |cx| ws.read(cx).told().is_some_and(|t| t.contains("already a folder called")));
    h.render();
    assert_eq!(rows(&mut h), ["[name]", "v Time", "  > Early Kant"], "the box is back");
    h.press("escape");
    until(&mut h, &["v Time", "  > Early Kant"]);

    // Delete, on the one inside. The keyboard goes to the row that is there.
    press_named(&mut h, "Time");
    h.press("enter");
    h.press("down");
    h.press("delete");
    until(&mut h, &["v Time", "  No essays yet"]);
    h.press("f2");
    type_text(&mut h, "Metaphysics");
    h.press("enter");
    until(&mut h, &["v Metaphysics", "  No essays yet"]);
    // It was deleted from "Time", and comes back into "Metaphysics".
    h.with(&ws, |ws, window, cx| ws.undo_delete(window, cx));
    until(&mut h, &["v Metaphysics", "  > Early Kant"]);
    let kant = root.join("Metaphysics").join("Early Kant");
    assert!(futures_block(h.core.shelf()).folders.iter().any(|f| f.path == kant));
}

#[test]
fn what_is_unfolded_is_remembered() {
    let mut h = open(Screen::Book);
    let root = with_time(&mut h);
    futures_block(h.core.create_folder(root.join("Time"), "Kant".into()));
    click(&mut h, 90., 180.);
    until(&mut h, &["v Time", "  > Kant", "  On time", "On boredom"]);
    let ws = h.ws.clone();
    // It goes by another name from now on, and is still unfolded.
    h.with(&ws, |ws, window, cx| ws.rename_folder_in_sidebar(&root.join("Time"), window, cx));
    h.render();
    type_text(&mut h, "About time");
    h.press("enter");
    until(&mut h, &["v About time", "  > Kant", "  On time", "On boredom"]);
    if let Some(written) = h.with(&ws, |ws, _, cx| ws.remember_now(cx)) {
        futures_block(written);
    }
    assert_eq!(futures_block(h.core.session()).folders_open, [PathBuf::from("About time")]);
    let mut again = open_on(h.core.clone(), None);
    until(&mut again, &["v About time", "  > Kant", "  On time", "On boredom"]);
}

#[test]
fn an_essay_is_dragged_into_a_folder_and_out_again() {
    let mut h = open(Screen::Book);
    let root = with_time(&mut h);
    let ws = h.ws.clone();
    unfold(&mut h, &root.join("Time"));
    let (boredom, _) = doc(&mut h, "On boredom");

    drag(&mut h, 2, 0);
    until(&mut h, &["v Time", "  On boredom", "  On time"]);
    assert_eq!(path_of(&mut h, boredom).parent(), Some(root.join("Time").as_path()));
    h.cx.update(|cx| assert_eq!(ws.read(cx).tabs.len(), 1, "it did not open"));
    press_named(&mut h, "Undo: move On boredom back");
    until(&mut h, &["v Time", "  On time", "On boredom"]);

    // Onto "Essays": out of the folder. Onto the folder it is in: nothing.
    drag(&mut h, 1, -1);
    until(&mut h, &["v Time", "  No essays yet", "On boredom", "On time"]);
    assert!(control_names(&mut h).iter().any(|n| n == "On time moved out of “Time”"));
    h.with(&ws, |ws, _, cx| ws.undo_move(cx));
    until(&mut h, &["v Time", "  On time", "On boredom"]);
    drag(&mut h, 1, 0);
    h.render();
    assert!(!control_names(&mut h).iter().any(|n| n.starts_with("Undo")));
}

/// The menu window only says where to: this is what it calls.
#[test]
fn a_folder_is_moved_with_all_that_is_in_it_and_back() {
    let mut h = open(Screen::Book);
    let root = with_time(&mut h);
    let ws = h.ws.clone();
    let book = futures_block(h.core.create_folder(root.clone(), "Book".into()));
    let (time, _) = (root.join("Time"), unfold(&mut h, &root.join("Time")));
    until(&mut h, &["> Book", "v Time", "  On time", "On boredom"]);
    let (on_time, was) = doc(&mut h, "On time");
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(on_time) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("open", |cx| essay.read(cx).doc.is_some());

    h.with(&ws, |ws, window, cx| ws.move_into(time.clone(), book.clone(), window, cx));
    until(&mut h, &["> Book", "On boredom"]);
    unfold(&mut h, &book);
    until(&mut h, &["v Book", "  v Time", "    On time", "On boredom"]);
    let now = h.cx.update(|cx| essay.read(cx).doc.clone().unwrap().path);
    assert_eq!(now, book.join("Time").join(was.file_name().unwrap()), "the open page knows");
    h.with(&ws, |ws, _, cx| ws.undo_move(cx));
    until(&mut h, &["v Book", "  No essays yet", "v Time", "  On time", "On boredom"]);
    assert_eq!(doc(&mut h, "On time"), (on_time, was));

    // There is one of that name already: both stay as they are.
    futures_block(h.core.create_folder(book.clone(), "Time".into()));
    h.with(&ws, |ws, window, cx| ws.move_into(time, book, window, cx));
    h.settle("refused", |cx| ws.read(cx).told().is_some());
    assert!(told(&mut h).contains("“Book” already has a folder called “Time”"), "{}", told(&mut h));
    until(&mut h, &["v Book", "  > Time", "v Time", "  On time", "On boredom"]);
}

#[test]
fn a_deleted_folder_comes_back_with_the_last_words_of_its_essays() {
    let mut h = open(Screen::Book);
    let root = with_time(&mut h);
    let ws = h.ws.clone();
    unfold(&mut h, &root.join("Time"));
    let (on_time, _) = doc(&mut h, "On time");
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(on_time) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("open", |cx| essay.read(cx).doc.is_some());
    h.with(&essay, |e, window, cx| e.editor.clone().update(cx, |v, cx| v.insert_at_caret("LAST WORDS", window, cx)));
    h.cx.update(|cx| assert!(!essay.read(cx).is_saved()));
    drop(essay);

    h.with(&ws, |ws, window, cx| ws.delete_folder(root.join("Time"), window, cx));
    until(&mut h, &["On boredom"]);
    h.settle("its tab closed", |cx| ws.read(cx).tabs.len() == 1);
    assert!(!h.has_overlay(), "there is nothing to ask: it holds essays only");
    assert!(control_names(&mut h).iter().any(|n| n == "“Time” and what is in it moved to trash"));

    press_named(&mut h, "Undo: bring “Time” and what is in it back");
    until(&mut h, &["v Time", "  On time", "On boredom"]);
    h.settle("open again", |cx| ws.read(cx).active_screen() == Some(&Screen::Essay { doc: Some(on_time) }));
    let essay = h.active::<EssayScreen>();
    h.settle("read", |cx| essay.read(cx).doc.is_some());
    h.cx.update(|cx| assert!(essay.read(cx).editor.read(cx).save_markdown().contains("LAST WORDS")));
    let path = path_of(&mut h, on_time);
    assert_eq!(path.parent(), Some(root.join("Time").as_path()));
    assert!(on_disk(&mut h, &path).contains("LAST WORDS"));
}

#[test]
fn a_folder_with_other_files_is_deleted_after_a_question() {
    let mut h = open_with(Screen::Book, |script| {
        let root = cb_api::fake::sample_script().library[0].path.parent().unwrap().to_path_buf();
        let node = |path: PathBuf, children: Vec<LibraryNodeView>, is_dir| LibraryNodeView {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            is_dir,
            words: None,
            cloud_only: false,
            children,
        };
        let time = root.join("Time");
        let files = ["On time.md", "clock.png"].map(|f| node(time.join(f), vec![], false));
        script.library = vec![node(time, files.to_vec(), true)];
    });
    let ws = h.ws.clone();
    until(&mut h, &["> Time"]);
    press_named(&mut h, "Time");
    h.press("left");
    h.press("delete");
    h.settle("asked", |cx| ws.read(cx).has_overlay());
    let says = "Delete “Time”? Besides 1 essay it holds 1 other file. All of it goes to the trash and can be brought back.";
    assert!(control_names(&mut h).iter().any(|n| n == says));
    // The keyboard is on Cancel.
    h.press("enter");
    h.settle("left alone", |cx| !ws.read(cx).has_overlay());
    assert_eq!(rows(&mut h), ["> Time"]);

    h.press("delete");
    h.settle("asked again", |cx| ws.read(cx).has_overlay());
    press_named(&mut h, "Delete");
    until(&mut h, &[]);
    h.with(&ws, |ws, window, cx| ws.undo_delete(window, cx));
    until(&mut h, &["> Time"]);
}

#[test]
fn a_new_essay_is_begun_beside_the_one_in_front() {
    let mut h = open(Screen::Book);
    let root = with_time(&mut h);
    let ws = h.ws.clone();
    let (on_time, _) = doc(&mut h, "On time");
    // What each new page was told, in place of the pages.
    let begun = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let told = begun.clone();
    h.cx.update(|cx| {
        cb_ui_kit::set_screen_factory(cx, move |screen, _, cx| {
            if *screen == (Screen::Essay { doc: None }) {
                told.borrow_mut().push(cb_ui_kit::new_in::take(cx));
            }
            ScreenView { view: cx.new(|_| gpui_kit::Empty).into(), focus: None }
        });
    });
    h.press("ctrl-n");
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(on_time) }, window, cx));
    h.press("ctrl-n");
    // Beside one that has no file yet, also after its folder got another name.
    let renamed = futures_block(h.core.rename_path(root.join("Time"), "About time".into()));
    until(&mut h, &["> About time", "On boredom"]);
    h.press("ctrl-n");
    h.with(&ws, |ws, window, cx| {
        ws.activate(0, window, cx);
        ws.open(Screen::Essay { doc: None }, window, cx);
        ws.new_essay_in(Some(root.join("About time")), window, cx);
    });
    assert_eq!(*begun.borrow(), [None, Some(root.join("Time")), Some(renamed.clone()), None, Some(renamed)]);
    until(&mut h, &["v About time", "  On time", "On boredom"]);
}

#[test]
fn a_long_folder_shows_ten_and_then_all() {
    let mut h = open(Screen::Book);
    let root = with_time(&mut h);
    for n in 1..=11 {
        futures_block(h.core.new_doc(Some(root.join("Time")), format!("Chapter {n}")));
    }
    unfold(&mut h, &root.join("Time"));
    let ws = h.ws.clone();
    h.with(&ws, |ws, _, cx| ws.refresh_lists(cx));
    h.settle("listed", |cx| ws.read(cx).essays.len() == 13);
    let all = rows(&mut h);
    assert_eq!((all.len(), all[1].as_str(), all[11].as_str()), (13, "  Chapter 11", "  Show all"));
    press_named(&mut h, "Show all");
    let all = rows(&mut h);
    assert_eq!((all.len(), all[12].as_str(), all[13].as_str()), (15, "  On time", "  Show fewer"));
}
