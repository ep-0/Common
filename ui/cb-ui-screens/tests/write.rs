//! Writing: exporting an essay, finding and replacing, spelling, the page alone, titles and where one left off.

mod common;

use cb_types::ExportFormat;
use cb_ui_kit::{CommandPalette, Screen};
use common::*;
use gpui_kit::test::TestWindowExt as _;

/// The rows of the open palette.
fn palette_rows(h: &mut H) -> Vec<String> {
    let ws = h.ws.clone();
    h.cx.update(|cx| {
        let view = ws.read(cx).overlay_view().expect("a dialog").clone();
        let palette = view.downcast::<CommandPalette>().ok().expect("the palette");
        palette.read(cx).labels(cx).iter().map(ToString::to_string).collect()
    })
}

fn press_button(h: &mut H, id: &'static str) {
    let any = h.any();
    gpui_kit::AppContext::update_window(&mut h.cx, any, |_, window, cx| window.click(id, cx)).unwrap();
    h.render();
}

fn status(h: &mut H) -> String {
    let ws = h.ws.clone();
    h.cx.update(|cx| ws.read(cx).status_left.to_string())
}

#[test]
fn an_essay_is_exported_with_the_words_on_screen() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = essay_with_text(&mut h);
    h.with(&editor, |v, window, cx| v.insert_at_caret("Not saved yet. ", window, cx));
    let dir = h.cx.update(|cx| essay.read(cx).doc.as_ref().unwrap().path.parent().unwrap().to_path_buf());

    h.press("ctrl-shift-e");
    let (dest, expected) = (dir.join("Draft for Ana.docx"), dir.clone());
    let to = dest.clone();
    h.cx.simulate_new_path_selection(move |from| {
        assert_eq!(from, expected, "the dialog starts where the essay is");
        Some(to)
    });
    let ws = h.ws.clone();
    h.settle("exported", |cx| ws.read(cx).status_left.contains("Exported as Draft for Ana.docx"));
    let written = on_disk(&mut h, &dest);
    assert!(written.contains("docx") && written.contains("Not saved yet."), "{written}");

    // Closing the dialog without a name writes nothing and says nothing.
    h.with(&essay, |e, window, cx| e.export_to_pdf(window, cx));
    h.cx.simulate_new_path_selection(|_| None);
    h.render();
    assert!(!status(&mut h).contains("Exporting"));
    assert_eq!(ExportFormat::Pdf.extension(), "pdf");
}

#[test]
fn the_palette_acts_on_the_essay_in_front() {
    let mut h = open(Screen::Book);
    h.press("ctrl-p");
    assert!(!palette_rows(&mut h).iter().any(|r| r == "Print"), "nothing to print here");
    h.close_overlay();

    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: None }, window, cx));
    let _ = essay_with_text(&mut h);
    h.press("ctrl-p");
    let rows = palette_rows(&mut h);
    for wanted in ["Export to Word", "Export to PDF", "Print"] {
        assert!(rows.iter().any(|r| r == wanted), "{wanted} in {rows:?}");
    }
    type_text(&mut h, "Print");
    h.press("enter");
    let ws = h.ws.clone();
    h.settle("printing", |cx| ws.read(cx).status_left.contains("print dialog"));
    assert!(!h.has_overlay());
}

const ON_TIME: &str = "# On time\n\nTime is **long time** gone, as [time](https://example.org) tells.\n\nSometimes.\n";

/// An essay holding `md`, with the keyboard in the text.
fn writing(h: &mut H, md: &str) -> (gpui_kit::Entity<cb_ui_screens::EssayScreen>, gpui_kit::Entity<cb_ui_richtext::RichTextView>) {
    let (essay, editor) = essay_with_text(h);
    h.with(&editor, |v, window, cx| {
        v.load_markdown(md, window, cx);
        v.focus_editor(window, cx);
    });
    h.render();
    (essay, editor)
}

