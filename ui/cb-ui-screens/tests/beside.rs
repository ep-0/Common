//! What stands beside an essay: remarks in the margin, the steps of its argument, and the objections to it.

mod common;

use cb_types::{Beside, BesideId, BesideKind, DocId, SaveReason, Standing};
use cb_ui_kit::Screen;
use cb_ui_richtext::RichTextView;
use cb_ui_screens::{DialogueScreen, EssayScreen};
use cb_ui_screens::essay::Pane;
use common::{H, control_names, futures_block, open, press_named, type_text};
use gpui_kit::Entity;

const TEXT: &str = "# On holes\n\nA hole is where something else is not. So it depends on that thing.\n\n\
A host can exist without the hole. No hole can exist without a host.\n";

/// An open essay that says this, with the keyboard in it.
fn essay(h: &mut H, text: &str) -> (Entity<EssayScreen>, Entity<RichTextView>, DocId) {
    let doc = futures_block(h.core.new_doc(None, "On holes".into())).meta.id;
    futures_block(h.core.save_doc(doc, text.into(), SaveReason::Autosave));
    let (essay, editor) = reopen(h, doc);
    (essay, editor, doc)
}

fn reopen(h: &mut H, doc: DocId) -> (Entity<EssayScreen>, Entity<RichTextView>) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.open(Screen::Essay { doc: Some(doc) }, window, cx));
    let essay = h.active::<EssayScreen>();
    h.settle("the essay", |cx| essay.read(cx).doc.is_some());
    let editor = h.cx.update(|cx| essay.read(cx).editor.clone());
    (essay, editor)
}

fn close_tab(h: &mut H) {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| {
        let ix = ws.active.expect("a tab");
        ws.close_tab(ix, window, cx);
    });
    h.render();
}

/// Selects these words, or puts the caret before them.
fn go_to(h: &mut H, editor: &Entity<RichTextView>, words: &str, select: bool) {
    h.with(editor, |v, window, cx| {
        let found = v.editor.doc.blocks.iter().find_map(|b| Some((b.id, b.text().find(words)?)));
        let (block, start) = found.expect("the words");
        let at = |offset| cb_richtext::Position { block, offset };
        let end = if select { start + words.len() } else { start };
        v.show_passage(cb_richtext::Selection { anchor: at(start), head: at(end) }, window, cx);
    });
    h.render();
}

