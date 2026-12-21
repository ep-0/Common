//! A trial on a real book (CB_REAL_EPUB), not part of the suite: how long the reader takes with it, and what it does.

#![cfg_attr(windows, allow(unsafe_code))]

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use cb_richtext::{Position, Selection};
use cb_types::TabState;
use cb_ui_kit::Screen;
use cb_ui_screens::ReaderScreen;
use common::{H, essay_with_text, futures_block, open_on};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity};

/// What Windows tells of the memory a process uses.
#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct Pmc {
    cb: u32,
    faults: u32,
    peak_ws: usize,
    ws: usize,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
    pagefile: usize,
    peak_pagefile: usize,
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn K32GetProcessMemoryInfo(p: isize, c: *mut Pmc, cb: u32) -> i32;
}

/// The memory the test uses now (on Windows; elsewhere it is not measured).
#[cfg(windows)]
fn mem() -> String {
    let mut m = Pmc { cb: std::mem::size_of::<Pmc>() as u32, ..Pmc::default() };
    unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, m.cb);
    }
    format!("ws {} MB (peak {} MB), private {} MB", m.ws >> 20, m.peak_ws >> 20, m.pagefile >> 20)
}

#[cfg(not(windows))]
fn mem() -> String {
    "not measured".into()
}

/// A window on FakeCore without its scripted question. The question comes 2 s after FakeCore starts, from FakeCore's
/// own thread, and the test's scheduler then writes down where it came from with the names of the test's code: that
/// reads in some 600 MB, which a trial on a long book would take for the book's. With CB_WITH_QUESTION the question is
/// left in, to see what it costs.
fn quiet(first: Screen) -> H {
    let keep = std::env::var_os("CB_WITH_QUESTION").is_some();
    common::open_with(first, |script| {
        if !keep {
            script.questions.clear();
        }
    })
}

fn path() -> String {
    std::env::var("CB_REAL_EPUB").expect("CB_REAL_EPUB")
}