fn markdown(h: &mut H, editor: &gpui_kit::Entity<cb_ui_richtext::RichTextView>) -> String {
    let editor = editor.clone();
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

#[test]
fn words_are_found_and_replaced() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = writing(&mut h, ON_TIME);

    h.press("ctrl-f");
    let names = control_names(&mut h);
    assert!(!names.iter().any(|n| n == "Replace with"), "finding shows one row: {names:?}");
    type_text(&mut h, "time");
    h.press("ctrl-h");
    let names = control_names(&mut h);
    for wanted in ["Find in this essay", "Replace with", "Match case", "Whole words"] {
        assert!(names.iter().any(|n| n == wanted), "{wanted} in {names:?}");
    }
    let count = |h: &mut H| h.cx.update(|cx| editor.read(cx).highlights.len());
    assert_eq!(count(&mut h), 5);

    // Enter replaces the one that is selected and goes to the next.
    type_text(&mut h, "space");
    h.press("enter");
    assert!(markdown(&mut h, &editor).starts_with("# On space\n\nTime is **long time** gone"));
    h.press("enter");
    assert!(markdown(&mut h, &editor).contains("\n\nspace is **long time** gone"));

    // The rest at once, only whole words, and formatting and links stay.
    press_button(&mut h, "find-words");
    assert_eq!(count(&mut h), 2);
    h.press("ctrl-alt-enter");
    let expected = "# On space\n\nspace is **long space** gone, as [space](https://example.org) tells.\n\nSometimes.\n";
    assert_eq!(markdown(&mut h, &editor), expected);

    // One undo brings back all that "Replace all" changed.
    h.press("escape");
    h.press("ctrl-z");
    assert!(markdown(&mut h, &editor).contains("space is **long time** gone, as [time](https://example.org)"));
    type_text(&mut h, "x");
    assert!(markdown(&mut h, &editor).contains('x'), "the keyboard is back in the text");
}

#[test]
fn misspelled_words_are_marked_until_it_is_turned_off() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = writing(&mut h, "Teh haecceity of a grumph.\n");
    let marked = |h: &mut H, wanted: &[&str]| {
        let editor = editor.clone();
        h.settle(&format!("{wanted:?} marked"), |cx| editor.read(cx).marked_words() == wanted);
    };
    marked(&mut h, &["Teh", "grumph"]);

    // "Ignore here" is kept with the essay.
    h.with(&editor, |_, _, cx| cx.emit(cb_ui_richtext::RichTextEvent::WordIgnored("grumph".into())));
    let doc = h.cx.update(|cx| essay.read(cx).doc.as_ref().unwrap().id);
    h.render();
    assert_eq!(futures_block(h.core.ignored_words(doc)), ["grumph"]);

    h.press("ctrl-p");
    let rows = palette_rows(&mut h);
    assert!(rows.iter().any(|r| r == "Turn off spell check") && !rows.iter().any(|r| r == "Turn on spell check"));
    type_text(&mut h, "Turn off");
    h.press("enter");
    marked(&mut h, &[]);
    let core = h.core.clone();
    h.settle("the setting kept", |_| !futures_block(core.settings()).editor.spellcheck);

    // Another essay opens without it, and turning it on again marks both.
    h.press("ctrl-p");
    type_text(&mut h, "Turn on");
    h.press("enter");
    marked(&mut h, &["Teh", "grumph"]);
}

/// What of the window's own controls is on screen.
fn around_the_page(h: &mut H) -> Vec<&'static str> {
    let names = control_names(h);
    let has = |n: &&str| names.iter().any(|name| name == n);
    ["Sidebar", "Open tabs", "Bold (Ctrl+B)", "Side panel", "Insert"].into_iter().filter(has).collect()
}

