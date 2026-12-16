//! Adversarial performance review of the rich-text probe (release, real DirectWrite shaping,
//! TestPlatform window: no rasterization to a swap chain, no GPU submission).
//!
//!   cargo test --release --test perf_review -- --ignored --nocapture --test-threads 1
//!
//! Unlike `view.rs::perf_long_document_directwrite` (3,000 identical ~30-word paragraphs), this
//! uses a realistic 50k-word essay (paragraphs of 70..240 words with bold/italic runs, headings,
//! lists, quotes) plus a worst-case document with one 2,000-word and one 5,000-word paragraph.
//! Keystroke timings measure ONE dispatch + ONE frame (keystroke-to-frame), not two frames.

#![cfg(windows)]

use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, FocusHandle, Focusable as _, Keystroke, TestAppContext, WindowHandle, px, size,
};
use richtext_probe::doc::{Position, Selection, markdown};
use richtext_probe::view::{self, RichTextView, ScrollAnchor, keymap};

const WORDS: &[&str] = &[
    "the", "commonplace", "book", "gathers", "what", "we", "read", "and", "make", "of", "it", "one", "careful",
    "paragraph", "at", "a", "time", "with", "quotations", "notes", "second", "thoughts", "kept", "close", "hand",
    "for", "writing", "memory", "marginalia", "essay", "argument", "evidence", "reading", "Montaigne", "Seneca",
    "letters", "friendship", "attention", "habit", "copying", "index", "heading", "passage", "reflection",
    "unremarkable", "consequently", "nevertheless", "in", "to", "is", "was", "that", "this", "by",
];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

fn para(rng: &mut Rng, words: usize) -> String {
    let mut s = String::new();
    for i in 0..words {
        let w = WORDS[rng.next() % WORDS.len()];
        if i > 0 {
            s.push(' ');
        }
        let r = rng.next() % 100;
        if r < 2 {
            s.push_str("**");
            s.push_str(w);
            s.push_str("**");
        } else if r < 4 {
            s.push('*');
            s.push_str(w);
            s.push('*');
        } else {
            s.push_str(w);
        }
        if i % 14 == 13 && i + 1 < words {
            s.push(if i % 28 == 27 { '.' } else { ',' });
        }
    }
    s.push('.');
    s
}

/// ~50k words: title, a heading every 8 paragraphs, paragraphs of 70..240 words, a 5-item list
/// every 20 paragraphs and a quote every 15.
fn realistic_essay(target_words: usize) -> String {
    let lens = [70, 110, 150, 190, 240, 130, 90, 170];
    let mut rng = Rng(7);
    let mut md = String::from("# A Long Essay on Commonplace Books\n\n");
    let mut words = 6;
    let mut p = 0usize;
    while words < target_words {
        if p % 8 == 0 {
            md.push_str(&format!("## Section {}\n\n", p / 8 + 1));
            words += 2;
        }
        if p % 20 == 19 {
            for _ in 0..5 {
                md.push_str("- ");
                md.push_str(&para(&mut rng, 12));
                md.push('\n');
                words += 12;
            }
            md.push('\n');
        }
        if p % 15 == 14 {
            md.push_str("> ");
            md.push_str(&para(&mut rng, 40));
            md.push_str("\n\n");
            words += 40;
        }
        let n = lens[p % lens.len()];
        md.push_str(&para(&mut rng, n));
        md.push_str("\n\n");
        words += n;
        p += 1;
    }
    md
}

struct T {
    cx: TestAppContext,
    win: WindowHandle<RichTextView>,
}

impl T {
    fn open(md: &str) -> (T, Duration) {
        let text_system = gpui_platform::current_platform(false).text_system();
        let mut cx = TestAppContext::build_with_text_system(gpui_kit::TestDispatcher::new(0), None, text_system);
        cx.update(|cx| cx.bind_keys(keymap()));
        let md = md.to_string();
        let t0 = Instant::now();
        let win = cx.open_window(size(px(800.), px(900.)), move |window, cx| RichTextView::new(&md, window, cx));
        let focus: FocusHandle = win.update(&mut cx, |v, _, cx| v.focus_handle(cx)).unwrap();
        cx.update_window(win.into(), |_, window, cx| {
            window.focus(&focus, cx);
            window.render_frame(cx);
        })
        .unwrap();
        let open = t0.elapsed();
        (T { cx, win }, open)
    }

    fn frame(&mut self) -> Duration {
        self.cx
            .update_window(self.win.into(), |_, window, cx| {
                let t0 = Instant::now();
                window.render_frame(cx);
                t0.elapsed()
            })
            .unwrap()
    }

