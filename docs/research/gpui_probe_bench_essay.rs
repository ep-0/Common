//! Headless 50k-word essay benchmark for gpui-component's EditorState/TextareaState.
//! Uses gpui's bench platform (real DirectWrite shaping, scene discarded; no window shown).
use std::time::Duration;

use gpui::{
    AppContext as _, BenchAppContext, Context, Entity, EntityInputHandler as _, IntoElement,
    ParentElement as _, Pixels, Render, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{Editor, EditorState, Position, Textarea, TextareaState};

const WORDS: &[&str] = &[
    "the", "argument", "of", "this", "essay", "is", "that", "memory", "shapes", "understanding",
    "and", "writing", "returns", "us", "to", "ideas", "which", "were", "once", "incomplete,",
    "though", "Montaigne", "kept", "a", "commonplace", "book", "for", "precisely", "such",
    "reasons;", "quotation", "becomes", "thought.",
];

/// ~50,000 words: 400 paragraphs x 125 words (each paragraph one long soft-wrapped line),
/// with a markdown heading every 20 paragraphs.
fn essay() -> String {
    let mut out = String::with_capacity(320_000);
    let mut w = 0usize;
    for p in 0..400 {
        if p % 20 == 0 {
            out.push_str(&format!("## Section {}\n\n", p / 20));
        }
        for i in 0..125 {
            if i > 0 {
                out.push(' ');
            }
            out.push_str(WORDS[(w * 7 + i * 3) % WORDS.len()]);
            w += 1;
        }
        out.push_str("\n\n");
    }
    out
}

struct EditorHost {
    editor: Entity<EditorState>,
    width: Pixels,
}
impl Render for EditorHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div().w(self.width).h(px(1000.)).child(
                Editor::new(&self.editor).font_family("Georgia").text_size(px(17.)).h(px(1000.)),
            ),
        )
    }
}

struct TextareaHost {
    area: Entity<TextareaState>,
}
impl Render for TextareaHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div().w(px(820.)).h(px(1000.)).child(
                Textarea::new(&self.area).font_family("Georgia").text_size(px(17.)).h(px(1000.)),
            ),
        )
    }
}

fn editor_host(markdown: bool, cx: &mut BenchAppContext) -> Entity<EditorHost> {
    cx.update(gpui_kit::init);
    let mut window = cx.add_empty_window();
    let text = essay();
    let host = window.update(|window, cx| {
        window.replace_root(cx, |window, cx| EditorHost {
            editor: cx.new(|cx| {
                let s = EditorState::new(window, cx)
                    .line_number(false)
                    .searchable(true)
                    .soft_wrap(true)
                    .default_value(text);
                if markdown { s.language("markdown") } else { s }
            }),
            width: px(820.),
        })
    });
    cx.run_until_idle();
    host
}

#[gpui::bench]
fn editor_md_type_char_mid_doc(cx: &mut BenchAppContext) {
    let host = editor_host(true, cx);
    cx.bench_renderer(host.clone(), {
        let mut first = true;
        move |host, window, cx| {
            host.editor.update(cx, |s, cx| {
                if first {
                    first = false;
                    // ~paragraph 200 of 400 (line index counts blank lines and headings)
                    s.set_cursor_position(Position::new(420, 30), window, cx);
                }
                s.replace_text_in_range(None, "a", window, cx);
            });
        }
    });
}

#[gpui::bench]
fn editor_plain_type_char_mid_doc(cx: &mut BenchAppContext) {
    let host = editor_host(false, cx);
    cx.bench_renderer(host.clone(), {
        let mut first = true;
        move |host, window, cx| {
            host.editor.update(cx, |s, cx| {
                if first {
                    first = false;
                    s.set_cursor_position(Position::new(420, 30), window, cx);
                }
                s.replace_text_in_range(None, "a", window, cx);
            });
        }
    });
}

#[gpui::bench]
fn editor_md_scroll_40px(cx: &mut BenchAppContext) {
    let host = editor_host(true, cx);
    cx.bench_renderer(host.clone(), move |host, _window, cx| {
        host.editor.update(cx, |s, cx| {
            let max = s.content_height_f64() - 1000.0;
            let mut y = s.scroll_y_f64() - 40.0;
            if -y > max {
                y = 0.0;
            }
            s.set_scroll_y_f64(y, cx);
        });
    });
}

#[gpui::bench]
fn editor_md_resize_rewrap_all(cx: &mut BenchAppContext) {
    let host = editor_host(true, cx);
    let mut frame = 0u32;
    cx.bench_renderer(host.clone(), move |host, _window, cx| {
        frame += 1;
        host.width = px(780. + (frame % 64) as f32);
        cx.notify();
    });
}

#[gpui::bench]
fn editor_md_toggle_width_820_540_full_rewrap(cx: &mut BenchAppContext) {
    let host = editor_host(true, cx);
    let mut frame = 0u32;
    let mut reported = false;
    cx.bench_renderer(host.clone(), move |host, _window, cx| {
        if !reported {
            reported = true;
            let (len, h, lh) = host.editor.read_with(cx, |s, _| {
                (s.text().len(), s.content_height_f64(), s.line_height())
            });
            eprintln!("SANITY: text bytes={len} content_height={h:.0}px line_height={lh:?} visual_rows~={:.0}",
                lh.map(|l| h / f64::from(f32::from(l))).unwrap_or(0.0));
        }
        frame += 1;
        host.width = if frame % 2 == 0 { px(820.) } else { px(540.) };
        cx.notify();
    });
}

#[gpui::bench]
fn editor_md_set_value_50k_words(cx: &mut BenchAppContext) {
    let host = editor_host(true, cx);
    let text = essay();
    cx.bench_renderer(host.clone(), move |host, window, cx| {
        host.editor.update(cx, |s, cx| s.set_value(text.clone(), window, cx));
    });
}

#[gpui::bench]
fn textarea_type_char_mid_doc(cx: &mut BenchAppContext) {
    cx.update(gpui_kit::init);
    let mut window = cx.add_empty_window();
    let text = essay();
    let host = window.update(|window, cx| {
        window.replace_root(cx, |window, cx| TextareaHost {
            area: cx.new(|cx| TextareaState::new(window, cx).soft_wrap(true).default_value(text)),
        })
    });
    cx.run_until_idle();
    cx.bench_renderer(host.clone(), {
        let mut first = true;
        move |host, window, cx| {
            host.area.update(cx, |s, cx| {
                if first {
                    first = false;
                    s.set_cursor_position(Position::new(420, 30), window, cx);
                }
                s.replace_text_in_range(None, "a", window, cx);
            });
        }
    });
}

gpui::bench_group! {
    name = benches;
    config = gpui::private::criterion::Criterion::default()
        .sample_size(10)
        .warm_up_time(Duration::from_millis(500))
        .measurement_time(Duration::from_secs(2));
    targets = editor_md_type_char_mid_doc, editor_plain_type_char_mid_doc, editor_md_scroll_40px,
        editor_md_resize_rewrap_all, editor_md_toggle_width_820_540_full_rewrap,
        editor_md_set_value_50k_words, textarea_type_char_mid_doc
}
gpui::bench_main!(benches);