#[test]
fn focus_mode_leaves_the_page_and_brings_everything_back() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = writing(&mut h, ON_TIME);
    h.with(&essay, |e, _, cx| e.toggle_side(cx));
    h.render();
    let before = around_the_page(&mut h);
    assert!(before.len() >= 4, "{before:?}");
    let full_screen = |h: &mut H| h.with(&h.ws.clone(), |_, window, _| window.is_fullscreen());

    h.press("f11");
    assert_eq!(around_the_page(&mut h), [""; 0]);
    assert!(full_screen(&mut h));
    type_text(&mut h, "Alone. ");
    assert!(markdown(&mut h, &editor).contains("Alone. "), "the keyboard stays in the text");
    // Hidden things can't be unhidden by their own shortcut.
    h.press("ctrl-\\");
    assert_eq!(around_the_page(&mut h), [""; 0]);

    h.press("escape");
    assert_eq!(around_the_page(&mut h), before);
    assert!(!full_screen(&mut h));

    // Escape first closes what is open on the page, and F11 leaves too.
    h.press("f11");
    h.press("ctrl-f");
    h.press("escape");
    assert_eq!(around_the_page(&mut h), [""; 0]);
    h.press("f11");
    assert_eq!(around_the_page(&mut h), before);

    // From the palette, and gone with the essay.
    h.press("ctrl-p");
    type_text(&mut h, "Focus mode");
    h.press("enter");
    assert!(full_screen(&mut h) && around_the_page(&mut h).is_empty());
    h.press("ctrl-e");
    assert!(around_the_page(&mut h).contains(&"Sidebar"));
    assert!(!full_screen(&mut h));
    h.press("f11");
    assert!(around_the_page(&mut h).contains(&"Sidebar"), "the Common Book needs what is around it");
}

#[test]
fn a_title_keeps_its_question_mark_everywhere() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, _) = essay_with_text(&mut h);
    h.with(&essay, |e, window, cx| e.save(cb_types::SaveReason::Explicit, window, cx));
    h.render();
    // With its versions open beside it.
    let doc = h.cx.update(|cx| essay.read(cx).doc.clone().unwrap());
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let title = doc.title.clone();
        ws.open(Screen::History { doc: doc.id, title }, window, cx);
        ws.activate(0, window, cx);
    });
    h.render();

    h.press("f2");
    h.press("ctrl-a");
    type_text(&mut h, "What is time?");
    h.press("enter");
    h.settle("renamed", |cx| essay.read(cx).title() == "What is time?");
    let file = h.cx.update(|cx| essay.read(cx).doc.as_ref().unwrap().path.file_name().unwrap().to_owned());
    assert_eq!(file, "What is time.md");
    let tabs = |h: &mut H| h.cx.update(|cx| ws.read(cx).tabs.iter().map(|t| t.title.to_string()).collect::<Vec<_>>());
    assert_eq!(tabs(&mut h), ["What is time?", "History: What is time?"]);
    h.settle("listed", |cx| ws.read(cx).essays.iter().any(|e| e.title == "What is time?"));

    // Deleted and brought back.
    h.with(&essay, |e, window, cx| e.delete(window, cx));
    h.settle("deleted", |cx| ws.read(cx).tabs.is_empty());
    h.with(&ws, |ws, window, cx| ws.undo_delete(window, cx));
    h.settle("back", |cx| ws.read(cx).tabs.iter().any(|t| t.title == "What is time?"));
}

/// How many essays the core knows, and the names in its trash.
fn kept(h: &mut H) -> usize {
    futures_block(h.core.recent_docs(0)).len()
}

#[test]
fn a_new_essay_gets_its_file_with_its_first_word() {
    let mut h = open(Screen::Book);
    let (ws, before) = (h.ws.clone(), kept(&mut h));

    // Opened, spaced and closed: nothing is left of it.
    h.press("ctrl-n");
    type_text(&mut h, "  ");
    assert_eq!(kept(&mut h), before);
    h.press("ctrl-w");
    h.render();
    assert_eq!(kept(&mut h), before);

    // One word, and closed at once.
    h.press("ctrl-n");
    type_text(&mut h, "Nous");
    h.press("ctrl-w");
    h.settle("listed", |cx| ws.read(cx).essays.iter().any(|e| e.title == "Nous"));
    assert_eq!(kept(&mut h), before + 1);
    let doc = h.cx.update(|cx| ws.read(cx).essays.iter().find(|e| e.title == "Nous").unwrap().id);
    let path = path_of(&mut h, doc);
    assert_eq!(on_disk(&mut h, &path).trim_end(), "Nous");

    // Emptied again before it is closed, it goes too.
    h.press("ctrl-n");
    type_text(&mut h, "N");
    let essay = h.active::<cb_ui_screens::EssayScreen>();
    h.settle("the file", |cx| essay.read(cx).doc.is_some());
    h.press("backspace");
    drop(essay);
    h.press("ctrl-w");
    h.settle("gone", |cx| ws.read(cx).essays.len() == before + 1);
    assert_eq!(kept(&mut h), before + 1);
}