    /// One typed character: platform keystroke dispatch (no binding -> input handler) + ONE frame.
    fn key(&mut self, ch: &str) -> Duration {
        self.cx
            .update_window(self.win.into(), |_, window, cx| {
                window.render_frame(cx);
                let mut k = Keystroke::parse_with_os(ch, cx.platform_info().os).unwrap();
                k.key_char = Some(ch.to_string());
                let t0 = Instant::now();
                window.dispatch_keystroke(k, cx);
                window.render_frame(cx);
                t0.elapsed()
            })
            .unwrap()
    }

    /// One bound chord (keymap -> action) + ONE frame.
    fn chord(&mut self, chord: &str) -> Duration {
        self.cx
            .update_window(self.win.into(), |_, window, cx| {
                window.render_frame(cx);
                let k = Keystroke::parse_with_os(chord, cx.platform_info().os).unwrap();
                let t0 = Instant::now();
                window.dispatch_keystroke(k, cx);
                window.render_frame(cx);
                t0.elapsed()
            })
            .unwrap()
    }

    /// Run `f` on the view, then ONE frame; time both.
    fn update_frame(&mut self, f: impl FnOnce(&mut RichTextView, &mut gpui_kit::Context<RichTextView>)) -> Duration {
        let ent = self.win.update(&mut self.cx, |_, _, cx| cx.entity()).unwrap();
        self.cx
            .update_window(self.win.into(), |_, window, cx| {
                let t0 = Instant::now();
                ent.update(cx, |v, cx| f(v, cx));
                window.render_frame(cx);
                t0.elapsed()
            })
            .unwrap()
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut RichTextView) -> R) -> R {
        self.win.update(&mut self.cx, |v, _, _| f(v)).unwrap()
    }

    fn caret_to(&mut self, ix: usize, offset: Option<usize>) {
        self.with(|v| {
            let b = &v.editor.doc.blocks[ix];
            let off = offset.unwrap_or(b.inline.text.len()).min(b.inline.text.len());
            let id = b.id;
            v.editor.set_selection(Selection::caret(Position { block: id, offset: off }));
            v.shared.borrow_mut().autoscroll = true;
        });
        self.frame();
        self.frame();
    }

    fn shaped(&mut self) -> usize {
        self.with(|v| v.shared.borrow().shaped)
    }
}

fn st(mut v: Vec<Duration>) -> String {
    v.sort();
    let n = v.len();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    format!(
        "median {:.3} ms  p95 {:.3} ms  max {:.3} ms  (n={n})",
        ms(v[n / 2]),
        ms(v[(n * 95 / 100).min(n - 1)]),
        ms(v[n - 1])
    )
}

fn set_anchor(t: &mut T, ix: usize, offset: f32) {
    t.with(|v| {
        let id = v.editor.doc.blocks[ix].id;
        v.shared.borrow_mut().scroll = Some(ScrollAnchor { block: id, offset: px(offset) });
    });
    t.frame();
}

fn words_of(md: &str) -> usize {
    md.split_whitespace().count()
}

