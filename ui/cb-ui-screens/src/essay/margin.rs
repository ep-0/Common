//! Remarks to oneself, in the margin beside the lines they are about. On a page without room for that only a small mark
//! stands there, and a click on it opens the remark under its passage. They are never part of what is exported or printed.

use std::ops::Range;

use cb_richtext::edit::Editor;
use cb_richtext::{BlockId, Position, Selection};
use cb_types::{BesideId, BesideKind};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_richtext::{RichTextView, Thing, beside_text};
use gpui_kit::assets::IconName;
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window,
    div,
};

use super::EssayScreen;
use super::jot::{Jot, JotDone};
use super::stands::{About, Seen, Stands, Typed};
use super::times::Times;
use crate::set_status;

/// The widest a remark gets, and the least room for the words of one.
pub(super) const WIDEST: f32 = 260.;
const LEAST: f32 = 170.;
/// From the text to a remark, and from there to the edge of the page, where the scroll bar is.
pub(super) const GAP: f32 = 18.;
const EDGE: f32 = 16.;
const MARK: f32 = 18.;

pub struct Margin {
    essay: WeakEntity<EssayScreen>,
    editor: Entity<RichTextView>,
    stands: Entity<Stands>,
    pub writing: Option<Writing>,
    /// The deleted one whose "Undo" was clicked away.
    dismissed: Option<BesideId>,
    _sub: Subscription,
}

/// A remark that is being written or changed.
pub struct Writing {
    /// A new one is not there yet.
    pub id: Option<BesideId>,
    /// The id a new one will have.
    new: BesideId,
    about: Option<About>,
    pub jot: Entity<Jot>,
    _sub: Subscription,
}

/// The parts of the paragraphs a passage goes through.
fn ranges(ed: &Editor, s: &Selection) -> Vec<(BlockId, Range<usize>)> {
    let (Some(first), Some(last)) = (ed.doc.index_of(s.anchor.block), ed.doc.index_of(s.head.block)) else {
        return Vec::new();
    };
    let of = |ix: usize| {
        let b = &ed.doc.blocks[ix];
        let from = if ix == first { s.anchor.offset } else { 0 };
        let to = if ix == last { s.head.offset } else { b.inline.len() };
        (b.id, from..to)
    };
    (first..=last).map(of).filter(|(_, r)| !r.is_empty()).collect()
}

impl Margin {
    pub(super) fn new(
        essay: WeakEntity<EssayScreen>,
        editor: Entity<RichTextView>,
        stands: Entity<Stands>,
        cx: &mut Context<Self>,
    ) -> Self {
        let sub = cx.observe(&stands, |m: &mut Margin, _, cx| m.underline(cx));
        Margin { essay, editor, stands, writing: None, dismissed: None, _sub: sub }
    }

    /// Draws the lines under the passages.
    fn underline(&mut self, cx: &mut Context<Self>) {
        let stands = self.stands.read(cx);
        let remarks = stands.of(BesideKind::Remark).filter(|i| stands.deleted != Some(i.of.id)).map(|i| i.of.id);
        let mut passages: Vec<Selection> = remarks.filter_map(|id| stands.passage(id, cx)).collect();
        let ed = &self.editor.read(cx).editor;
        passages.extend(self.writing.as_ref().and_then(|w| w.about.as_ref()?.1.now(ed)));
        let lines: Vec<_> = passages.iter().flat_map(|s| ranges(ed, s)).collect();
        self.editor.update(cx, |v, cx| {
            if v.underlined != lines {
                v.underlined = lines;
                cx.notify();
            }
        });
        cx.notify();
    }

    /// A remark about a passage, or a change of the one with this id.
    pub fn write(&mut self, id: Option<BesideId>, passage: Option<Selection>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(w) = &self.writing {
            // Asked for again in the middle of one.
            if w.jot.read(cx).has_keyboard(window, cx) {
                return;
            }
            let typed = w.jot.read(cx).typed(cx);
            let by_key = false;
            self.done(&typed.map_or(JotDone::Leave { by_key }, |text| JotDone::Keep { text, by_key }), window, cx);
        }
        let stands = self.stands.read(cx);
        let text = id.and_then(|id| stands.get(id)).map(|i| i.of.text.clone()).unwrap_or_default();
        let about = passage.and_then(|p| stands.quote(&p, cx));
        let jot = cx.new(|cx| Jot::new(&text, "Write a remark…", window, cx));
        let sub = cx.subscribe_in(&jot, window, |m, _, done: &JotDone, window, cx| m.done(done, window, cx));
        self.writing = Some(Writing { id, new: BesideId::new(), about, jot, _sub: sub });
        self.underline(cx);
    }