#[test]
fn an_essay_is_called_by_its_first_line_until_it_is_named() {
    let mut h = open(Screen::Essay { doc: None });
    let essay = h.active::<cb_ui_screens::EssayScreen>();
    let save = |h: &mut H| {
        h.with(&essay, |e, window, cx| e.save(cb_types::SaveReason::Explicit, window, cx));
        h.render();
    };
    type_text(&mut h, "On being");
    h.settle("the file", |cx| essay.read(cx).doc.is_some());
    save(&mut h);
    h.cx.update(|cx| assert_eq!(essay.read(cx).title(), "Untitled", "the line is not finished"));
    h.press("enter");
    type_text(&mut h, "Being is said in many ways.");
    save(&mut h);
    h.settle("named", |cx| essay.read(cx).title() == "On being");

    // It follows the line.
    h.press("ctrl-home");
    h.press("end");
    type_text(&mut h, " and time");
    h.press("ctrl-end");
    save(&mut h);
    h.settle("renamed", |cx| essay.read(cx).title() == "On being and time");

    // Until a person names it.
    h.press("f2");
    h.press("ctrl-a");
    type_text(&mut h, "My essay");
    h.press("enter");
    h.settle("named by a person", |cx| essay.read(cx).title() == "My essay");
    h.press("ctrl-home");
    type_text(&mut h, "Not ");
    h.press("ctrl-end");
    save(&mut h);
    h.cx.update(|cx| assert_eq!(essay.read(cx).title(), "My essay"));
}

#[test]
fn naming_an_empty_essay_makes_its_file() {
    let mut h = open(Screen::Essay { doc: None });
    let essay = h.active::<cb_ui_screens::EssayScreen>();
    h.press("f2");
    h.press("ctrl-a");
    type_text(&mut h, "On nothing");
    h.press("enter");
    h.settle("named", |cx| essay.read(cx).title() == "On nothing");
    let ws = h.ws.clone();
    drop(essay);
    h.press("ctrl-w");
    h.render();
    h.settle("it stays", |cx| ws.read(cx).essays.iter().any(|e| e.title == "On nothing"));
}

#[test]
fn the_next_start_opens_what_was_open() {
    let mut h = open(Screen::Essay { doc: None });
    let first = h.active::<cb_ui_screens::EssayScreen>();
    type_text(&mut h, "On being");
    h.press("ctrl-n");
    let (second, editor) = essay_with_text(&mut h);
    let long = (1..80).map(|n| format!("Paragraph {n} of a long essay.")).collect::<Vec<_>>().join("\n\n");
    h.with(&editor, |v, window, cx| v.load_markdown(&long, window, cx));
    h.with(&second, |e, window, cx| e.save(cb_types::SaveReason::Explicit, window, cx));
    h.render();
    h.with(&editor, |v, window, cx| v.go_to_place(900, 20.5, window, cx));
    let place = h.cx.update(|cx| editor.read(cx).place());
    assert!(place.0 == 900 && (place.1 - 20.5).abs() < 0.3, "{place:?}");
    // Nothing was typed in the third, so there is nothing to open again.
    h.press("ctrl-n");
    h.press("ctrl-e");
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        ws.toggle_sidebar(cx);
        ws.dialogues_open = true;
        ws.activate(1, window, cx);
    });
    // Renamed, it is the same essay.
    let ids = h.cx.update(|cx| [&first, &second].map(|e| e.read(cx).doc.as_ref().unwrap().id));
    let path = path_of(&mut h, ids[0]);
    futures_block(h.core.rename_path(path, "Being".into()));
    let core = h.core.clone();
    h.settle("remembered", |_| {
        let kept = futures_block(core.session());
        kept.tabs.len() == 3 && kept.active == 1 && !kept.library_visible
    });

    let mut again = open_on(h.core.clone(), None);
    let ws = again.ws.clone();
    again.settle("the same tabs", |cx| ws.read(cx).tabs.len() == 3);
    again.cx.update(|cx| {
        let w = ws.read(cx);
        assert_eq!(w.tabs[0].screen, Screen::Essay { doc: Some(ids[0]) });
        assert_eq!((w.active, &w.tabs[2].screen), (Some(1), &Screen::Book));
        assert!(!w.sidebar_open() && w.dialogues_open);
    });
    let essay = again.active::<cb_ui_screens::EssayScreen>();
    again.settle("its text", |cx| essay.read(cx).doc.is_some());
    again.cx.update(|cx| assert_eq!(ws.read(cx).tabs[0].title, "Being"));
    let now = again.cx.update(|cx| essay.read(cx).editor.read(cx).place());
    assert!(now.0 == 900 && (now.1 - place.1).abs() < 0.5, "{now:?} was {place:?}");

    // A file given to the app comes on top of what was open; one that was deleted is not missed.
    let deleted = path_of(&mut again, ids[0]);
    futures_block(again.core.trash_path(deleted));
    let path = path_of(&mut again, ids[1]);
    let mut third = open_on(h.core.clone(), None);
    let ws = third.ws.clone();
    let any = third.any();
    gpui_kit::AppContext::update_window(&mut third.cx, any, |_, window, cx| cb_ui_screens::open_file(&ws, path, window, cx))
        .unwrap();
    third.settle("two tabs, the file in front", |cx| {
        let w = ws.read(cx);
        w.tabs.len() == 2 && w.active_screen() == Some(&Screen::Essay { doc: Some(ids[1]) })
    });
    third.cx.update(|cx| assert!(ws.read(cx).told().is_none()));
}