/// What the core has, once it is this many.
fn kept(h: &mut H, doc: DocId, count: usize) -> Vec<Beside> {
    for _ in 0..200 {
        let all = futures_block(h.core.beside(doc));
        if all.len() == count {
            return all;
        }
        h.cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("not {count}: {:?}", futures_block(h.core.beside(doc)));
}

/// The words a remark or objection is about now.
fn about(h: &mut H, essay: &Entity<EssayScreen>, id: BesideId) -> Option<String> {
    h.cx.update(|cx| {
        let e = essay.read(cx);
        let s = e.stands.read(cx).passage(id, cx)?;
        let doc = &e.editor.read(cx).editor.doc;
        let b = doc.block(s.anchor.block)?;
        assert_eq!(s.anchor.block, s.head.block);
        Some(b.text()[s.anchor.offset..s.head.offset].to_owned())
    })
}

fn sees(h: &mut H, name: &str) -> bool {
    control_names(h).iter().any(|n| n.contains(name))
}

#[test]
fn a_remark_stays_with_its_passage() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, TEXT);
    go_to(&mut h, &editor, "depends", false);
    h.press("ctrl-alt-m");
    type_text(&mut h, "Is that the same as being made by it?");
    h.press("enter");
    let remark = kept(&mut h, doc, 1).remove(0);
    assert_eq!((remark.kind, remark.text.as_str()), (BesideKind::Remark, "Is that the same as being made by it?"));
    let sentence = "So it depends on that thing.";
    assert_eq!(remark.about.as_ref().map(|q| q.words.as_str()), Some(sentence), "the sentence with the caret");
    assert!(sees(&mut h, "Remark: Is that"), "it stands in the margin");
    let file = h.cx.update(|cx| editor.read(cx).save_markdown());
    assert!(!file.contains("made by it"), "and not in the text");

    // The keyboard is in the text again. The remark goes where its sentence goes, and changes with it.
    type_text(&mut h, "always ");
    assert_eq!(about(&mut h, &essay, remark.id).as_deref(), Some("So it always depends on that thing."));
    h.with(&editor, |v, window, cx| {
        let top = v.editor.doc.blocks[1].id;
        v.go_to_block(top, window, cx);
        v.insert_at_caret("Let me begin. ", window, cx);
    });
    assert_eq!(about(&mut h, &essay, remark.id).as_deref(), Some("So it always depends on that thing."));
    h.with(&essay, |e, window, cx| e.save(SaveReason::Explicit, window, cx));
    h.settle("saved", |cx| essay.read(cx).is_saved());
    close_tab(&mut h);
    let (essay, editor) = reopen(&mut h, doc);
    h.settle("the remark", |cx| essay.read(cx).stands.read(cx).items.len() == 1);
    assert_eq!(about(&mut h, &essay, remark.id).as_deref(), Some("So it always depends on that thing."), "opened again");

    // It is changed in its place, from the same key.
    go_to(&mut h, &editor, "always", false);
    h.press("ctrl-alt-m");
    h.press("ctrl-a");
    type_text(&mut h, "Too strong.");
    h.press("enter");
    for _ in 0..200 {
        if futures_block(h.core.beside(doc))[0].text == "Too strong." {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(kept(&mut h, doc, 1)[0].text, "Too strong.");

    // Its words are deleted: it stays, and says so. Ctrl+Z brings the passage back.
    go_to(&mut h, &editor, "So it always depends on that thing.", true);
    h.press("backspace");
    assert_eq!(about(&mut h, &essay, remark.id), None);
    assert!(sees(&mut h, "Remark: Too strong."));
    h.press("ctrl-z");
    assert_eq!(about(&mut h, &essay, remark.id).as_deref(), Some("So it always depends on that thing."));

    // Emptied, it is deleted, and can be brought back.
    go_to(&mut h, &editor, "always", false);
    h.press("ctrl-alt-m");
    h.press("ctrl-a");
    h.press("backspace");
    h.press("enter");
    kept(&mut h, doc, 0);
    press_named(&mut h, "Undo deleting the remark");
    kept(&mut h, doc, 1);
    assert!(sees(&mut h, "Remark: Too strong."));
}

#[test]
fn a_narrow_page_has_a_mark_where_the_remark_is() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, TEXT);
    h.with(&essay, |e, _, cx| e.set_pane(Pane::Outline, cx));
    let any = h.any();
    h.cx.simulate_window_resize(any, gpui_kit::size(gpui_kit::px(900.), gpui_kit::px(700.)));
    h.render();
    go_to(&mut h, &editor, "where something", true);
    h.press("ctrl-alt-m");
    type_text(&mut h, "Or where it was.");
    h.press("enter");
    kept(&mut h, doc, 1);
    assert!(!sees(&mut h, "Remark: Or"));
    press_named(&mut h, "Open the remark");
    let margin = h.cx.update(|cx| essay.read(cx).margin.clone());
    let box_ = h.cx.update(|cx| margin.read(cx).writing.as_ref().expect("the remark").jot.read(cx).input.clone());
    assert_eq!(h.cx.update(|cx| box_.read(cx).value().to_string()), "Or where it was.");
    h.press("escape");
    assert!(h.cx.update(|cx| margin.read(cx).writing.is_none()));
    assert_eq!(kept(&mut h, doc, 1)[0].text, "Or where it was.");
}

