//! "What have I written about this?": passages of the other essays about the paragraph at the caret, under the notes related
//! to it. One of them opens its essay at the passage.

use std::collections::HashSet;

use cb_richtext::{Block, Document, Position, Selection};
use cb_text::written::letters;
use cb_types::{DocId, EarlierPassage};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Screen, page_alone};
use cb_ui_kit::workspace::CloseOverlay;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, ScrollAnchor, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Task, Window, div, transparent_black,
};

use super::{EssayScreen, Pane};
use crate::{set_status, with_workspace};

/// As many as the core gives.
const MOST: usize = 3;

pub struct Written {
    pub found: Vec<EarlierPassage>,
    focus: [FocusHandle; MOST],
    /// Of the side panel while the notes are shown in it, to bring the passages in sight.
    pub(super) scroll: ScrollHandle,
    heading: ScrollAnchor,
    /// Somebody asked by the key, after so many changes: the first passage gets the keyboard.
    asked: Option<(AnyWindowHandle, u64)>,
    /// The passage this essay was opened for, until its text is there.
    go_to: Option<String>,
    _look: Option<Task<()>>,
}

impl Written {
    pub(super) fn new(cx: &App) -> Self {
        let scroll = ScrollHandle::new();
        Written {
            found: Vec::new(),
            focus: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            heading: ScrollAnchor::for_handle(scroll.clone()),
            scroll,
            asked: None,
            go_to: None,
            _look: None,
        }
    }
}

impl EssayScreen {
    /// The key: opens the notes beside the text for the paragraph at the caret, with the keyboard on the first passage.
    pub fn written_before(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.passage(cx).split_whitespace().count() < 3 {
            return set_status(window, cx, "Put the cursor in a paragraph to see what you have written about it.");
        }
        self.written.asked = Some((window.window_handle(), self.edits));
        if page_alone(cx) {
            with_workspace(window, cx, |ws, window, cx| ws.leave_focus_mode(window, cx));
        }
        self.set_pane(Pane::Related, cx);
    }

    /// Looks through the other essays, along with the notes.
    pub(super) fn look_in_essays(&mut self, doc: Option<DocId>, passage: String, cx: &mut Context<Self>) {
        let pending = cb_ui_kit::core(cx).written_before(doc, passage);
        self.written._look = Some(cx.spawn(async move |this, cx| {
            // It is as if there were none when it fails: nobody can do anything about it here.
            let found = pending.await.unwrap_or_default();
            let asked = this.update(cx, |e, cx| {
                e.written.found = found;
                e.written.found.truncate(MOST);
                cx.notify();
                let edits = e.edits;
                // Somebody who types again has gone on.
                e.written.asked.take().filter(|(_, then)| *then == edits)
            });
            if let Ok(Some((window, _))) = asked {
                window.update(cx, |_, window, cx| this.update(cx, |e, cx| e.go_to_first(window, cx)).ok()).ok();
            }
        }));
    }