#[test]
fn a_quotation_comes_with_its_source_and_the_works_are_listed() {
    let mut h = open(Screen::Essay { doc: None });
    let (essay, editor) = writing(&mut h, "Fear.\n\n## Why\n\nSo.\n");
    let quotes = cb_types::EntryQuery { text: Some("imagination than in reality".into()), limit: 1, ..Default::default() };
    let quote = futures_block(h.core.query_entries(quotes)).items.remove(0);
    for times in 1..=2 {
        h.with(&essay, |e, window, cx| e.insert_note(quote.id, quote.kind, window, cx));
        let editor = editor.clone();
        h.settle("the quotation and its note", move |cx| editor.read(cx).save_markdown().matches("]: Seneca").count() == times);
    }
    let cited = markdown(&mut h, &editor);
    assert!(cited.contains(&format!("in reality.[^{}]", quote.cite_key)), "{cited}");
    assert!(!cited.contains("[@") && cited.contains("Moral Letters to Lucilius"), "{cited}");

    h.with(&essay, |e, window, cx| e.add_bibliography(window, cx));
    let there = editor.clone();
    h.settle("a bibliography", move |cx| there.read(cx).editor.bibliography().is_some());
    let listed = markdown(&mut h, &editor);
    let (_, rest) = listed.split_once("## Bibliography\n\n").expect("a section");
    let (works, notes) = rest.split_once("\n\n[^").expect("the notes come after it");
    assert_eq!(works.lines().count(), 1, "one work, cited twice: {works}");
    assert!(notes.contains("Seneca"));

    // Used again it changes nothing, and one undo takes it away.
    h.with(&essay, |e, window, cx| e.add_bibliography(window, cx));
    let ws = h.ws.clone();
    h.settle("told", |cx| ws.read(cx).status_left.contains("up to date"));
    assert_eq!(markdown(&mut h, &editor), listed);
    h.with(&editor, |v, window, cx| v.focus_editor(window, cx));
    h.press("ctrl-z");
    assert_eq!(markdown(&mut h, &editor), cited);
}

#[test]
fn words_in_a_footnote_are_found_and_do_not_name_the_essay() {
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = writing(&mut h, "Time[^1] flies.\n\n[^1]: Time, not space.\n");
    h.press("ctrl-f");
    type_text(&mut h, "time");
    assert_eq!(h.cx.update(|cx| editor.read(cx).highlights.len()), 2);
    h.press("ctrl-h");
    type_text(&mut h, "space");
    h.press("ctrl-alt-enter");
    assert_eq!(markdown(&mut h, &editor), "space[^1] flies.\n\n[^1]: space, not space.\n");
}