#[test]
fn objections_are_kept_until_the_essay_answers_them() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, TEXT);
    go_to(&mut h, &editor, "A host can exist without the hole.", true);
    h.with(&essay, |e, window, cx| e.write_objection(window, cx));
    h.render();
    type_text(&mut h, "A doughnut cannot.");
    h.press("enter");
    let objection = kept(&mut h, doc, 1).remove(0);
    assert_eq!(objection.about.as_ref().map(|q| q.words.as_str()), Some("A host can exist without the hole."));
    assert_eq!((objection.kind, objection.standing), (BesideKind::Objection, Standing::Open));

    // The keyboard stays in the box for the next one, which is about the essay as a whole.
    type_text(&mut h, "Why holes at all?");
    h.press("enter");
    kept(&mut h, doc, 2);
    let argument = h.cx.update(|cx| essay.read(cx).argument.clone());
    go_to(&mut h, &editor, "No hole", false);
    h.with(&argument, |a, window, cx| a.answered_here(objection.id, window, cx));
    h.settle("it is answered", |cx| {
        let e = essay.read(cx);
        e.stands.read(cx).get(objection.id).is_some_and(|i| i.of.standing == Standing::Answered)
    });
    go_to(&mut h, &editor, "On holes", false);
    press_named(&mut h, "Answered. Go to the answer to: A doughnut cannot.");
    assert_eq!(h.cx.update(|cx| editor.read(cx).editor.selected_text()), "No hole can exist without a host.");
    press_named(&mut h, "A doughnut cannot.");
    assert_eq!(h.cx.update(|cx| editor.read(cx).editor.selected_text()), "A host can exist without the hole.");

    // What was decided goes under what is open.
    let names = control_names(&mut h);
    assert!(names.iter().any(|n| n == "More: Why holes at all?"), "{names:?}");
    h.with(&argument, |a, window, cx| a.change(objection.id, window, cx));
    h.render();
    h.press("ctrl-a");
    h.press("backspace");
    h.press("enter");
    kept(&mut h, doc, 1);
    press_named(&mut h, "Undo deleting");
    kept(&mut h, doc, 2);
}

#[test]
fn the_argument_can_be_begun_from_the_numbered_premises() {
    let mut h = open(Screen::Book);
    let text = "(@a) Every hole has a host.

(@b) No host is a hole.

So from (@a) and (@b) no hole is its own host.
";
    let (essay, editor, doc) = essay(&mut h, text);
    h.with(&essay, |e, _, cx| e.set_pane(Pane::Argument, cx));
    h.render();
    press_named(&mut h, "Begin with the numbered premises");
    let steps = kept(&mut h, doc, 2);
    assert_eq!(steps.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["Every hole has a host.", "No host is a hole."]);
    assert!(!sees(&mut h, "Begin with the numbered premises"));

    let argument = h.cx.update(|cx| essay.read(cx).argument.clone());
    let step = h.cx.update(|cx| argument.read(cx).step.clone());
    h.with(&step, |j, window, cx| j.focus(window, cx));
    type_text(&mut h, "No hole is its own host.");
    h.press("enter");
    let conclusion = kept(&mut h, doc, 3).remove(2);
    assert_eq!((conclusion.about.as_ref(), conclusion.follows), (None, false));
    go_to(&mut h, &editor, "no hole is its own host", true);
    h.with(&argument, |a, window, cx| a.link(conclusion.id, window, cx));
    assert_eq!(about(&mut h, &essay, conclusion.id).as_deref(), Some("no hole is its own host"));

    let stands = h.cx.update(|cx| essay.read(cx).stands.clone());
    h.with(&stands, |s, _, cx| s.shift(steps[1].id, false, cx));
    h.settle("stored", |cx| !stands.read(cx).is_storing());
    let order: Vec<String> = kept(&mut h, doc, 3).into_iter().map(|s| s.text).collect();
    assert_eq!(order, ["No host is a hole.", "Every hole has a host.", "No hole is its own host."]);
}