    fn go_to_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.wants_suggestions() {
            return;
        }
        if self.written.found.is_empty() {
            return set_status(window, cx, "Nothing about this in your other essays.");
        }
        window.focus(&self.written.focus[0], cx);
        // Where they are is known when they were drawn once.
        let heading = self.written.heading.clone();
        window.on_next_frame(move |window, cx| {
            heading.scroll_to(window, cx);
            window.on_next_frame(|window, _| window.refresh());
        });
    }

    /// Opens the essay a passage is from, at the passage.
    fn open_earlier(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.written.found.get(ix).cloned() else { return };
        with_workspace(window, cx, move |ws, window, cx| {
            ws.open(Screen::Essay { doc: Some(p.doc) }, window, cx);
            let page = ws.active.and_then(|ix| ws.tabs.get(ix)).map(|t| t.view.view.clone());
            if let Some(essay) = page.and_then(|page| page.downcast::<EssayScreen>().ok()) {
                essay.update(cx, |e, cx| e.go_to_words(p.words, window, cx));
            }
        });
    }

    /// Selects the paragraph with these words, as soon as the essay is open.
    pub fn go_to_words(&mut self, words: String, window: &mut Window, cx: &mut Context<Self>) {
        self.written.go_to = Some(words);
        if self.doc.is_some() {
            self.go_where_asked(window, cx);
        }
    }

    pub(super) fn go_where_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(words) = self.written.go_to.take() else { return };
        self.uncover_text(cx);
        if let Some(passage) = paragraph_with(&self.editor.read(cx).editor.doc, &words) {
            self.editor.update(cx, |v, cx| v.show_passage(passage, window, cx));
        }
    }

    pub(super) fn render_earlier(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.written.found.is_empty() {
            return None;
        }
        let prose = cb_ui_kit::families(cx).prose;
        let rows: Vec<_> = self.written.found.iter().zip(&self.written.focus).enumerate().map(|(ix, (p, focus))| {
            let short: String = p.words.chars().take(80).collect();
            shell::pressable(div().id(("earlier", ix)), Role::Link, format!("{}: {short}", p.title))
                .track_focus(focus)
                .p(px(7.))
                .rounded(px(7.))
                .border_1()
                .border_color(transparent_black())
                .hover(|s| s.bg(c(colors::HOVER)))
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(
                    div()
                        .line_clamp(4)
                        .font_family(prose.clone())
                        .text_size(px(15.))
                        .line_height(px(22.))
                        .text_color(c(colors::TEXT_BODY))
                        .child(p.words.clone()),
                )
                .child(shell::muted(p.title.clone()).truncate())
                .on_click(cx.listener(move |e, _, window, cx| e.open_earlier(ix, window, cx)))
        }).collect();
        let heading = div()
            .id("earlier-heading")
            .anchor_scroll(Some(self.written.heading.clone()))
            .pb(px(6.))
            .text_size(px(12.))
            .text_color(c(colors::TEXT_MUTED))
            .child("From your essays");
        let list = div()
            .id("earlier")
            .role(Role::List)
            .aria_label("From your essays")
            .on_action(cx.listener(|e, _: &CloseOverlay, window, cx| {
                e.uncover_text(cx);
                e.back_to_text(window, cx);
            }))
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(heading)
            .children(rows);
        Some(list.into_any_element())
    }
}

/// The whole paragraph with these words, or the one that has most of them: the essay may have been changed since, and a
/// citation in it is not among the words.
fn paragraph_with(doc: &Document, words: &str) -> Option<Selection> {
    let own = || doc.blocks.iter().filter(|b| b.kind.is_textual() && !b.kind.is_note() && b.quote_depth() == 0);
    let all_of = |b: &Block| Selection {
        anchor: Position { block: b.id, offset: 0 },
        head: Position { block: b.id, offset: b.text().len() },
    };
    let wanted = letters(words);
    if let Some(b) = own().find(|b| letters(b.text()) == wanted) {
        return Some(all_of(b));
    }
    let each = |text: &str| text.split_whitespace().map(letters).filter(|w| !w.is_empty()).collect::<HashSet<_>>();
    let wanted = each(words);
    let shared = own().map(|b| (each(b.text()).intersection(&wanted).count(), b));
    shared.max_by_key(|(n, _)| *n).filter(|(n, _)| *n > 0 && n * 2 >= wanted.len()).map(|(_, b)| all_of(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paragraph_is_found_again() {
        let doc = cb_richtext::Editor::from_markdown(
            "# On habit\n\n> What the body does not forget are its habits.\n\nWhat the *body* does not forget[^1] are its habits.\n\n\
             A resolution is made in a moment, and kept in none.\n\n[^1]: James.\n",
        )
        .doc;
        let text = |words: &str| {
            let at = paragraph_with(&doc, words)?;
            assert_eq!(at.anchor.block, at.head.block);
            doc.index_of(at.anchor.block)
        };
        let of = |start: &str| doc.blocks.iter().rposition(|b| b.text().starts_with(start));
        assert_eq!(text("What the body does not forget are its habits."), of("What the"), "not the quotation");
        assert_eq!(text("A resolution is made in one moment, and is kept in none."), of("A resolution"), "changed since");
        assert_eq!(text("Nobody ever wrote this in any essay."), None);
    }
}
