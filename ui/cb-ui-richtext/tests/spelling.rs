//! Spell check in the editor, with the dictionary that comes with the app.

use std::time::{Duration, Instant};

use cb_richtext::{BlockId, Position, Selection};
use cb_ui_richtext::{Dictionary, RichTextEvent, RichTextView};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, MouseButton, TestAppContext, WindowHandle, px, size};

struct T {
    cx: TestAppContext,
    win: WindowHandle<RichTextView>,
    view: Entity<RichTextView>,
    /// The person's own words are kept here.
    own: std::path::PathBuf,
}

impl Drop for T {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.own.parent().expect("a folder"));
    }
}

fn open(name: &str, md: &str) -> T {
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys(cb_ui_richtext::keymap());
    });
    let win = cx.open_window(size(px(900.), px(700.)), |window, cx| RichTextView::new(md, window, cx));
    let view = win.update(&mut cx, |_, _, cx| cx.entity()).unwrap();
    let own = std::env::temp_dir().join(format!("common-spelling-{}-{name}", std::process::id())).join("user.dic");
    let mut t = T { cx, win, view, own };
    t.with(|v, window, cx| {
        window.activate_window();
        v.focus_editor(window, cx);
    });
    t
}

impl T {
    fn any(&self) -> AnyWindowHandle {
        self.win.into()
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut RichTextView, &mut gpui_kit::Window, &mut gpui_kit::Context<RichTextView>) -> R) -> R {
        let (any, view) = (self.any(), self.view.clone());
        self.cx.update_window(any, |_, window, cx| view.update(cx, |v, cx| f(v, window, cx))).unwrap()
    }

    fn render(&mut self) {
        let any = self.any();
        self.cx.run_until_parked();
        self.cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();
        self.cx.run_until_parked();
    }

    fn use_dictionary(&mut self) {
        let dictionary = Dictionary::load(None, self.own.clone()).expect("the dictionary loads");
        self.with(|v, _, cx| v.set_dictionary(Some(dictionary), cx));
    }

    /// Lets the check of the paragraphs on screen finish.
    fn check(&mut self) {
        for _ in 0..4 {
            self.render();
            self.cx.executor().advance_clock(Duration::from_millis(200));
        }
        self.render();
    }

    fn marked(&mut self) -> Vec<String> {
        self.with(|v, _, _| v.marked_words())
    }

    fn type_text(&mut self, text: &str) {
        let any = self.any();
        for c in text.chars() {
            self.cx.update_window(any, |_, window, cx| window.input(&c.to_string(), cx)).unwrap();
        }
    }

    fn press(&mut self, key: &str) {
        let any = self.any();
        self.cx.update_window(any, |_, window, cx| window.press(key, cx)).unwrap();
        self.render();
    }

    fn caret(&mut self, block: usize, offset: usize) {
        self.with(|v, _, cx| {
            let block: BlockId = v.editor.doc.blocks[block].id;
            v.editor.set_selection(Selection::caret(Position { block, offset }));
            cx.notify();
        });
    }

    fn right_click(&mut self, block: usize, offset: usize) {
        let at = self.with(|v, _, _| {
            let shared = v.shared.borrow();
            let placed = shared.visible.iter().find(|p| p.ix == block).expect("on screen");
            let l = &placed.layout;
            let p = l.position(offset, v.affinity);
            gpui_kit::point(placed.origin.x + l.text_origin.x + p.x, placed.origin.y + l.text_origin.y + p.y + px(8.))
        });
        let mut vcx = gpui_kit::VisualTestContext::from_window(self.any(), &self.cx);
        vcx.simulate_mouse_down(at, MouseButton::Right, gpui_kit::Modifiers::default());
        vcx.simulate_mouse_up(at, MouseButton::Right, gpui_kit::Modifiers::default());
        self.render();
        self.render();
    }

    fn markdown(&mut self) -> String {
        self.with(|v, _, _| v.markdown())
    }
}

#[test]
fn words_are_marked_when_they_are_finished() {
    let mut t = open("typing", "");
    t.use_dictionary();
    t.type_text("We speak of teh");
    t.check();
    assert!(t.marked().is_empty(), "it is still being typed");
    t.type_text(" ");
    t.check();
    assert_eq!(t.marked(), ["teh"]);
    // Typing on does not make the mark wait for the next check, nor move it to other letters.
    t.type_text("way");
    t.render();
    assert_eq!(t.marked(), ["teh"]);
    t.check();
    t.caret(0, 0);
    t.type_text("And ");
    t.render();
    assert_eq!(t.marked(), ["teh"]);
    // Mending it removes the mark at once.
    t.caret(0, "And We speak of te".len());
    t.press("backspace");
    assert!(t.marked().is_empty());
}

