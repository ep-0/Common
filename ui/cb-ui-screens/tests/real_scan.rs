//! A trial of the reader on a real scanned book. CB_REAL_SCAN names the archive's PDF (pictures with a hidden text
//! layer); CB_REAL_OUT the folder where the cb-pdf trial wrote a picture-only PDF of 12 of its pages. Ignored.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cb_ui_kit::Screen;
use cb_ui_screens::ReaderScreen;
use common::{H, essay_with_text, open};
use gpui_kit::{Entity, Modifiers, MouseButton, VisualTestContext, point, px};

fn book(h: &mut H, path: PathBuf) -> Entity<ReaderScreen> {
    let ws = h.ws.clone();
    h.with(&ws, |ws, window, cx| ws.read_pdf(path, window, cx));
    h.settle("the book's tab", |cx| ws.read(cx).active_screen().is_some_and(|s| matches!(s, Screen::Reading { .. })));
    let book = h.active::<ReaderScreen>();
    h.settle("the pages", |cx| book.read(cx).is_open() || book.read(cx).problem.is_some());
    h.render();
    book
}

/// Draws until the words of the page are there; false if they never come.
fn words_of(h: &mut H, book: &Entity<ReaderScreen>, page: usize, most: Duration) -> bool {
    let t = Instant::now();
    while t.elapsed() < most {
        h.render();
        if h.cx.update(|cx| book.read(cx).has_words(page)) {
            return true;
        }
        h.cx.executor().advance_clock(Duration::from_millis(50));
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// Scrolls so that this place of the page (points) stands 150 pixels below the top of the view; then where it is in the
/// window.
fn bring(h: &mut H, book: &Entity<ReaderScreen>, page: usize, y: f32) {
    let r = book.clone();
    h.with(&r, |b, _, _| {
        let (_, top, k) = b.where_is(page);
        b.scroll.set_offset(point(px(0.), px(-(top + y * k - 150.).max(0.))));
    });
    h.render();
    h.render();
}

fn at(h: &mut H, book: &Entity<ReaderScreen>, page: usize, x: f32, y: f32) -> gpui_kit::Point<gpui_kit::Pixels> {
    h.cx.update(|cx| {
        let b = book.read(cx);
        let (left, top, k) = b.where_is(page);
        b.scroll.bounds().origin + b.scroll.offset() + point(px(left + x * k), px(top + y * k))
    })
}

fn drag(h: &mut H, from: gpui_kit::Point<gpui_kit::Pixels>, to: gpui_kit::Point<gpui_kit::Pixels>) {
    let mut vcx = VisualTestContext::from_window(h.any(), &h.cx);
    let none = Modifiers::default();
    vcx.simulate_mouse_move(from, None, none);
    vcx.simulate_mouse_down(from, MouseButton::Left, none);
    vcx.simulate_mouse_move(to, MouseButton::Left, none);
    vcx.simulate_mouse_up(to, MouseButton::Left, none);
    h.render();
    h.render();
}

/// Selects from one box (left, top, right, bottom in points) to another and quotes it; the essay's quotations after.
fn quote(
    h: &mut H,
    book: &Entity<ReaderScreen>,
    editor: &Entity<cb_ui_richtext::RichTextView>,
    page: usize,
    from: [f32; 4],
    to: [f32; 4],
    expect: &str,
) -> String {
    bring(h, book, page, from[1]);
    let (a, b) = (at(h, book, page, from[0] + 0.4, (from[1] + from[3]) / 2.), at(h, book, page, to[2] - 0.4, (to[1] + to[3]) / 2.));
    let bounds = h.cx.update(|cx| book.read(cx).scroll.bounds());
    eprintln!("  drag {a:?} -> {b:?} in {bounds:?}");
    drag(h, a, b);
    let selected = h.cx.update(|cx| book.read(cx).selected.clone());
    eprintln!("  selected: {selected:?}");
    h.press("ctrl-enter");
    let e = editor.clone();
    let wanted = expect.to_owned();
    let mut got = false;
    for _ in 0..300 {
        h.render();
        if h.cx.update(|cx| e.read(cx).save_markdown().contains(&wanted)) {
            got = true;
            break;
        }
        h.cx.executor().advance_clock(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(5));
    }
    let text = h.cx.update(|cx| editor.read(cx).save_markdown());
    let from = text.find('“').unwrap_or(text.len().saturating_sub(600));
    let shown = text[from..].to_owned();
    eprintln!("  quoted ({}): {shown}", if got { "found" } else { "NOT FOUND" });
    shown
}

/// A page's words as the reader kept them: (word, box in points), line by line.
fn kept_lines(folder: &Path, page: usize) -> Vec<Vec<(String, [f32; 4])>> {
    let Some(file) = std::fs::read_dir(folder).ok().and_then(|d| d.flatten().map(|d| d.path().join(format!("{page}.txt"))).find(|p| p.exists()))
    else {
        return Vec::new();
    };
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut lines = vec![Vec::new()];
    for row in text.lines().skip(1) {
        if row.is_empty() {
            lines.push(Vec::new());
            continue;
        }
        let p: Vec<&str> = row.splitn(5, '\t').collect();
        let n = |i: usize| p[i].parse::<f32>().unwrap_or(0.);
        lines.last_mut().expect("a line").push((p[4].to_owned(), [n(0), n(1), n(2), n(3)]));
    }
    lines.retain(|l| !l.is_empty());
    lines
}

fn find_and_wait(h: &mut H, reader: &Entity<ReaderScreen>, word: &str, page: usize, most: Duration) -> Option<Duration> {
    h.press("ctrl-f");
    common::type_text(h, word);
    let t = Instant::now();
    while t.elapsed() < most {
        h.render();
        if h.cx.update(|cx| reader.read(cx).found_on(page)) {
            let took = t.elapsed();
            h.press("escape");
            return Some(took);
        }
        h.cx.executor().advance_clock(Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(10));
    }
    h.press("escape");
    None
}

#[cfg(windows)]
#[test]
#[ignore]
fn real_picture_only_pages() {
    let out = PathBuf::from(std::env::var("CB_REAL_OUT").expect("CB_REAL_OUT"));
    let path = out.join("taylor-pictures.pdf");
    assert!(path.exists(), "the cb-pdf trial writes it first");
    let kept = out.join("cache");
    let _ = std::fs::remove_dir_all(&kept);
    cb_ui_screens::reader::keep_read_pages_in(kept.clone());
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let started = Instant::now();
    let reader = book(&mut h, path.clone());
    eprintln!("PIC: open {:?}", started.elapsed());
    let first = words_of(&mut h, &reader, 0, Duration::from_secs(60));
    eprintln!("PIC: page 0 words {first} after {:?}", started.elapsed());
    // The first page of the translation ("All mankind have an instinctive desire of knowl- 980a 21. edge.").
    let r = reader.clone();
    h.with(&r, |b, _, cx| b.go_to(2, cx));
    let t = Instant::now();
    let second = words_of(&mut h, &reader, 2, Duration::from_secs(60));
    eprintln!("PIC: page 2 words {second} {:?} after going there", t.elapsed());
    let lines = kept_lines(&kept, 2);
    for line in &lines {
        let (a, b) = (line[0].1, line[line.len() - 1].1);
        eprintln!("  kept line x {:.0}..{:.0} y {:.0}..{:.0}: {}", a[0], b[2], a[1], a[3], line.iter().map(|w| w.0.as_str()).collect::<Vec<_>>().join(" "));
    }
    let word = |w: &str| lines.iter().flatten().find(|x| x.0 == w).map(|x| x.1);
    if let (Some(a), Some(b)) = (word("All"), word("edge.")) {
        eprintln!("PIC QUOTE 1 (All mankind ... knowl- / edge.):");
        quote(&mut h, &reader, &editor, 2, a, b, "mankind");
    }
    if let (Some(a), Some(b)) = (word("Hence"), word("which")) {
        eprintln!("PIC QUOTE 2 (Hence ... which):");
        quote(&mut h, &reader, &editor, 2, a, b, "Hence");
    }
    // "inanimate" is on the sixth page (70 in the book).
    let found = find_and_wait(&mut h, &reader, "inanimate", 5, Duration::from_secs(120));
    eprintln!("PIC: FIND 'inanimate' on page 5: {found:?}");
    let files: Vec<String> = std::fs::read_dir(&kept)
        .map(|d| d.flatten().flat_map(|d| std::fs::read_dir(d.path())).flatten().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    eprintln!("PIC: kept {} files: {files:?}; all read after {:?}", files.len(), started.elapsed());
}

#[cfg(windows)]
#[test]
#[ignore]
fn real_archive_pdf() {
    let path = PathBuf::from(std::env::var("CB_REAL_SCAN").expect("CB_REAL_SCAN"));
    let mine = cb_pdf::Book::open(&path).expect("it opens");
    let mut h = open(Screen::Essay { doc: None });
    let (_, editor) = essay_with_text(&mut h);
    let started = Instant::now();
    let reader = book(&mut h, path.clone());
    eprintln!("ARC: open {:?}; problem {:?}", started.elapsed(), h.cx.update(|cx| reader.read(cx).problem.clone()));
    let ws = h.ws.clone();
    let title = h.cx.update(|cx| {
        let ws = ws.read(cx);
        ws.tabs[ws.active.unwrap_or(0)].title.to_string()
    });
    eprintln!("ARC: tab title {title:?}");
    // The cover and the leaves before the title have no words of their own: are they read?
    let cover = words_of(&mut h, &reader, 0, Duration::from_secs(20));
    eprintln!("ARC: cover has words {cover} after {:?}", started.elapsed());
    let page = 74;
    let r = reader.clone();
    h.with(&r, |b, _, cx| b.go_to(page, cx));
    let t = Instant::now();
    let has = words_of(&mut h, &reader, page, Duration::from_secs(30));
    eprintln!("ARC: page {page} words {has} after {:?}", t.elapsed());
    let text = mine.text(page);
    let place = |at: usize| text.chars.iter().find(|c| c.at == at).map(|c| [c.x0, c.y0, c.x1, c.y1]);
    if let (Some(a), Some(b)) = (text.text.find("All mankind"), text.text.find("edge.")) {
        eprintln!("ARC QUOTE 1 (All mankind ... knowl / edge.):");
        if let (Some(from), Some(to)) = (place(a), place(b + 4)) {
            quote(&mut h, &reader, &editor, page, from, to, "mankind");
        }
    }
    if let (Some(a), Some(b)) = (text.text.find("Hence the"), text.text.find("those which")) {
        eprintln!("ARC QUOTE 2 (Hence ... intelli / 67 / gent ... which):");
        if let (Some(from), Some(to)) = (place(a), place(b + 10)) {
            quote(&mut h, &reader, &editor, page, from, to, "Hence");
        }
    }
    let found = find_and_wait(&mut h, &reader, "Thales", 42, Duration::from_secs(60));
    eprintln!("ARC: FIND 'Thales' on page 42: {found:?}");
}
