//! Essay folders around the page: "Move to…", the folder before the title, and what the trash says of a folder.

mod common;

use std::path::{Path, PathBuf};

use cb_types::ExportFormat;
use cb_ui_kit::move_to::MoveTo;
use cb_ui_kit::Screen;
use cb_ui_screens::{EssayScreen, TrashScreen};
use common::*;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity};

fn push(h: &mut H, id: &'static str) {
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.click(id, cx)).unwrap();
    h.render();
}

fn root(h: &H) -> PathBuf {
    futures_block(h.core.essays_folder()).now
}

fn folder(h: &H, name: &str) -> PathBuf {
    futures_block(h.core.create_folder(root(h), name.into()))
}

fn top_folders(h: &H) -> Vec<String> {
    let shelf = futures_block(h.core.shelf());
    shelf.folders.into_iter().filter(|f| f.parent.is_none()).map(|f| f.name).collect()
}

/// The window "Move to…", with its folders read.
fn choosing(h: &mut H) -> Entity<MoveTo> {
    let ws = h.ws.clone();
    h.settle("the window", |cx| ws.read(cx).has_overlay());
    let view = h.cx.update(|cx| ws.read(cx).overlay_view().expect("a dialog").clone());
    let view = view.downcast::<MoveTo>().ok().expect("the folders");
    h.settle("the folders", |cx| !view.read(cx).labels(cx).is_empty());
    view
}

/// "Time|Metaphysics": the rows with what stands on their right.
fn rows(h: &mut H, view: &Entity<MoveTo>) -> Vec<String> {
    h.cx.update(|cx| view.read(cx).labels(cx).iter().map(|(l, d)| format!("{l}|{d}")).collect())
}

/// Opens it from the essay's menu with the keyboard.
fn from_the_menu(h: &mut H) -> Entity<MoveTo> {
    push(h, "essay-more");
    h.render();
    h.press("down");
    h.press("down");
    h.press("enter");
    choosing(h)
}

fn begin_in(h: &mut H, dir: &Path) -> Entity<EssayScreen> {
    let (ws, dir) = (h.ws.clone(), dir.to_path_buf());
    h.with(&ws, |ws, window, cx| ws.new_essay_in(Some(dir), window, cx));
    h.active::<EssayScreen>()
}

#[test]
fn folders_are_found_and_made_with_the_keyboard() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    let time = folder(&h, "Time");
    futures_block(h.core.create_folder(time, "Aevum".into()));

    let view = from_the_menu(&mut h);
    let all = rows(&mut h, &view);
    assert_eq!(all.first().map(String::as_str), Some("Essays|It is here"));
    assert!(all.iter().any(|r| r == "Aevum|Time"), "{all:?}");
    assert_eq!(all.last().map(String::as_str), Some("New folder…|"));
    assert!(control_names(&mut h).iter().any(|n| n == "Move “Untitled” to"));

    // It is typed into without a click. A folder is found by those it is in as well.
    type_text(&mut h, "time");
    assert_eq!(rows(&mut h, &view), ["Time|", "Aevum|Time", "New folder “time”|"]);

    // The name is taken: it says so and stays, with what was typed.
    h.press("up");
    h.press("enter");
    h.settle("refused", |cx| view.read(cx).problem().is_some());
    let said = h.cx.update(|cx| view.read(cx).problem().unwrap().to_string());
    assert!(said.contains("already a folder") && h.has_overlay(), "{said}");
    h.cx.update(|cx| assert_eq!(view.read(cx).typed(cx), "time"));

    type_text(&mut h, "?");
    h.cx.update(|cx| assert!(view.read(cx).problem().is_none(), "it was about another name"));
    h.press("enter");
    let said = h.cx.update(|cx| view.read(cx).problem().map(ToString::to_string));
    assert!(said.is_some_and(|s| s.contains("can't contain")) && h.has_overlay());

    h.press("escape");
    assert!(!h.has_overlay());
    let at = h.cx.update(|cx| essay.read(cx).doc.as_ref().unwrap().path.clone());
    assert_eq!(at.parent(), Some(root(&h).as_path()), "nothing was moved");
}

#[test]
fn the_last_row_makes_a_folder() {
    let mut h = open(Screen::Essay { doc: None });
    essay_with_text(&mut h);
    let view = from_the_menu(&mut h);
    // Without a name the search box turns into the box for it.
    h.press("up");
    h.press("enter");
    assert!(rows(&mut h, &view).is_empty() && h.has_overlay());
    type_text(&mut h, "Kant");
    assert_eq!(rows(&mut h, &view), ["New folder “Kant”|"]);
    h.press("enter");
    let ws = h.ws.clone();
    h.settle("made", |cx| !ws.read(cx).has_overlay());
    assert!(top_folders(&h).iter().any(|n| n == "Kant"));
}