#[test]
fn links_code_citations_and_headings() {
    let md = "# Teh title\n\nA [thign](https://example.org) and `cdoe` and wrod.\n\n```\nnot prsoe\n```\n\nSee [@smth-2020].\n";
    let mut t = open("skips", md);
    t.check();
    assert!(t.marked().is_empty(), "nothing is marked without a dictionary");
    t.use_dictionary();
    t.check();
    assert_eq!(t.marked(), ["Teh", "wrod"]);
    t.with(|v, _, cx| v.set_dictionary(None, cx));
    t.check();
    assert!(t.marked().is_empty(), "it can be turned off");
}

/// The items of the open menu are reached with the keyboard here: the first is the first correction.
#[test]
fn a_right_click_corrects_learns_and_ignores() {
    let mut t = open("menu", "We **speak of teh way** here.\n\nTeh blorf, and one more blorf's end.\n\nA grumph.\n");
    t.use_dictionary();
    t.check();
    assert_eq!(t.marked(), ["teh", "Teh", "blorf", "blorf's", "grumph"]);

    t.right_click(0, "We speak of t".len());
    t.press("down");
    t.press("enter");
    assert!(t.markdown().starts_with("We **speak of the way** here."), "{}", t.markdown());
    t.check();
    assert_eq!(t.marked(), ["Teh", "blorf", "blorf's", "grumph"]);
    t.press("ctrl-z");
    assert!(t.markdown().starts_with("We **speak of teh way** here."), "one undo step");

    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = events.clone();
    let view = t.view.clone();
    t.cx.update(|cx| cx.subscribe(&view, move |_, ev: &RichTextEvent, _| seen.borrow_mut().push(ev.clone())).detach());
    let choose = |t: &mut T, name: &str| {
        // From the bottom: Paste, Copy, Cut (not possible now), then "Ignore here" and "Add to dictionary".
        let ups = if name == "Ignore here" { 2 } else { 3 };
        for _ in 0..ups {
            t.press("up");
        }
        t.press("enter");
        t.check();
    };
    t.right_click(1, 6);
    choose(&mut t, "Add to dictionary");
    assert!(events.borrow().contains(&RichTextEvent::WordLearned("blorf".into())), "{:?}", events.borrow());
    assert_eq!(std::fs::read_to_string(&t.own).expect("kept"), "blorf\n");
    assert_eq!(t.marked(), ["teh", "Teh", "grumph"]);

    t.right_click(2, 4);
    choose(&mut t, "Ignore here");
    assert!(events.borrow().contains(&RichTextEvent::WordIgnored("grumph".into())), "{:?}", events.borrow());
    assert_eq!(t.marked(), ["teh", "Teh"]);
}

/// Thirty thousand words: only what is on screen is checked, and typing costs no more than without a dictionary.
#[test]
fn a_long_essay_stays_quick() {
    let sentence = "Attention is the rarest form of generosity, and teh writer who pays it gets more than a coin back. ";
    let paragraph = sentence.repeat(8);
    let md = vec![paragraph.trim(); 200].join("\n\n");
    assert!(md.split_whitespace().count() >= 30_000);
    let mut t = open("long", &md);
    t.render();
    let typing = |t: &mut T| {
        let mut frames = Vec::new();
        for i in 0..40 {
            let start = Instant::now();
            t.type_text(if i % 6 == 5 { " " } else { "n" });
            t.render();
            frames.push(start.elapsed());
        }
        frames.sort();
        (frames[20], frames[39])
    };
    let before = typing(&mut t);
    t.use_dictionary();
    t.check();
    let visible = t.with(|v, _, _| v.shared.borrow().visible.len());
    let checked = t.with(|v, _, _| v.paragraphs_checked());
    assert!(checked <= visible + 1, "{checked} paragraphs checked, {visible} on screen");
    assert_eq!(t.marked().iter().filter(|w| *w == "teh").count(), visible * 8);
    let after = typing(&mut t);
    eprintln!("NOTE typing in 30,000 words, median and slowest frame: {before:?} without, {after:?} with spell check");
    assert!(after.0 < before.0 * 2 + Duration::from_millis(5), "{before:?} without, {after:?} with");
}