/// Like `settle`, but times each turn of the loop: the longest is what held the thread.
fn settle_timed(h: &mut H, what: &str, mut done: impl FnMut(&mut gpui_kit::App) -> bool) -> (Duration, Duration) {
    let start = Instant::now();
    let mut longest = Duration::ZERO;
    for _ in 0..6000 {
        let t = Instant::now();
        h.cx.run_until_parked();
        longest = longest.max(t.elapsed());
        if h.cx.update(|cx| done(cx)) {
            return (start.elapsed(), longest);
        }
        h.cx.executor().advance_clock(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("timed out waiting for: {what}");
}

fn split_render(h: &mut H) -> (Duration, Duration) {
    let t = Instant::now();
    h.cx.run_until_parked();
    let parked = t.elapsed();
    let t = Instant::now();
    let any = h.any();
    h.cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();
    (parked, t.elapsed())
}

fn press_split(h: &mut H, key: &str) -> String {
    let any = h.any();
    let t = Instant::now();
    h.cx.update_window(any, |_, window, cx| window.press(key, cx)).unwrap();
    let d = t.elapsed();
    let (p, f) = split_render(h);
    format!("{key}: dispatch {d:?} parked {p:?} frame {f:?}")
}

fn input_split(h: &mut H, text: &str) -> String {
    let any = h.any();
    let t = Instant::now();
    h.cx.update_window(any, |_, window, cx| window.input(text, cx)).unwrap();
    let d = t.elapsed();
    let (p, f) = split_render(h);
    format!("{text}: dispatch {d:?} parked {p:?} frame {f:?}")
}

fn timed_render(h: &mut H) -> Duration {
    let t = Instant::now();
    h.render();
    t.elapsed()
}

fn frames(h: &mut H, view: &Entity<cb_ui_richtext::RichTextView>, n: usize) -> Vec<(Duration, Duration)> {
    (0..n)
        .map(|_| {
            h.with(view, |_, _, cx| cx.notify());
            split_render(h)
        })
        .collect()
}

fn block_index(h: &mut H, view: &Entity<cb_ui_richtext::RichTextView>, from: usize, words: &str) -> Option<usize> {
    h.cx.update(|cx| view.read(cx).editor.doc.blocks.iter().skip(from).position(|b| b.inline.text.contains(words)).map(|i| i + from))
}

fn select_in(h: &mut H, view: &Entity<cb_ui_richtext::RichTextView>, ix: usize, words: &str) {
    h.with(view, |v, window, cx| {
        let b = &v.editor.doc.blocks[ix];
        let at = b.inline.text.find(words).expect("the words");
        let block = b.id;
        v.editor.set_selection(Selection { anchor: Position { block, offset: at }, head: Position { block, offset: at + words.len() } });
        v.focus_editor(window, cx);
        cx.notify();
    });
    h.render();
}

fn quote(h: &mut H, editor: &Entity<cb_ui_richtext::RichTextView>, words: &str) -> String {
    let pressed = press_split(h, "ctrl-enter");
    let e = editor.clone();
    let w = words.to_owned();
    let (all, longest) = settle_timed(h, "the quotation", |cx| e.read(cx).save_markdown().contains(&w));
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    let notes: Vec<&str> = text.lines().filter(|l| l.starts_with("[^")).collect();
    eprintln!("QUOTE {words:?}: {pressed}, until in essay {all:?} (longest turn {longest:?})");
    eprintln!("  quoted line: {:?}", text.lines().find(|l| l.contains(words)).map(|l| l.chars().take(200).collect::<String>()));
    eprintln!("  footnotes: {notes:?}");
    text
}

#[test]
#[ignore]
fn real_book_in_the_reader() {
    eprintln!("MEM at start: {}", mem());
    let mut h = quiet(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    eprintln!("MEM before the book: {}", mem());

    // How long the library parts take alone, for comparison.
    let t = Instant::now();
    let book = cb_epub::open(std::path::Path::new(&path())).expect("the book");
    eprintln!("cb_epub::open alone: {:?}", t.elapsed());
    let mut md = String::new();
    for c in &book.chapters {
        for b in &c.blocks {
            md.push_str(&b.text());
            md.push_str("\n\n");
        }
    }
    let t = Instant::now();
    let parsed = cb_richtext::Editor::from_markdown(&md);
    eprintln!("Editor::from_markdown of the whole text ({} bytes, {} blocks): {:?}", md.len(), parsed.doc.blocks.len(), t.elapsed());
    drop(parsed);
    drop(book);

    // Open it beside the essay.
    let ws = h.ws.clone();
    let before = h.cx.update(|cx| ws.read(cx).tabs.len());
    let t = Instant::now();
    h.with(&ws, |ws, window, cx| ws.read_pdf(PathBuf::from(path()), window, cx));
    let asked = t.elapsed();
    // One task at a time: in tests the window's own work and the background's run on one thread, so the task after
    // which the text is there is the window's, and the others that took long ran in the background.
    let (mut long, mut shown_by, mut reader) = (Vec::new(), None, None);
    for _ in 0..6000 {
        loop {
            let step = Instant::now();
            if !h.cx.executor().tick() {
                break;
            }
            let took = step.elapsed();
            if took > Duration::from_millis(5) {
                long.push(took);
            }
            if reader.is_none() && h.cx.update(|cx| ws.read(cx).tabs.len() > before) {
                reader = Some(h.active::<ReaderScreen>());
            }
            if shown_by.is_none() && reader.as_ref().is_some_and(|r| h.cx.update(|cx| r.read(cx).epub_is_open())) {
                shown_by = Some(took);
            }
        }
        if shown_by.is_some() {
            break;
        }
        h.cx.executor().advance_clock(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(1));
    }
    eprintln!("STEPS: until the text {:?}; the window's task that showed it {shown_by:?}; tasks over 5 ms {long:?}", t.elapsed());
    let (tab, tab_longest) = settle_timed(&mut h, "the book's tab", |cx| ws.read(cx).tabs.len() > before);
    eprintln!("TAB after {tab:?}, longest turn {tab_longest:?}");
    let reader = h.active::<ReaderScreen>();
    let r = reader.clone();
    let (until_open, longest) = settle_timed(&mut h, "the text", |cx| r.read(cx).epub_is_open() || r.read(cx).problem.is_some());
    let first = timed_render(&mut h);
    eprintln!("OPEN: read_pdf call {asked:?}; until text {:?} (longest single turn {longest:?}); first frame {first:?}; total {:?}", until_open, t.elapsed());
    eprintln!("problem: {:?}", h.cx.update(|cx| reader.read(cx).problem));
    let ws2 = h.ws.clone();
    let (a11y, tree) = h.with(&ws2, |_, window, _| (window.is_a11y_active(), window.debug_a11y_tree_json().map(|j| j.len())));
    eprintln!("A11Y active {a11y}; tree json bytes {tree:?}");
    eprintln!("MEM after open: {}", mem());
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    let n = h.cx.update(|cx| view.read(cx).editor.doc.blocks.len());
    eprintln!("blocks in the view: {n}; title of tab: {:?}", h.cx.update(|cx| { let w = ws.read(cx); w.tabs[w.active.unwrap()].title.clone() }));
    let id = h.cx.update(|cx| reader.read(cx).id);
    let row = futures_block(h.core.book(id));
    eprintln!("ROW: title {:?} author {:?}", row.title, row.author);

    // Waiting with nothing done: what runs on its own after the text is shown.
    for i in 0..12 {
        std::thread::sleep(Duration::from_millis(100));
        let (p, f) = split_render(&mut h);
        let held = h.cx.update(|cx| (view.read(cx).shared.borrow().cache.len(), editor.read(cx).shared.borrow().cache.len()));
        eprintln!("IDLE {i}: parked {p:?} frame {f:?}; {}; layouts held (book, essay) {held:?}", mem());
    }
    for i in 0..4 {
        h.cx.executor().advance_clock(Duration::from_millis(1000));
        let (p, f) = split_render(&mut h);
        eprintln!("CLOCK+1s {i}: parked {p:?} frame {f:?}; {}", mem());
    }
    let f = frames(&mut h, &view, 5);
    eprintln!("FRAMES at the start: {f:?}; {}", mem());

    // Scroll a page at a time a few times.
    let mut s = Vec::new();
    for _ in 0..5 {
        h.with(&view, |v, _, cx| v.scroll_by(gpui_kit::px(480.), cx));
        s.push(timed_render(&mut h));
    }
    eprintln!("SCROLL by a page, frames: {s:?}; {}", mem());

    // To the end.
    let last = h.cx.update(|cx| view.read(cx).editor.doc.blocks.last().map(|b| b.id)).unwrap();
    let t = Instant::now();
    h.with(&view, |v, window, cx| v.go_to_block(last, window, cx));
    let call = t.elapsed();
    let fr = timed_render(&mut h);
    eprintln!("TO THE END: go_to_block {call:?}, frame {fr:?}, then frames {:?}; chapter {:?}", frames(&mut h, &view, 3), h.cx.update(|cx| reader.read(cx).epub_chapter(cx)));
    eprintln!("MEM after the end: {}", mem());
    let k = press_split(&mut h, "ctrl-home");
    eprintln!("{k}; chapter {:?}", h.cx.update(|cx| reader.read(cx).epub_chapter(cx)));
    let k = press_split(&mut h, "ctrl-end");
    eprintln!("{k}; chapter {:?}", h.cx.update(|cx| reader.read(cx).epub_chapter(cx)));
    for key in ["down", "down", "pagedown", "right", "shift-right"] {
        eprintln!("KEY {}", press_split(&mut h, key));
    }
    eprintln!("MEM after keys: {}", mem());
    // Scrolling by the wheel, many small steps.
    let mut w = Vec::new();
    for _ in 0..20 {
        h.with(&view, |v, _, cx| v.scroll_by(gpui_kit::px(-60.), cx));
        w.push(timed_render(&mut h));
    }
    w.sort();
    eprintln!("SMALL SCROLLS near the end: median {:?} max {:?}", w[w.len() / 2], w.last());

    // The contents, and the Laws.
    let contents = h.cx.update(|cx| reader.read(cx).epub_contents());
    eprintln!("CONTENTS lines: {}", contents.len());
    let laws = contents.iter().position(|c| c == "Laws").expect("Laws");
    let t = Instant::now();
    h.with(&reader, |r, window, cx| r.go_to_part(laws, window, cx));
    let call = t.elapsed();
    let fr = timed_render(&mut h);
    eprintln!("GO TO LAWS: call {call:?}, frame {fr:?}; chapter {:?}", h.cx.update(|cx| reader.read(cx).epub_chapter(cx)));
    // The menu itself, opened by its button.
    let names = common::control_names(&mut h);
    eprintln!("controls: {:?}", names.iter().take(40).collect::<Vec<_>>());

    // Find.
    eprintln!("MEM before find: {}", mem());
    eprintln!("KEY {}", press_split(&mut h, "ctrl-f"));
    let mut typed = Vec::new();
    for ch in ["s", "o", "u", "l"] {
        typed.push(input_split(&mut h, ch));
    }
    let hits = h.cx.update(|cx| view.read(cx).highlights.len());
    eprintln!("FIND 'soul' keystrokes: {typed:?}; hits {hits}; selected {:?}", h.cx.update(|cx| view.read(cx).editor.selected_text()));
    eprintln!("frames with the hits: {:?}", frames(&mut h, &view, 3));
    eprintln!("next hit {}", press_split(&mut h, "enter"));
    eprintln!("MEM after soul: {}", mem());
    // Clear and type a rare word.
    let mut cleared = Vec::new();
    for _ in 0..4 {
        cleared.push(press_split(&mut h, "backspace"));
    }
    eprintln!("backspaces: {cleared:?}");
    let mut typed = Vec::new();
    for ch in ["Z", "a", "l", "m", "o", "x", "i", "s"] {
        typed.push(input_split(&mut h, ch));
    }
    let hits = h.cx.update(|cx| view.read(cx).highlights.len());
    eprintln!("FIND 'Zalmoxis' keystrokes: {typed:?}; hits {hits}; chapter {:?}", h.cx.update(|cx| reader.read(cx).epub_chapter(cx)));
    h.press("escape");
    eprintln!("MEM after finding: {}", mem());

    // Republic book VII, and the Laws book VII, quoted.
    let headings: Vec<usize> = h.cx.update(|cx| {
        view.read(cx).editor.doc.blocks.iter().enumerate().filter(|(_, b)| b.inline.text.trim() == "Book VII").map(|(i, _)| i).collect()
    });
    eprintln!("'Book VII' blocks at {headings:?}");
    let rep7 = headings[0];
    for i in rep7..rep7 + 4 {
        eprintln!("  block {i}: {:?}", h.cx.update(|cx| view.read(cx).editor.doc.blocks[i].inline.text.chars().take(160).collect::<String>()));
    }
    let den = block_index(&mut h, &view, rep7, "underground den").expect("the den");
    eprintln!("den block {den}: {:?}", h.cx.update(|cx| view.read(cx).editor.doc.blocks[den].inline.text.chars().take(300).collect::<String>()));
    select_in(&mut h, &view, den, "underground den");
    let k = press_split(&mut h, "ctrl-c");
    eprintln!("{k}: {:?}", h.cx.read_from_clipboard().and_then(|c| c.text()));
    quote(&mut h, &editor, "underground den");

    let laws7 = headings[1];
    let p = h.cx.update(|cx| (laws7 + 1..).find(|i| view.read(cx).editor.doc.blocks[*i].inline.text.split(' ').count() > 12)).unwrap();
    let words: String = h.cx.update(|cx| view.read(cx).editor.doc.blocks[p].inline.text.split(' ').skip(2).take(5).collect::<Vec<_>>().join(" "));
    select_in(&mut h, &view, p, &words);
    quote(&mut h, &editor, &words);

    // Jowett's introduction to the Republic.
    let intro = block_index(&mut h, &view, 0, "human beings living in a").unwrap();
    let words: String = h.cx.update(|cx| view.read(cx).editor.doc.blocks[intro].inline.text.split(' ').take(5).collect::<Vec<_>>().join(" "));
    select_in(&mut h, &view, intro, &words);
    quote(&mut h, &editor, &words);

    // A passage over two paragraphs, long.
    h.with(&view, |v, window, cx| {
        let a = v.editor.doc.blocks[den].id;
        let b = v.editor.doc.blocks[den + 3].id;
        v.editor.set_selection(Selection { anchor: Position { block: a, offset: 0 }, head: Position { block: b, offset: 10 } });
        v.focus_editor(window, cx);
        cx.notify();
    });
    let t = Instant::now();
    h.render();
    eprintln!("render with a 4-paragraph selection: {:?}", t.elapsed());
    eprintln!("4 paragraphs {}", press_split(&mut h, "ctrl-enter"));
    h.render();
    let marks = futures_block(h.core.book_marks(id));
    eprintln!("MARKS: {:?}", marks.iter().map(|m| (m.page, m.start, m.end, m.label.clone())).collect::<Vec<_>>());

    // Where it was left: Laws book VII, some way in.
    h.with(&reader, |r, window, cx| r.go_to_part(laws + 8, window, cx));
    h.render();
    h.with(&view, |v, _, cx| v.scroll_by(gpui_kit::px(1500.), cx));
    h.render();
    let place = h.cx.update(|cx| (reader.read(cx).epub_chapter(cx), view.read(cx).place()));
    eprintln!("LEFT AT: {place:?}");
    let core = h.core.clone();
    let (t, _) = settle_timed(&mut h, "the place to be kept", |_| futures_block(core.book(id)).page as usize == place.0.unwrap_or(0));
    let row = futures_block(h.core.book(id));
    eprintln!("KEPT: page {} place {} after {t:?}", row.page, row.place);
    eprintln!("MEM before close: {}", mem());

    let tab = TabState { kind: TabState::READING.into(), target: id.to_string(), ..TabState::default() };
    let session = cb_types::SessionState { tabs: vec![tab], library_visible: true, ..Default::default() };
    futures_block(h.core.save_session(session));
    let core = h.core.clone();
    drop(h);
    let t = Instant::now();
    let mut h = open_on(core, None);
    let ws = h.ws.clone();
    h.settle("the tab", |cx| ws.read(cx).active_screen() == Some(&Screen::Reading { id }));
    let reader = h.active::<ReaderScreen>();
    let r = reader.clone();
    let (until, longest) = settle_timed(&mut h, "the text", |cx| r.read(cx).epub_is_open());
    h.render();
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    let again = h.cx.update(|cx| (reader.read(cx).epub_chapter(cx), view.read(cx).place()));
    eprintln!("REOPENED in {:?} (text {until:?}, longest turn {longest:?}): at {again:?} (left at {place:?})", t.elapsed());
    eprintln!("MEM at the end: {}", mem());
}

/// What runs on its own after the book is shown, with and without an essay.
#[test]
#[ignore]
fn real_book_idle() {
    let mut h = quiet(Screen::Essay { doc: None });
    let _ = essay_with_text(&mut h);
    for i in 0..8 {
        std::thread::sleep(Duration::from_millis(100));
        let (p, f) = split_render(&mut h);
        eprintln!("ESSAY ALONE {i}: parked {p:?} frame {f:?}; {}", mem());
    }
    let mut h = quiet(Screen::Book);
    let ws = h.ws.clone();
    let before = h.cx.update(|cx| ws.read(cx).tabs.len());
    let which = match std::env::var("CB_SMALL") {
        Ok(_) => {
            let file = std::env::temp_dir().join(format!("cb-real-small-{}.epub", std::process::id()));
            std::fs::write(&file, cb_epub::made::republic()).unwrap();
            file
        }
        Err(_) => PathBuf::from(path()),
    };
    eprintln!("BOOK ALONE file {which:?}");
    h.with(&ws, |ws, window, cx| ws.read_pdf(which, window, cx));
    let (tab, longest) = settle_timed(&mut h, "the book's tab", |cx| ws.read(cx).tabs.len() > before);
    let reader = h.active::<ReaderScreen>();
    let r = reader.clone();
    settle_timed(&mut h, "the text", |cx| r.read(cx).epub_is_open());
    eprintln!("BOOK ALONE open {tab:?} longest {longest:?}; {}", mem());
    let ids = |h: &mut H| {
        let ws = h.ws.clone();
        let reader = h.active::<ReaderScreen>();
        h.cx.update(|cx| (ws.read(cx).tabs.len(), reader.entity_id(), reader.read(cx).epub_text().map(|v| v.entity_id())))
    };
    let first_ids = ids(&mut h);
    eprintln!("BOOK ALONE ids at open (tabs, reader, view): {first_ids:?}");
    for i in 0..10 {
        let m0 = mem();
        std::thread::sleep(Duration::from_millis(100));
        let m1 = mem();
        let t = Instant::now();
        h.cx.run_until_parked();
        let p = t.elapsed();
        let m2 = mem();
        let t = Instant::now();
        let any = h.any();
        h.cx.update_window(any, |_, window, cx| window.render_frame(cx)).unwrap();
        let f = t.elapsed();
        eprintln!("BOOK ALONE {i}: before sleep [{m0}] after sleep [{m1}] parked {p:?} [{m2}] frame {f:?} [{}]", mem());
    }
    eprintln!("BOOK ALONE ids after idle (tabs, reader, view): {:?}", ids(&mut h));
}

/// A long selection (the whole Republic) copied and quoted; and the invisible joiners of the text.
#[test]
#[ignore]
fn real_book_big_selection() {
    let mut h = quiet(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let ws = h.ws.clone();
    let before = h.cx.update(|cx| ws.read(cx).tabs.len());
    h.with(&ws, |ws, window, cx| ws.read_pdf(PathBuf::from(path()), window, cx));
    settle_timed(&mut h, "the book's tab", |cx| ws.read(cx).tabs.len() > before);
    let reader = h.active::<ReaderScreen>();
    let r = reader.clone();
    settle_timed(&mut h, "the text", |cx| r.read(cx).epub_is_open());
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    let (feff, wj, blocks_with) = h.cx.update(|cx| {
        let b = &view.read(cx).editor.doc.blocks;
        let feff: usize = b.iter().map(|b| b.inline.text.matches('\u{feff}').count()).sum();
        let wj: usize = b.iter().map(|b| b.inline.text.matches('\u{2060}').count()).sum();
        let with = b.iter().filter(|b| b.inline.text.contains(['\u{feff}', '\u{2060}'])).count();
        (feff, wj, with)
    });
    eprintln!("INVISIBLE: U+FEFF {feff}, U+2060 {wj}, paragraphs with one {blocks_with}");
    // From the Republic's heading to the Timaeus' heading.
    let (from, to) = h.cx.update(|cx| {
        let b = &view.read(cx).editor.doc.blocks;
        let from = b.iter().position(|b| b.inline.text == "Republic").unwrap();
        let to = b.iter().position(|b| b.inline.text == "Timaeus").unwrap();
        (from, to - 1)
    });
    h.with(&view, |v, window, cx| {
        let a = v.editor.doc.blocks[from].id;
        let last = &v.editor.doc.blocks[to];
        let (b, len) = (last.id, last.inline.len());
        v.editor.set_selection(Selection { anchor: Position { block: a, offset: 0 }, head: Position { block: b, offset: len } });
        v.focus_editor(window, cx);
        cx.notify();
    });
    let t = Instant::now();
    h.render();
    eprintln!("BIG SELECTION ({} paragraphs) render {:?}", to - from + 1, t.elapsed());
    eprintln!("BIG ctrl-c {}", press_split(&mut h, "ctrl-c"));
    let copied = h.cx.read_from_clipboard().and_then(|c| c.text()).map(|t| t.len());
    eprintln!("BIG copied bytes {copied:?}");
    eprintln!("BIG ctrl-enter {}", press_split(&mut h, "ctrl-enter"));
    let e = editor.clone();
    let (all, longest) = settle_timed(&mut h, "the quotation", |cx| e.read(cx).save_markdown().len() > 1_000_000);
    eprintln!("BIG quote in essay after {all:?} (longest turn {longest:?}); essay bytes {}", h.cx.update(|cx| editor.read(cx).save_markdown().len()));
    eprintln!("BIG frames after: {:?}", frames(&mut h, &view, 3));
    let id = h.cx.update(|cx| reader.read(cx).id);
    let marks = futures_block(h.core.book_marks(id));
    eprintln!("BIG marks: {:?}", marks.iter().map(|m| (m.page, m.start, m.end, m.words.len(), m.label.clone())).collect::<Vec<_>>());
}

/// Where the memory goes when the book is opened: the memory after each task that changed it much, one task at a time,
/// and after the parts the reader is made of, done alone. (With FakeCore's scripted question, 2 s after it starts, the
/// test's scheduler wrote down where the question came from, with the names of the test's code read in: some 600 MB,
/// which looked like the book's. `quiet` leaves the question out.)
#[test]
#[ignore]
fn real_book_memory() {
    let mut h = quiet(Screen::Book);
    eprintln!("MEM at start: {}", mem());
    let t = Instant::now();
    let book = cb_epub::open(std::path::Path::new(&path())).expect("the book");
    eprintln!("MEM after cb_epub::open alone ({:?}): {}", t.elapsed(), mem());
    let mut md = String::new();
    for c in &book.chapters {
        for b in &c.blocks {
            md.push_str(&b.text());
            md.push_str("\n\n");
        }
    }
    let parsed = cb_richtext::Editor::from_markdown(&md);
    eprintln!("MEM with the parsed text too ({} bytes, {} blocks): {}", md.len(), parsed.doc.blocks.len(), mem());
    drop((parsed, md, book));
    eprintln!("MEM after dropping them: {}", mem());

    let ws = h.ws.clone();
    let before = h.cx.update(|cx| ws.read(cx).tabs.len());
    let opened = Instant::now();
    h.with(&ws, |ws, window, cx| ws.read_pdf(PathBuf::from(path()), window, cx));
    let mut reader: Option<Entity<ReaderScreen>> = None;
    let mut shown = false;
    let mut last = mem_mb();
    for round in 0..80 {
        if round % 10 == 0 {
            eprintln!("ROUND {round} at {:?}: {}", opened.elapsed(), mem());
        }
        loop {
            let step = Instant::now();
            if !h.cx.executor().tick() {
                break;
            }
            let took = step.elapsed();
            if reader.is_none() && h.cx.update(|cx| ws.read(cx).tabs.len() > before) {
                reader = Some(h.active::<ReaderScreen>());
            }
            let now = mem_mb();
            if now.abs_diff(last) > 8 || took > Duration::from_millis(50) {
                eprintln!("TASK at {:?} (round {round}) took {took:?}: {last} MB -> {now} MB", opened.elapsed());
            }
            last = now;
        }
        if !shown && reader.as_ref().is_some_and(|r| h.cx.update(|cx| r.read(cx).epub_is_open())) {
            shown = true;
            eprintln!("SHOWN at {:?}: {}", opened.elapsed(), mem());
        }
        if shown {
            let t = Instant::now();
            h.render();
            let now = mem_mb();
            if now.abs_diff(last) > 8 {
                eprintln!("FRAME at {:?} (round {round}) took {:?}: {last} MB -> {now} MB", opened.elapsed(), t.elapsed());
            }
            last = now;
        }
        // The clock moved on runs what was waiting for it: in steps small enough to tell what it was.
        for _ in 0..10 {
            let t = Instant::now();
            h.cx.executor().advance_clock(Duration::from_millis(10));
            let now = mem_mb();
            if now.abs_diff(last) > 8 || t.elapsed() > Duration::from_millis(50) {
                eprintln!("CLOCK at {:?} (round {round}) took {:?}: {last} MB -> {now} MB", opened.elapsed(), t.elapsed());
            }
            last = now;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    eprintln!("MEM at the end: {}", mem());
}

/// The working set in MB (0 where it is not measured).
fn mem_mb() -> usize {
    let m = mem();
    m.strip_prefix("ws ").and_then(|s| s.split(' ').next()).and_then(|s| s.parse().ok()).unwrap_or_default()
}

/// Find in a long book, from a place far into it: the first letters typed have thousands of places before the
/// reader's, and Find stays where one reads, and goes back from there.
#[test]
#[ignore]
fn real_book_find() {
    let mut h = quiet(Screen::Book);
    let ws = h.ws.clone();
    let before = h.cx.update(|cx| ws.read(cx).tabs.len());
    h.with(&ws, |ws, window, cx| ws.read_pdf(PathBuf::from(path()), window, cx));
    settle_timed(&mut h, "the book's tab", |cx| ws.read(cx).tabs.len() > before);
    let reader = h.active::<ReaderScreen>();
    let r = reader.clone();
    settle_timed(&mut h, "the text", |cx| r.read(cx).epub_is_open());
    h.render();
    let view = h.cx.update(|cx| reader.read(cx).epub_text()).expect("the text");
    let laws = h.cx.update(|cx| reader.read(cx).epub_contents()).iter().position(|c| c == "Laws").expect("Laws");
    h.with(&reader, |r, window, cx| r.go_to_part(laws, window, cx));
    h.render();
    let chapter = h.cx.update(|cx| reader.read(cx).epub_chapter(cx)).expect("a chapter");
    // The chosen place: its paragraph, where it begins in it, and its words.
    let chosen = |h: &mut H| {
        h.cx.update(|cx| {
            let v = view.read(cx);
            let s = v.editor.selection();
            let ix = v.editor.doc.blocks.iter().position(|b| b.id == s.anchor.block).expect("a paragraph");
            (ix, s.anchor.offset.min(s.head.offset), v.editor.selected_text())
        })
    };
    h.press("ctrl-f");
    for typed in ["s", "th"] {
        h.press("ctrl-a");
        common::type_text(&mut h, typed);
        let v = view.clone();
        let (took, _) = settle_timed(&mut h, "found", |cx| {
            !v.read(cx).highlights.is_empty() && v.read(cx).editor.selected_text().eq_ignore_ascii_case(typed)
        });
        let (ix, at, words) = chosen(&mut h);
        let lit = h.cx.update(|cx| view.read(cx).highlights.len());
        let now = h.cx.update(|cx| reader.read(cx).epub_chapter(cx));
        eprintln!("FIND {typed:?} after {took:?}: {lit} lit, chose {words:?} at {at} of paragraph {ix}; the window at chapter {now:?} (was {chapter})");
        assert!(now >= Some(chapter), "Find stays where one reads");
    }
    // Back from the first place found: the one before it, looked for again.
    let first = chosen(&mut h);
    h.press("shift-enter");
    let v = view.clone();
    let was = (first.0, first.1);
    let (took, _) = settle_timed(&mut h, "the place before", |cx| {
        let v = v.read(cx);
        let s = v.editor.selection();
        v.editor.doc.blocks.iter().position(|b| b.id == s.anchor.block).is_some_and(|ix| (ix, s.anchor.offset.min(s.head.offset)) != was)
    });
    let back = chosen(&mut h);
    eprintln!("BACK after {took:?} from {first:?} to {back:?}; window at chapter {:?}", h.cx.update(|cx| reader.read(cx).epub_chapter(cx)));
    assert!((back.0, back.1) < (first.0, first.1), "the one before");
    assert!(back.0 + 50 > first.0, "just before, not far back");
    // Where one reads is kept, not the beginning of the book.
    for _ in 0..30 {
        h.cx.executor().advance_clock(Duration::from_millis(100));
        h.cx.run_until_parked();
    }
    let id = h.cx.update(|cx| reader.read(cx).id);
    let row = futures_block(h.core.book(id));
    eprintln!("KEPT chapter {} place {}", row.page, row.place);
    assert!(row.page as usize + 1 >= chapter, "kept near where one reads");
}