/// The whole way, from the menu to the folder before the title.
#[test]
fn an_essay_goes_into_the_folder_chosen() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    let time = folder(&h, "Time");
    from_the_menu(&mut h);
    // Its file gets another name in the meantime, as it does from the first line.
    let at = h.cx.update(|cx| essay.read(cx).doc.as_ref().unwrap().path.clone());
    futures_block(h.core.rename_path(at, "On time".into()));
    h.settle("the name", |cx| essay.read(cx).title() == "On time");
    for _ in 0..50 {
        if control_names(&mut h).iter().any(|n| n == "Move “On time” to") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(control_names(&mut h).iter().any(|n| n == "Move “On time” to"));
    type_text(&mut h, "time");
    h.press("enter");
    assert!(!h.has_overlay());
    h.settle("moved", |cx| essay.read(cx).folders() == ["Time"]);
    h.cx.update(|cx| assert_eq!(essay.read(cx).doc.as_ref().unwrap().path.parent(), Some(time.as_path())));
    // The name before the title shows the folder in the sidebar.
    press_named(&mut h, "In Essays › Time");
    assert!(control_names(&mut h).iter().any(|n| n == "On time"), "{:?}", control_names(&mut h));

    let view = from_the_menu(&mut h);
    let all = rows(&mut h, &view);
    assert!(all.iter().any(|r| r == "Time|It is here") && all[0] == "Essays|", "{all:?}");
    type_text(&mut h, "Kant");
    h.press("enter");
    h.settle("moved into a new folder", |cx| essay.read(cx).folders() == ["Kant"]);
}

#[test]
fn a_new_essay_gets_its_file_in_the_folder_it_was_begun_in() {
    let mut h = open(Screen::Book);
    let time = folder(&h, "Time");
    let essay = begin_in(&mut h, &time);
    h.settle("its folder", |cx| essay.read(cx).folders() == ["Time"]);
    assert!(control_names(&mut h).iter().any(|n| n == "In Essays › Time"));

    // Renamed before there is a file, and after.
    let later = futures_block(h.core.rename_path(time, "Duration".into()));
    h.settle("the new name", |cx| essay.read(cx).folders() == ["Duration"]);
    type_text(&mut h, "x");
    h.settle("the file", |cx| essay.read(cx).doc.is_some());
    h.cx.update(|cx| assert_eq!(essay.read(cx).doc.as_ref().unwrap().path.parent(), Some(later.as_path())));
    futures_block(h.core.rename_path(later, "Time again".into()));
    h.settle("the newest name", |cx| essay.read(cx).folders() == ["Time again"]);

    // The next one is begun beside it, and in no folder where no essay is in front.
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: None }, window, cx));
    let next = h.active::<EssayScreen>();
    h.settle("beside the one in front", |cx| next.read(cx).folders() == ["Time again"]);
    h.with(&ws, |ws, window, cx| {
        ws.open(Screen::Book, window, cx);
        ws.open(Screen::Essay { doc: None }, window, cx);
    });
    let loose = h.active::<EssayScreen>();
    h.render();
    h.cx.update(|cx| assert!(loose.read(cx).folders().is_empty()));
}

#[test]
fn the_trash_says_what_a_folder_holds() {
    let mut h = open(Screen::Book);
    let time = folder(&h, "Time");
    for title in ["On time", "On boredom"] {
        futures_block(h.core.new_doc(Some(time.clone()), title.into()));
    }
    let doc = futures_block(h.core.new_doc(Some(time.clone()), "On attention".into())).meta.id;
    futures_block(h.core.export_doc(doc, "Words.".into(), ExportFormat::Docx, time.join("For Ana.docx")));
    futures_block(h.core.trash_path(time));

    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Trash, window, cx));
    let page = h.active::<TrashScreen>();
    h.settle("listed", |cx| page.read(cx).items.as_ref().is_some_and(|i| i.len() == 1));
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n.starts_with("Time, Folder · 3 essays, 1 other file · deleted")), "{names:?}");

    press_named(&mut h, "Delete for good");
    let asked = "Delete “Time” for good, with 3 essays and 1 other file in it? This cannot be undone.";
    assert!(control_names(&mut h).iter().any(|n| n == asked));
    assert_eq!(futures_block(h.core.trash()).len(), 1, "nothing goes before the answer");
}