#[test]
fn objections_come_from_the_critical_reader_and_from_dialogues() {
    let mut h = open(Screen::Book);
    let (essay, _, doc) = essay(&mut h, TEXT);
    h.with(&essay, |e, _, cx| e.set_pane(Pane::Discuss, cx));
    let critic = h.cx.update(|cx| essay.read(cx).critic.clone());
    h.with(&critic, |c, _, cx| c.read(true, cx));
    h.settle("the critical reading", |cx| !critic.read(cx).is_reading());
    let points = h.cx.update(|cx| critic.read(cx).points.iter().map(|p| (p.quote.clone(), p.question.clone())).collect::<Vec<_>>());
    press_named(&mut h, "Keep");
    let objection = kept(&mut h, doc, 1).remove(0);
    assert_eq!((objection.about.as_ref().map(|q| q.words.clone()), &objection.text), (Some(points[0].0.clone()), &points[0].1));
    assert_eq!(h.cx.update(|cx| critic.read(cx).points.len()), points.len() - 1, "it is in one place");

    // A dialogue that begins with it. What is said there can be an objection too, and the open essay has it at once.
    let argument = h.cx.update(|cx| essay.read(cx).argument.clone());
    h.with(&argument, |a, window, cx| a.discuss(objection.id, window, cx));
    let ws = h.ws.clone();
    h.settle("the dialogue", |cx| matches!(ws.read(cx).active_screen(), Some(Screen::Dialogue { id: Some(_) })));
    let d = h.active::<DialogueScreen>();
    h.settle("its first words", |cx| d.read(cx).view.is_some());
    h.cx.update(|cx| {
        let v = d.read(cx).view.clone().expect("the dialogue");
        assert!(v.turns.iter().any(|t| t.content.ends_with(&objection.text)));
    });
    h.with(&d, |d, window, cx| d.keep_objection("And what of a hole in a hole?".into(), window, cx));
    assert_eq!(kept(&mut h, doc, 2)[1].text, "And what of a hole in a hole?");
    h.settle("the essay has it", |cx| essay.read(cx).stands.read(cx).items.len() == 2);
}

fn text_of(h: &mut H, editor: &Entity<RichTextView>) -> String {
    h.cx.update(|cx| editor.read(cx).save_markdown())
}

/// What somebody types for a remark never ends in the essay, and is not lost, whatever comes between.
#[test]
fn a_remark_that_is_being_written_is_never_lost() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, TEXT);
    let before = text_of(&mut h, &editor);
    go_to(&mut h, &editor, "that thing", true);
    h.press("ctrl-alt-m");
    h.render();
    type_text(&mut h, "Which");

    // Looking something up in another program.
    let away = |h: &mut H| gpui_kit::VisualTestContext::from_window(h.any(), &h.cx).deactivate_window();
    away(&mut h);
    h.render();
    h.with(&essay, |_, window, _| window.activate_window());
    h.render();
    type_text(&mut h, " one");
    // The same key again in the middle of it.
    h.press("ctrl-alt-m");
    h.render();
    type_text(&mut h, "?");
    assert_eq!(text_of(&mut h, &editor), before, "all of it is in the box");

    // The tab is closed without Enter.
    drop((essay, editor));
    close_tab(&mut h);
    let remark = kept(&mut h, doc, 1).remove(0);
    assert_eq!((remark.text.as_str(), remark.about.expect("its passage").words.as_str()), ("Which one?", "that thing"));
}

