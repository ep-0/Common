//! Following a word through the essay: the page shows only the paragraphs that have it, with the headings they stand
//! under, until one of them is clicked or the whole essay is asked for again. Nothing can be written meanwhile.

use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Styled as _, Window, div, px,
};

use cb_richtext::edit::Followed;
use cb_richtext::{Affinity, BlockId, Position, Selection};

use crate::toolbar::u;
use crate::{RichTextEvent, RichTextView, ScrollAnchor};

pub(crate) struct Following {
    what: String,
    followed: Followed,
    passages: Vec<BlockId>,
    /// The passage the keyboard is at.
    current: usize,
    /// Where one was in the whole essay.
    back: (Selection, Option<ScrollAnchor>),
}

impl RichTextView {
    /// Nothing can be changed: the essay is open to be read only, or a word is being followed through it.
    pub fn locked(&self) -> bool {
        self.read_only || self.following.is_some()
    }

    /// The word that is being followed.
    pub fn followed(&self) -> Option<&str> {
        self.following.as_ref().map(|f| f.what.as_str())
    }

    /// Shows only the paragraphs with the selected words, or the word at the caret. False if there is none there.
    pub fn follow_word(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(what) = self.editor.word_to_follow().filter(|_| self.is_essay) else { return false };
        self.commit_composition();
        let followed = self.editor.follow(&what);
        let passages = followed.passages();
        let here = self.editor.selection();
        let Some(current) = passages.iter().position(|id| *id == here.head.block) else { return false };
        // From one word to another: the way back is still to where the first was followed from.
        let back = match self.following.take() {
            Some(f) => f.back,
            None => (here, self.shared.borrow().scroll),
        };
        self.bar = None;
        self.highlights = followed.found.clone();
        {
            let mut sh = self.shared.borrow_mut();
            sh.only = Some(followed.headings.iter().chain(&passages).copied().collect::<HashSet<_>>());
            // From the first of them on, as far as the current one can be seen then.
            sh.scroll = None;
        }
        self.following = Some(Following { what, followed, passages, current, back });
        self.focus_editor(window, cx);
        self.show_followed(window, cx);
        true
    }

    /// Selects the word in the current passage, which brings it into view.
    fn show_followed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &self.following else { return };
        let block = f.passages[f.current];
        let place = f.followed.found.iter().find(|(id, _)| *id == block).and_then(|at| self.editor.followed_place(at));
        if let Some(place) = place {
            self.editor.set_selection(place);
        }
        self.moved(false, window, cx);
    }

    /// The passage after or before this one.
    pub(crate) fn step_followed(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.following else { return };
        let last = f.passages.len() - 1;
        f.current = if forward { (f.current + 1).min(last) } else { f.current.saturating_sub(1) };
        self.show_followed(window, cx);
    }

    /// The whole essay again, at the current passage, which stays where it is on the screen.
    pub(crate) fn open_followed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let start = self.editor.ordered().0;
        self.leave_followed_at(start, Affinity::Downstream, window, cx);
    }

    /// A click on a passage goes there. False if no word is followed.
    pub(crate) fn click_followed(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.following.is_none() {
            return false;
        }
        let hit = self.shared.borrow().hit_test(at);
        if let Some((block, offset, affinity)) = hit {
            self.leave_followed_at(Position { block, offset }, affinity, window, cx);
        }
        true
    }

    fn leave_followed_at(&mut self, to: Position, affinity: Affinity, window: &mut Window, cx: &mut Context<Self>) {
        let scroll = {
            let sh = self.shared.borrow();
            let top = sh.bounds.map(|b| b.origin.y);
            let y = sh.placed(to.block).map(|v| v.origin.y);
            ScrollAnchor { block: to.block, offset: top.zip(y).map_or(px(0.), |(top, y)| top - y) }
        };
        if self.stop_following() {
            self.affinity = affinity;
            self.show_again(Selection::caret(to), Some(scroll), window, cx);
        }
    }

    /// The whole essay again, where one was before.
    pub fn back_from_followed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((selection, scroll)) = self.following.as_ref().map(|f| f.back) else { return };
        self.stop_following();
        self.show_again(selection, scroll, window, cx);
    }

    fn show_again(&mut self, at: Selection, scroll: Option<ScrollAnchor>, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.set_selection(at);
        {
            let mut sh = self.shared.borrow_mut();
            sh.scroll = scroll;
            sh.autoscroll = false;
        }
        self.focus_editor(window, cx);
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// Shows the whole text again. False if it was there already.
    pub(crate) fn stop_following(&mut self) -> bool {
        self.shared.borrow_mut().only = None;
        if self.following.take().is_none() {
            return false;
        }
        self.highlights.clear();
        true
    }
}

/// What says above the page that this is not all of the essay, and how to get back. None while no word is followed.
pub fn following_bar(editor: &Entity<RichTextView>, cx: &App) -> Option<AnyElement> {
    let f = editor.read(cx).following.as_ref()?;
    let theme = cx.theme();
    let (line, quiet) = (theme.border, theme.muted_foreground);
    let said = if f.passages.len() > 1 { "Every paragraph with" } else { "The only paragraph with" };
    let step = |id: &'static str, icon: IconName, name: &'static str, none: bool| {
        Button::new(id).icon(icon).small().ghost().tooltip(name).accessibility_label(name).disabled(none)
    };
    let on = |f: fn(&mut RichTextView, &mut Window, &mut Context<RichTextView>)| {
        let editor = editor.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| editor.update(cx, |v, cx| f(v, window, cx))
    };
    let words = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_row()
        .gap(u(5.))
        .text_size(u(13.))
        .child(div().flex_none().text_color(quiet).child(said))
        .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(format!("\u{201c}{}\u{201d}", f.what)));
    let row = div()
        .id("following")
        .flex_none()
        .min_h(u(40.))
        .px(u(20.))
        .flex()
        .flex_row()
        .items_center()
        .gap(u(6.))
        .border_b_1()
        .border_color(line)
        .child(words)
        .child(
            step("followed-before", IconName::ChevronUp, "The one before (Up)", f.current == 0)
                .on_click(on(|this, window, cx| this.step_followed(false, window, cx))),
        )
        .child(
            step("followed-next", IconName::ChevronDown, "The next one (Down)", f.current + 1 == f.passages.len())
                .on_click(on(|this, window, cx| this.step_followed(true, window, cx))),
        )
        .child(
            Button::new("followed-back")
                .label("Back to the essay")
                .small()
                .outline()
                .on_click(on(|this, window, cx| this.back_from_followed(window, cx))),
        );
    Some(row.into_any_element())
}