    /// What is typed in the open box.
    pub(super) fn typed(&self, cx: &App) -> Option<Typed> {
        let w = self.writing.as_ref()?;
        let about = w.about.as_ref().map(|a| a.0.clone());
        Some(Typed { id: w.id.unwrap_or(w.new), kind: BesideKind::Remark, text: w.jot.read(cx).typed(cx)?, about })
    }

    fn done(&mut self, done: &JotDone, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Writing { id, new, about, .. }) = self.writing.take() else { return };
        let by_key = match done {
            JotDone::Keep { text, by_key } => {
                match id {
                    Some(id) if text.is_empty() => self.delete(id, cx),
                    Some(id) => self.stands.update(cx, |s, cx| s.change(id, |b| b.text = text.clone(), cx)),
                    None => {
                        let text = text.clone();
                        self.essay.update(cx, |e, cx| e.keep_beside_as(new, BesideKind::Remark, text, about, window, cx)).ok();
                    }
                }
                *by_key
            }
            JotDone::Leave { by_key } => *by_key,
        };
        if by_key {
            let text = gpui_kit::Focusable::focus_handle(self.editor.read(cx), cx);
            window.focus(&text, cx);
        }
        self.underline(cx);
    }

    pub fn delete(&mut self, id: BesideId, cx: &mut Context<Self>) {
        self.writing = None;
        self.dismissed = None;
        self.stands.update(cx, |s, cx| s.delete(id, cx));
    }

    fn undo(&self, cx: &mut Context<Self>) -> Div {
        let undo = shell::pressable(div().id("undo-remark"), Role::Button, "Undo deleting the remark")
            .text_size(px(12.5))
            .text_color(c(colors::ACCENT))
            .hover(|s| s.underline())
            .child("Undo")
            .on_click(cx.listener(|m, _: &ClickEvent, _, cx| m.stands.update(cx, |s, cx| s.undo_delete(cx))));
        div().flex().flex_row().gap(px(10.)).pl(px(10.)).child(shell::muted("Deleted")).child(undo)
    }

    /// The box, with "Delete" under it for a remark that is there already.
    fn being_written(&self, w: &Writing, cx: &mut Context<Self>) -> Div {
        let delete = w.id.map(|id| {
            shell::pressable(div().id("delete-remark"), Role::Button, "Delete the remark")
                .text_size(px(11.5))
                .text_color(c(colors::ACCENT))
                .hover(|s| s.underline())
                // The box would be done with before the click is over.
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .child("Delete")
                .on_click(cx.listener(move |m, _: &ClickEvent, _, cx| m.delete(id, cx)))
        });
        div().w_full().flex().flex_col().items_start().gap(px(4.)).child(w.jot.clone()).children(delete)
    }

    fn card(&self, i: &Seen, cx: &mut Context<Self>) -> AnyElement {
        let id = i.of.id;
        if let Some(w) = self.writing.as_ref().filter(|w| w.id == Some(id)) {
            return self.being_written(w, cx).into_any_element();
        }
        if i.deleted {
            return self.undo(cx).into_any_element();
        }
        let gone = i.passage.is_none();
        shell::pressable(div().id(SharedString::from(format!("remark-{id}"))), Role::Button, format!("Remark: {}", i.of.text))
            .w_full()
            .px(px(10.))
            .py(px(2.))
            .border_l_2()
            .border_color(c(colors::BORDER))
            .hover(|s| s.border_color(c(colors::BORDER_STRONG)))
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(c(colors::TEXT_STATUS))
            .child(i.of.text.clone())
            .children(gone.then(|| shell::muted("Its passage is gone").text_size(px(11.5))))
            .on_click(cx.listener(move |m, _: &ClickEvent, window, cx| m.write(Some(id), None, window, cx)))
            .into_any_element()
    }

    fn mark(&self, i: &Seen, cx: &mut Context<Self>) -> AnyElement {
        let id = i.of.id;
        let name = "Open the remark";
        shell::icon_button(SharedString::from(format!("mark-{id}")), IconName::MessageSquareText, MARK, colors::TEXT_MUTED, name)
            .on_click(cx.listener(move |m, _: &ClickEvent, window, cx| m.write(Some(id), None, window, cx)))
            .into_any_element()
    }

    /// What stands beside the text on a page that is `page` wide with `free` of it at each side of the lines, which begin
    /// `top` below its edge. In focus mode, `alone`, only what is being written. The times of a video stand nearer to the
    /// edge than the remarks.
    pub(super) fn draw(
        &self,
        page: f32,
        free: f32,
        top: f32,
        alone: bool,
        times: Option<Times>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut times = times.filter(|_| !alone);
        let remarks = self.stands.read(cx).seen(BesideKind::Remark, cx);
        let width = (free - GAP - EDGE - times.as_ref().map_or(0., |t| t.width + 8.)).min(WIDEST);
        let roomy = width >= LEAST;
        let lane = |right: f32, width: f32, things: Vec<(Position, AnyElement)>, under: bool, held: Option<usize>| {
            let things = things.into_iter().map(|(at, el)| (at.block, at.offset, Thing::There(el))).collect();
            let things = beside_text(&self.editor, things).holding(held);
            let things = if under { things.under() } else { things };
            div().absolute().top(px(top)).bottom_0().right(px(right)).w(px(width)).child(things).into_any_element()
        };
        let mut beside = Vec::new();
        // The one with the keyboard in it.
        let mut held = None;
        if !alone {
            for i in &remarks {
                let Some(at) = i.beside else { continue };
                if roomy {
                    if self.writing.as_ref().is_some_and(|w| w.id == Some(i.of.id)) {
                        held = Some(beside.len());
                    }
                    beside.push((at, self.card(i, cx)));
                } else if !i.deleted {
                    beside.push((at, self.mark(i, cx)));
                }
            }
        }
        // What a new one is about.
        let new = self.writing.as_ref().and_then(|w| w.about.as_ref()?.1.now(&self.editor.read(cx).editor));
        if roomy && !alone
            && let Some((w, new)) = self.writing.as_ref().filter(|w| w.id.is_none()).zip(new)
        {
            held = Some(beside.len());
            beside.push((new.anchor, self.being_written(w, cx).into_any_element()));
        }
        let mut drawn = Vec::new();
        if roomy && !beside.is_empty() {
            drawn.push(lane(free - GAP - width, width, beside, false, held));
            drawn.extend(times.map(|t| t.lane(free, Some(GAP + width), top, Vec::new(), cx)));
            return drawn;
        }
        // On a narrow page there is one lane for both.
        let both = |t: &Times| !beside.is_empty() && free - MARK - 8. < t.right(free, None) + t.width;
        if times.as_ref().is_some_and(both)
            && let Some(t) = times.take()
        {
            let marks = std::mem::take(&mut beside).into_iter().map(|(at, el)| (at.block, at.offset, el)).collect();
            drawn.push(t.lane(free, None, top, marks, cx));
        }
        if !beside.is_empty() {
            drawn.push(lane((free - MARK - 4.).max(EDGE - 4.), MARK, beside, false, None));
        }
        drawn.extend(times.map(|t| t.lane(free, None, top, Vec::new(), cx)));
        // Over the text, under the passage it is about.
        let deleted = remarks.iter().find(|i| i.deleted && self.dismissed != Some(i.of.id) && !alone);
        let (at, el) = match (&self.writing, deleted) {
            (Some(w), _) => {
                let there = remarks.iter().find(|i| Some(i.of.id) == w.id);
                let ends = |i: &Seen| i.passage.map(|p| p.head).or(i.beside);
                (there.and_then(ends).or(new.map(|p| p.head)), self.being_written(w, cx))
            }
            (None, Some(i)) => (i.beside, self.undo(cx)),
            (None, None) => return drawn,
        };
        let Some(at) = at else { return drawn };
        let card = div()
            .id("open-remark")
            .w_full()
            .occlude()
            .p(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .shadow_lg()
            .on_mouse_down_out(cx.listener(|m, _, _, cx| {
                m.dismissed = m.stands.read(cx).deleted;
                cx.notify();
            }))
            .child(el);
        drawn.push(lane(EDGE, (page - 2. * EDGE).min(WIDEST + 20.), vec![(at, card.into_any_element())], true, self.writing.as_ref().map(|_| 0)));
        drawn
    }
}

impl EssayScreen {
    /// A remark about the passage that is selected or the sentence at the cursor; or the one that is there already.
    pub fn write_remark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ed = &self.editor.read(cx).editor;
        let selection = ed.selection();
        let stands = self.stands.read(cx);
        let there = stands.of(BesideKind::Remark).filter(|i| stands.deleted != Some(i.of.id)).map(|i| i.of.id).find(|id| {
            let at_cursor = |p: Selection| {
                let order = |p: Position| (ed.doc.index_of(p.block), p.offset);
                order(p.anchor) <= order(selection.head) && order(selection.head) <= order(p.head)
            };
            selection.is_collapsed() && stands.passage(*id, cx).is_some_and(at_cursor)
        });
        let passage = ed.passage_meant().filter(|p| stands.quote(p, cx).is_some());
        if there.is_none() && passage.is_none() {
            return set_status(window, cx, "Put the cursor in a sentence, or select a passage, to write a remark about it.");
        }
        self.uncover_text(cx);
        self.editor.update(cx, |v, cx| v.make_room_under_caret(px(170.), cx));
        self.margin.update(cx, |m, cx| match there {
            Some(id) => m.write(Some(id), None, window, cx),
            None => m.write(None, passage, window, cx),
        });
    }
}