#[test]
fn a_remark_about_a_passage_that_begins_off_the_page_has_its_box() {
    let mut h = open(Screen::Book);
    let long: String = (1..120).map(|n| format!("Paragraph {n} says that a hole needs a host, and why.\n\n")).collect();
    let (_, editor, doc) = essay(&mut h, &format!("# On holes\n\n{long}"));
    let before = text_of(&mut h, &editor);
    for select in ["ctrl-home ctrl-shift-end", "ctrl-end ctrl-shift-home"] {
        select.split(' ').for_each(|key| h.press(key));
        h.render();
        h.press("ctrl-alt-m");
        h.render();
        h.render();
        type_text(&mut h, "All of it.");
        h.press("enter");
        h.render();
        assert_eq!(text_of(&mut h, &editor), before, "{select}");
    }
    assert_eq!(kept(&mut h, doc, 2)[1].text, "All of it.");
}

#[test]
fn passages_stay_the_same_through_larger_changes() {
    let mut h = open(Screen::Book);
    let text = "# On holes\n\nFirst of all, a puzzle.\n\nSecond, a view about it.\n\nThird, a hole is there only with its host.\n\nAn end.\n";
    let (essay_view, editor, doc) = essay(&mut h, text);
    go_to(&mut h, &editor, "a hole is there only with its host", true);
    h.press("ctrl-alt-m");
    h.render();
    type_text(&mut h, "Say why.");
    h.press("enter");
    let id = kept(&mut h, doc, 1)[0].id;
    let words = Some("a hole is there only with its host".to_owned());

    // An earlier version in its place, and Ctrl+Z after it.
    let other = "# On holes\n\nSecond, a view about it.\n\nThird, a hole is there only with its host.\n\nAnother end, and a long one.\n";
    h.with(&essay_view, |e, window, cx| e.restore_version(other.into(), window, cx));
    h.render();
    assert_eq!(about(&mut h, &essay_view, id), words);
    h.press("ctrl-z");
    h.render();
    assert_eq!(about(&mut h, &essay_view, id), words, "undone");

    // A word typed right before it is no part of it.
    go_to(&mut h, &editor, "a hole is there", false);
    type_text(&mut h, "perhaps ");
    assert_eq!(about(&mut h, &essay_view, id), words);

    // Its paragraph is cut and goes to the top of a text that has become much longer.
    h.with(&editor, |v, window, cx| v.insert_at_caret(&"And more. ".repeat(60), window, cx));
    go_to(&mut h, &editor, "a hole is there only with its host", true);
    h.press("ctrl-x");
    h.render();
    assert_eq!(about(&mut h, &essay_view, id), None, "its words are gone");
    go_to(&mut h, &editor, "First of all", false);
    h.press("ctrl-v");
    h.render();
    assert_eq!(about(&mut h, &essay_view, id), words, "and are somewhere else");

    // Where it is now is stored, not only its words.
    let place = h.cx.update(|cx| essay_view.read(cx).stands.read(cx).get(id).and_then(|i| Some(i.of.about.as_ref()?.at)));
    let place = place.expect("there");
    drop((essay_view, editor));
    close_tab(&mut h);
    let mut at = 0;
    for _ in 0..200 {
        at = futures_block(h.core.beside(doc))[0].about.as_ref().expect("its passage").at;
        if at.abs_diff(place) < 20 {
            break;
        }
        h.cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(at.abs_diff(place) < 20, "{at} and {place}");
}

#[test]
fn an_objection_that_was_left_keeps_its_passage() {
    let mut h = open(Screen::Book);
    let (essay, editor, doc) = essay(&mut h, TEXT);
    go_to(&mut h, &editor, "that thing", true);
    h.with(&essay, |e, window, cx| e.write_objection(window, cx));
    h.render();
    h.render();
    type_text(&mut h, "Not a vacuum.");
    h.press("escape");
    h.render();
    let argument = h.cx.update(|cx| essay.read(cx).argument.clone());
    h.with(&argument, |a, window, cx| a.objection.update(cx, |j, cx| j.focus(window, cx)));
    h.render();
    h.press("enter");
    let objection = kept(&mut h, doc, 1).remove(0);
    assert_eq!(objection.about.expect("its passage").words, "that thing");
}
