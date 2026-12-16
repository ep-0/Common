// Throwaway compile probe (adversarial review): gpui-kit 1.0.0 / gpui 0.3.0.
// Exercises every editor capability the writing app depends on, so a successful
// `cargo build` proves the API names/signatures exist in the published crates.
// It is NOT meant to be run.
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{
    Editor, EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputEditsEvent, InputEvent,
    InputHighlighter, Position, RangeDecoration, RangeDecorationStyle, Rope, SpellChecker,
    Textarea, TextareaState, TextDecoration, Undo, WrappingIndent,
};
use gpui_kit::*;

/// Custom prose highlighter (e.g. markdown emphasis / commonplace citation marks).
struct ProseHighlighter;

impl InputHighlighter for ProseHighlighter {
    fn language(&self) -> SharedString {
        "prose".into()
    }
    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        _text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
    }
    fn styles(
        &self,
        range: &Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        vec![(range.clone(), HighlightStyle::default())]
    }
    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Stand-in for a dictionary-backed checker (e.g. a Hunspell/spellbook dictionary).
struct NoopSpell;
impl SpellChecker for NoopSpell {
    fn misspelled_words(&self, _text: &str, _cx: &App) -> Vec<Range<usize>> {
        Vec::new()
    }
    fn guesses(&self, _word: &str, _cx: &App) -> Vec<SharedString> {
        Vec::new()
    }
    fn learn(&self, _word: &str, _cx: &mut App) {}
}

struct Probe {
    essay: Entity<EditorState>,
    note: Entity<TextareaState>,
    streamed: String,
    word_count: usize,
    generation: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl Probe {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let essay = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(false)
                .searchable(true)
                .soft_wrap(true)
                .wrapping_indent(WrappingIndent::None)
                .undo_group_interval(Duration::from_millis(600))
                .spell_checker(NoopSpell)
                .default_value("# Title\n\nLorem ipsum *dolor* sit amet.\n")
        });
        let note = cx.new(|cx| TextareaState::new(window, cx).soft_wrap(true).searchable(true));

        // Styled spans on a plain Textarea (no highlighter needed): app-computed decorations.
        note.update(cx, |s, cx| {
            s.set_value("A momentary thought, with a quote.", window, cx);
            s.set_decorations(
                vec![TextDecoration::new(
                    0..11,
                    HighlightStyle {
                        font_weight: Some(FontWeight::BOLD),
                        font_style: Some(FontStyle::Italic),
                        background_color: Some(hsla(0.15, 0.8, 0.5, 0.25)),
                        ..Default::default()
                    },
                )],
                cx,
            );
        });

        // Programmatic selection / cursor / insert / find-replace on the essay editor.
        essay.update(cx, |s, cx| {
            s.set_highlighter_factory(Rc::new(|_lang: &str| {
                Some(Box::new(ProseHighlighter) as Box<dyn InputHighlighter>)
            }), cx);
            s.set_selected_range(0..7, cx);
            let _sel: Range<usize> = s.selected_range();
            s.replace("# Essay", window, cx); // replaces selection, one undo step
            s.set_cursor_position(Position::new(2, 0), window, cx);
            s.insert("> \"Quoted from the commonplace book\"\n\n", window, cx); // insert at cursor
            let _pos: Position = s.cursor_position();
            let _all: Vec<(Range<usize>, bool)> = s.selections();
            s.set_search_query("lorem", true, cx);
            let _hit: Option<Range<usize>> = s.next_search_match(cx);
            let _n = s.search_session().matcher.len();
            let _replaced = s.replace_all_search_matches("LOREM", window, cx);
            s.close_search(cx);
            let _text_len = s.text().len();
            // Search-hit / citation style paint without touching text layout.
            let _ranges = s.create_range_decorations_collection(
                vec![RangeDecoration::new(0..7).with_style(RangeDecorationStyle::Fill)],
                cx,
            );
            let _deco = s.create_decorations_collection(
                vec![TextDecoration::new(
                    0..7,
                    HighlightStyle { underline: Some(UnderlineStyle::default()), ..Default::default() },
                )],
                cx,
            );
        });

        // Undo/redo is driven by actions dispatched to the focused editor.
        window.dispatch_action(Box::new(Undo), cx);

        let subs = vec![
            // Edits + O(1) rope snapshot per change: autosave / word count off the UI thread.
            cx.subscribe(&essay, |this: &mut Self, _, ev: &InputEditsEvent, cx| {
                if let Some((_edit, rope)) = ev.edits().last() {
                    this.word_count = rope.chunks().map(|c| c.split_whitespace().count()).sum();
                    cx.notify();
                }
            }),
            cx.subscribe(&essay, |_this: &mut Self, _, ev: &InputEvent, _cx| {
                if let InputEvent::Change = ev {}
            }),
        ];

        let mut this = Self {
            essay,
            note,
            streamed: String::new(),
            word_count: 0,
            generation: None,
            _subs: subs,
        };
        this.start_stream(cx);
        this
    }

    /// Ollama-style token stream: tokio on its own thread -> async_channel -> gpui foreground.
    /// Dropping `self.generation` cancels the UI side ("Stop generating").
    fn start_stream(&mut self, cx: &mut Context<Self>) {
        let (tx, rx) = async_channel::bounded::<String>(256);
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            rt.block_on(async move {
                for i in 0..20 {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    if tx.send(format!("tok{i} ")).await.is_err() {
                        break; // receiver dropped => generation cancelled
                    }
                }
            });
        });
        self.generation = Some(cx.spawn(async move |this, cx| {
            while let Ok(tok) = rx.recv().await {
                if this
                    .update(cx, |this, cx| {
                        this.streamed.push_str(&tok);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn stop_stream(&mut self) {
        self.generation = None;
    }
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(
                div()
                    .w(px(280.))
                    .flex()
                    .flex_col()
                    .child(format!("{} words | {}", self.word_count, self.streamed))
                    .child(Textarea::new(&self.note)),
            )
            .child(
                div().flex_1().child(
                    Editor::new(&self.essay)
                        // Override the editor's default monospace code font for prose.
                        .font_family("Georgia")
                        .text_size(px(17.)),
                ),
            )
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            // Lifecycle hook where an Ollama child we spawned would be killed.
            cx.on_app_quit(|_cx| async move {
                // e.g. child.kill(); child.wait(); (must finish within gpui's 200 ms SHUTDOWN_TIMEOUT)
            })
            .detach();
            cx.on_window_closed(|cx, _id| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let mut p = Probe::new(window, cx);
                    p.stop_stream();
                    p
                })
            })
            .detach_and_log_err(cx);
        });
}