#[test]
#[ignore]
fn perf_realistic_50k_essay() {
    let md = realistic_essay(50_000);
    let words = words_of(&md);
    let t0 = Instant::now();
    let doc = markdown::parse(&md);
    let parse = t0.elapsed();
    let nblocks = doc.blocks.len();
    let t0 = Instant::now();
    let saved = markdown::serialize(&doc);
    let ser = t0.elapsed();
    assert_eq!(saved, md, "clean round trip");
    let (mut t, open) = T::open(&md);
    eprintln!("\n=== realistic essay: {words} words, {nblocks} blocks, {} bytes ===", md.len());
    eprintln!("parse {parse:?}  serialize(clean) {ser:?}  open+first frame {open:?}  shaped {}", t.shaped());

    // Idle frame (blink / unrelated notify): full re-render of the view, all layouts cached.
    let idle: Vec<_> = (0..60).map(|_| t.frame()).collect();
    eprintln!("idle frame (cached layouts, top of doc)          {}", st(idle));

    // Keystrokes in a typical ~150-word paragraph mid-document.
    let mid = t.with(|v| {
        let blocks = &v.editor.doc.blocks;
        (blocks.len() / 2..blocks.len()).find(|&i| blocks[i].inline.text.split(' ').count() >= 145).unwrap()
    });
    let mid_words = t.with(|v| v.editor.doc.blocks[mid].inline.text.split(' ').count());
    t.caret_to(mid, Some(40));
    let ks: Vec<_> = (0..120).map(|i| t.key(if i % 6 == 5 { " " } else { "e" })).collect();
    eprintln!("keystroke->frame, {mid_words}-word paragraph (mid doc) {}", st(ks));
    t.caret_to(mid, None);
    let ks: Vec<_> = (0..60).map(|_| t.key("e")).collect();
    eprintln!("keystroke->frame, end of that paragraph        {}", st(ks));
    let bs: Vec<_> = (0..60).map(|_| t.chord("backspace")).collect();
    eprintln!("backspace->frame                                {}", st(bs));
    let en: Vec<_> = (0..20)
        .map(|_| {
            let d = t.chord("enter");
            t.chord("backspace");
            d
        })
        .collect();
    eprintln!("enter(split)->frame                             {}", st(en));
    let bold: Vec<_> = (0..20).map(|_| t.chord("ctrl-b")).collect();
    eprintln!("ctrl+b (pending style)->frame                   {}", st(bold));
    let down: Vec<_> = (0..60).map(|i| t.chord(if i % 2 == 0 { "down" } else { "up" })).collect();
    eprintln!("arrow down/up->frame                            {}", st(down));

    // Resize and zoom with the caret paragraph on screen (every visible block re-wraps).
    t.caret_to(mid, Some(0));
    let rs: Vec<_> = (0..40)
        .map(|i| {
            t.update_frame(|v, cx| {
                v.typography.measure = if i % 2 == 0 { 640.0 } else { 680.0 } + (i as f32) * 0.25;
                cx.notify();
            })
        })
        .collect();
    eprintln!("resize (new column width every frame)          {}", st(rs));
    let zm: Vec<_> = (0..10).map(|i| t.chord(if i % 2 == 0 { "ctrl-=" } else { "ctrl--" })).collect();
    eprintln!("zoom in/out->frame (incl. glyph raster)        {}", st(zm));

    // Wheel scrolling from the top: 3 lines (~78 px) per notch, newly exposed blocks shaped
    // during the frame; then page scrolling; then back over cached layouts.
    set_anchor(&mut t, 0, 0.);
    let s0 = t.shaped();
    let wheel: Vec<_> = (0..300).map(|_| t.update_frame(|v, cx| v.scroll_by(px(78.), cx))).collect();
    eprintln!("wheel scroll 78 px/frame (cold blocks)         {}  shaped {}", st(wheel), t.shaped() - s0);
    let s0 = t.shaped();
    let page: Vec<_> = (0..60).map(|_| t.update_frame(|v, cx| v.scroll_by(px(880.), cx))).collect();
    let at = t.with(|v| v.shared.borrow().visible.last().map(|p| p.ix));
    eprintln!("page scroll 880 px/frame (cold blocks)         {}  shaped {}  last visible {at:?}", st(page), t.shaped() - s0);
    let back: Vec<_> = (0..60).map(|_| t.update_frame(|v, cx| v.scroll_by(px(-880.), cx))).collect();
    eprintln!("page scroll back (cached layouts)              {}", st(back));

    // Scrolling past the end: the probe has no bottom clamp.
    set_anchor(&mut t, nblocks - 1, 0.);
    t.update_frame(|v, cx| v.scroll_by(px(5000.), cx));
    let vis = t.with(|v| v.shared.borrow().visible.iter().filter(|p| p.ix + 1 == nblocks).count());
    let off = t.with(|v| v.shared.borrow().scroll.unwrap().offset);
    eprintln!("after scrolling 5000 px past the last block: anchor offset {off:?}, last block placed {vis}");

    // Cold jumps in fresh windows. (a) What the probe does for a large offset with no height
    // estimates: the anchor walk lays out every block it crosses, in ONE frame. (b) What a
    // sum-tree/estimate scrollbar does: jump straight to the target block.
    let (mut f, _) = T::open(&md);
    let s0 = f.shaped();
    let jump = f.update_frame(|v, cx| {
        let first = v.editor.doc.blocks[0].id;
        v.shared.borrow_mut().scroll = Some(ScrollAnchor { block: first, offset: px(80_000.) });
        cx.notify();
    });
    let (landed, nshaped) = (f.with(|v| v.shared.borrow().visible[1].ix), f.shaped() - s0);
    eprintln!("cold jump by 80,000 px, no estimates: ONE frame {jump:?}, shaped {nshaped} blocks, landed at block {landed}");
    drop(f);
    let (mut f, _) = T::open(&md);
    let s0 = f.shaped();
    let target = nblocks * 3 / 4;
    let jump = f.update_frame(|v, cx| {
        let id = v.editor.doc.blocks[target].id;
        v.shared.borrow_mut().scroll = Some(ScrollAnchor { block: id, offset: px(0.) });
        cx.notify();
    });
    eprintln!("cold jump to block {target} (estimate-based):    ONE frame {jump:?}, shaped {} blocks", f.shaped() - s0);
    drop(f);

    // Shaping throughput without gpui cache hits: an unused zoom changes every font size, so
    // both the unwrapped and the wrapped LineLayoutCache entries miss.
    let (all, words_shaped, worst) = t
        .win
        .update(&mut t.cx, |v, window, _| {
            let mut ty = v.typography.clone();
            ty.zoom = 1.0137;
            let width = px(680. * 1.0137);
            let mut worst = (Duration::ZERO, 0usize);
            let t0 = Instant::now();
            let mut w = 0;
            for b in &v.editor.doc.blocks {
                let s = Instant::now();
                let _ = view::layout::layout_block(b, width, &ty, &v.palette, window);
                let d = s.elapsed();
                let bw = b.inline.text.split(' ').count();
                if d > worst.0 {
                    worst = (d, bw);
                }
                w += bw;
            }
            (t0.elapsed(), w, worst)
        })
        .unwrap();
    eprintln!(
        "shape ALL {nblocks} blocks, cache-cold: {all:?} = {:.2} us/word; slowest block {:?} ({} words)",
        all.as_secs_f64() * 1e6 / words_shaped as f64,
        worst.0,
        worst.1
    );

    // Per-paragraph-length shaping cost, split into DirectWrite shaping (layout_line, unwrapped)
    // and gpui's wrap computation (shape_text with a wrap width; unwrapped layout already cached).
    t.win
        .update(&mut t.cx, |_, window, _| {
            let mut rng = Rng(99);
            for n in [50usize, 150, 300, 1000, 2000, 5000] {
                let text: gpui_kit::SharedString = para(&mut rng, n).replace('*', "").into();
                let mut shape = Vec::new();
                let mut wrap = Vec::new();
                for k in 0..7 {
                    let size = px(17.0 + 0.001 * (k as f32 + 1.0) + 0.0001 * n as f32);
                    let run = gpui_kit::TextRun {
                        len: text.len(),
                        font: gpui_kit::font("Georgia"),
                        color: gpui_kit::black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let ts = window.text_system();
                    let t0 = Instant::now();
                    let _l = ts.layout_line(&text, size, std::slice::from_ref(&run), None);
                    shape.push(t0.elapsed());
                    let t0 = Instant::now();
                    let _w = ts.shape_text(text.clone(), size, std::slice::from_ref(&run), Some(px(680.)), None);
                    wrap.push(t0.elapsed());
                }
                shape.sort();
                wrap.sort();
                eprintln!(
                    "  {n:5} words: DirectWrite layout_line {:>9.3?} ({:.2} us/word)  + wrap {:>9.3?}",
                    shape[3],
                    shape[3].as_secs_f64() * 1e6 / n as f64,
                    wrap[3]
                );
            }
        })
        .unwrap();

    // Effect of holding every block's layout (gpui keeps held layouts in its frame cache and
    // walks them in finish_frame): fill the probe cache with all blocks at the current width.
    t.with(|v| {
        let first = v.editor.doc.blocks[0].id;
        v.shared.borrow_mut().scroll = Some(ScrollAnchor { block: first, offset: px(0.) });
    });
    t.frame();
    let idle_before: Vec<_> = (0..40).map(|_| t.frame()).collect();
    t.win
        .update(&mut t.cx, |v, window, _| {
            let width = v.shared.borrow().column_width.unwrap();
            let mut sh = v.shared.borrow_mut();
            for b in &v.editor.doc.blocks {
                let _ = sh.layout(b, width, &v.typography, &v.palette, window);
            }
        })
        .unwrap();
    let cached = t.with(|v| v.shared.borrow().cache.len());
    let idle_after: Vec<_> = (0..40).map(|_| t.frame()).collect();
    eprintln!("idle frame, ~30 layouts held                    {}", st(idle_before));
    eprintln!("idle frame, {cached} layouts held                  {}", st(idle_after));

    // Snapshot cost for autosave (Vec<Block> clone, as the probe model is not Arc-shared).
    let snap = t.with(|v| {
        let t0 = Instant::now();
        let s = v.editor.doc.blocks.clone();
        let d = t0.elapsed();
        drop(s);
        d
    });
    let ser_dirty = t.with(|v| {
        let t0 = Instant::now();
        let _ = v.markdown();
        t0.elapsed()
    });
    eprintln!("snapshot (clone Vec<Block>) {snap:?}; serialize after edits {ser_dirty:?}");
}

#[test]
#[ignore]
fn perf_long_paragraphs() {
    let mut rng = Rng(11);
    let mut md = String::from("# Long paragraphs\n\n");
    for _ in 0..3 {
        md.push_str(&para(&mut rng, 120));
        md.push_str("\n\n");
    }
    md.push_str(&para(&mut rng, 500));
    md.push_str("\n\n");
    md.push_str(&para(&mut rng, 1_000));
    md.push_str("\n\n");
    let p2k = para(&mut rng, 2_000);
    md.push_str(&p2k);
    md.push_str("\n\n");
    // A poem-like paragraph: 300 lines joined by hard breaks (backslash-newline).
    for k in 0..300 {
        md.push_str(&para(&mut rng, 8).replace('*', ""));
        md.push_str(if k < 299 { "\\\n" } else { "\n\n" });
    }
    // A 1,500-line fenced code block.
    md.push_str("```text\n");
    for k in 0..1500 {
        md.push_str(&format!("line {k}: {}\n", para(&mut rng, 6).replace('*', "")));
    }
    md.push_str("```\n\n");
    for _ in 0..3 {
        md.push_str(&para(&mut rng, 120));
        md.push_str("\n\n");
    }
    md.push_str(&para(&mut rng, 5_000));
    md.push_str("\n\n");
    // Added in revision 2: the budget row of §13 is "up to 10,000 words".
    md.push_str(&para(&mut rng, 10_000));
    md.push_str("\n\n");
    for _ in 0..3 {
        md.push_str(&para(&mut rng, 120));
        md.push_str("\n\n");
    }
    let (mut t, open) = T::open(&md);
    eprintln!("\n=== long paragraphs: {} words ===  open+first frame {open:?}", words_of(&md));
    let find = |t: &mut T, f: &dyn Fn(&richtext_probe::doc::Block) -> bool| {
        t.with(|v| (0..v.editor.doc.blocks.len()).find(|&i| f(&v.editor.doc.blocks[i])).unwrap())
    };
    let wc = |b: &richtext_probe::doc::Block| b.inline.text.split(' ').count();
    let i500 = find(&mut t, &|b| (480..600).contains(&wc(b)));
    let i1k = find(&mut t, &|b| (950..1100).contains(&wc(b)));
    let i2k = find(&mut t, &|b| (1900..2100).contains(&wc(b)));
    let i5k = find(&mut t, &|b| wc(b) > 4900 && wc(b) < 6000 && !b.inline.text.contains('\n'));
    let i10k = find(&mut t, &|b| wc(b) > 9900 && !b.inline.text.contains('\n'));
    let ipoem = find(&mut t, &|b| b.inline.text.matches('\n').count() > 250);
    let icode = find(&mut t, &|b| matches!(b.kind, richtext_probe::doc::BlockKind::Code { .. }));
    for (label, ix) in [
        ("500-word", i500),
        ("1,000-word", i1k),
        ("2,000-word", i2k),
        ("5,000-word", i5k),
        ("10,000-word", i10k),
        ("300-line poem", ipoem),
        ("1,500-line code", icode),
    ] {
        t.caret_to(ix, Some(0));
        let rows = t.with(|v| v.shared.borrow().cache.get(&v.editor.doc.blocks[ix].id).map(|l| l.rows.len()));
        for (pos, off) in [("start", Some(0usize)), ("middle", None), ("end", Some(usize::MAX))] {
            let off = match off {
                Some(usize::MAX) => None,
                Some(o) => Some(o),
                None => Some(t.with(|v| v.editor.doc.blocks[ix].inline.text.len() / 2)),
            };
            // Any byte offset is a char boundary: the text is ASCII.
            t.caret_to(ix, off);
            let ks: Vec<_> = (0..40).map(|_| t.key("e")).collect();
            eprintln!("keystroke->frame in {label} paragraph ({pos:6}) {}  rows={rows:?}", st(ks));
        }
        let en = t.chord("enter");
        let bs = t.chord("backspace");
        eprintln!("enter split / backspace merge at end of {label}: {en:?} / {bs:?}");
        let idle: Vec<_> = (0..30).map(|_| t.frame()).collect();
        eprintln!("idle frame with caret in {label} paragraph          {}", st(idle));
    }
}
