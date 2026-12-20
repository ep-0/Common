//! The argument of the essay, in the side panel: its steps in their order, and the objections to it. Every word of both is
//! the writer's, or was kept by them. A click goes to the passage.

use cb_richtext::Selection;
use cb_types::{Beside, BesideId, BesideKind, Standing};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_richtext::RichTextView;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div,
};

use super::critic::{discuss_point, shortened};
use super::jot::{Jot, JotDone};
use super::passages::Words;
use super::stands::{Seen, Stands, Typed};
use super::{EssayScreen, Pane};
use crate::set_status;

pub struct Argument {
    essay: WeakEntity<EssayScreen>,
    editor: Entity<RichTextView>,
    stands: Entity<Stands>,
    /// The boxes for a new step and a new objection.
    pub step: Entity<Jot>,
    pub objection: Entity<Jot>,
    /// The ids what is in them will have.
    new: [BesideId; 2],
    /// What the objection in the box is about, if it was begun from a passage, and how that begins.
    about: Option<(super::stands::About, String)>,
    /// The one whose words are being changed.
    pub changing: Option<(BesideId, Entity<Jot>, Subscription)>,
    _subs: [Subscription; 3],
}

impl Argument {
    pub(super) fn new(
        essay: WeakEntity<EssayScreen>,
        editor: Entity<RichTextView>,
        stands: Entity<Stands>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let step = cx.new(|cx| Jot::staying("Add a step…", window, cx));
        let objection = cx.new(|cx| Jot::staying("Write an objection…", window, cx));
        let subs = [
            cx.subscribe_in(&step, window, |s, _, done, window, cx| s.done(BesideKind::Step, done, window, cx)),
            cx.subscribe_in(&objection, window, |s, _, done, window, cx| s.done(BesideKind::Objection, done, window, cx)),
            cx.observe(&stands, |_, _, cx| cx.notify()),
        ];
        Argument { essay, editor, stands, step, objection, new: [BesideId::new(), BesideId::new()], about: None, changing: None, _subs: subs }
    }

    /// Enter or Escape in one of the two boxes.
    fn done(&mut self, kind: BesideKind, done: &JotDone, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        match done {
            JotDone::Keep { text, .. } => {
                let objects = kind == BesideKind::Objection;
                let about = self.about.take_if(|_| objects).map(|(about, _)| about);
                let (id, text) = (std::mem::replace(&mut self.new[usize::from(objects)], BesideId::new()), text.clone());
                self.essay.update(cx, |e, cx| e.keep_beside_as(id, kind, text, about, window, cx)).ok();
            }
            // What is typed stays, with its passage.
            JotDone::Leave { .. } => {
                if self.objection.read(cx).typed(cx).is_none() {
                    self.about = None;
                }
                self.back_to_text(window, cx);
            }
        }
    }

    /// What is typed in the boxes.
    pub(super) fn typed(&self, cx: &App) -> Vec<Typed> {
        let about = self.about.as_ref().map(|a| a.0.0.clone());
        let new = [(BesideKind::Step, &self.step, self.new[0], None), (BesideKind::Objection, &self.objection, self.new[1], about)];
        let new = new.into_iter().filter_map(|(kind, jot, id, about)| Some(Typed { id, kind, text: jot.read(cx).typed(cx)?, about }));
        let changing = self.changing.as_ref().and_then(|(id, jot, _)| {
            let kind = self.stands.read(cx).get(*id)?.of.kind;
            Some(Typed { id: *id, kind, text: jot.read(cx).typed(cx)?, about: None })
        });
        new.chain(changing).collect()
    }

    fn back_to_text(&self, window: &mut Window, cx: &mut Context<Self>) {
        let text = gpui_kit::Focusable::focus_handle(self.editor.read(cx), cx);
        window.focus(&text, cx);
    }

    /// The passage is objected to: the box for it, with the passage over it.
    pub(super) fn object_to(&mut self, passage: &Selection, window: &mut Window, cx: &mut Context<Self>) {
        self.about = self.stands.read(cx).quote(passage, cx).map(|about| {
            let begins = shortened(&about.0.words);
            (about, begins)
        });
        self.objection.update(cx, |j, cx| j.focus(window, cx));
        cx.notify();
    }

    /// Every numbered premise of the essay as a step.
    pub fn begin_with_premises(&mut self, cx: &mut Context<Self>) {
        let ed = &self.editor.read(cx).editor;
        let premises: Vec<(String, Selection)> = ed.doc.blocks.iter().filter(|b| b.premise_label().is_some()).filter_map(|b| {
            let text = ed.doc.with_numbers(&b.inline).replace(cb_richtext::inline::ATOM_CHAR, "").trim().to_owned();
            let at = |offset| cb_richtext::Position { block: b.id, offset };
            (!text.is_empty()).then(|| (text, Selection { anchor: at(0), head: at(b.inline.len()) }))
        }).collect();
        self.stands.update(cx, |s, cx| {
            for (text, passage) in premises {
                let about = s.quote(&passage, cx);
                s.add(BesideKind::Step, text, about, cx);
            }
        });
    }

    /// Changes the words in place.
    pub fn change(&mut self, id: BesideId, window: &mut Window, cx: &mut Context<Self>) {
        // Another one that is being changed is kept first.
        if let Some((other, jot, _)) = self.changing.take()
            && let Some(text) = jot.read(cx).typed(cx)
        {
            self.stands.update(cx, |st, cx| st.change(other, |b| b.text = text, cx));
        }
        let Some(text) = self.stands.read(cx).get(id).map(|i| i.of.text.clone()) else { return };
        let jot = cx.new(|cx| Jot::new(&text, "Change the words", window, cx));
        let sub = cx.subscribe_in(&jot, window, move |s, _, done: &JotDone, window, cx| {
            s.changing = None;
            let by_key = match done {
                JotDone::Keep { text, by_key } => {
                    let text = text.clone();
                    s.stands.update(cx, |st, cx| {
                        if text.is_empty() { st.delete(id, cx) } else { st.change(id, |b| b.text = text, cx) }
                    });
                    *by_key
                }
                JotDone::Leave { by_key } => *by_key,
            };
            if by_key {
                s.back_to_text(window, cx);
            }
            cx.notify();
        });
        self.changing = Some((id, jot, sub));
        cx.notify();
    }

    /// Selects a passage in the text.
    fn show(&self, passage: Option<Selection>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(passage) = passage else { return };
        self.editor.update(cx, |v, cx| v.show_passage(passage, window, cx));
        self.essay.update(cx, |e, cx| e.uncover_text(cx)).ok();
    }

    /// Links something to the passage at the cursor.
    pub fn link(&mut self, id: BesideId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(passage) = self.passage_at_cursor(window, cx) {
            self.stands.update(cx, |s, cx| s.join(id, passage, cx));
        }
    }

    pub fn answered_here(&mut self, id: BesideId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(passage) = self.passage_at_cursor(window, cx) {
            self.stands.update(cx, |s, cx| s.settle(id, Standing::Answered, Some(passage), cx));
        }
    }

    fn passage_at_cursor(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Selection> {
        let passage = self.editor.read(cx).editor.passage_meant();
        let passage = passage.filter(|p| self.stands.read(cx).quote(p, cx).is_some());
        if passage.is_none() {
            set_status(window, cx, "Put the cursor in the sentence that is meant, or select the passage.");
        }
        passage
    }

    /// A dialogue that begins with the objection.
    pub fn discuss(&self, id: BesideId, window: &mut Window, cx: &mut Context<Self>) {
        let stands = self.stands.read(cx);
        let Some(of) = stands.get(id).map(|i| i.of.clone()) else { return };
        let passage = stands.passage(id, cx);
        let quote = of.about.map(|q| q.words).unwrap_or_default();
        let words = Words::of_all(&self.editor.read(cx).editor.doc);
        discuss_point(Some(of.doc), &words, |_| passage, &quote, &of.text, window, cx);
    }

    /// The button with what can be done with one of them.
    fn menu(&self, i: &Seen, cx: &mut Context<Self>) -> AnyElement {
        let me = cx.entity().downgrade();
        let Beside { id, kind, standing, follows, .. } = i.of;
        type Do = fn(&mut Argument, BesideId, &mut Window, &mut Context<Argument>);
        Button::new(gpui_kit::SharedString::from(format!("beside-more-{id}")))
            .icon(IconName::Ellipsis)
            .accessibility_label(format!("More: {}", i.of.text))
            .xsmall()
            .ghost()
            .dropdown_menu(move |menu: PopupMenu, _, _| {
                let item = |label: &'static str, f: Do| {
                    let me = me.clone();
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        me.update(cx, |s, cx| f(s, id, window, cx)).ok();
                    })
                };
                let settled = |label: &'static str, f: Do, to: Standing| item(label, f).checked(standing == to);
                let change = item("Change", |s, id, window, cx| s.change(id, window, cx));
                let link = item("Link to the passage at the cursor", |s, id, window, cx| s.link(id, window, cx));
                let delete = item("Delete", |s, id, _, cx| s.stands.update(cx, |st, cx| st.delete(id, cx)));
                if kind == BesideKind::Step {
                    let follow: Do = |s, id, _, cx| s.stands.update(cx, |st, cx| st.change(id, |b| b.follows = !b.follows, cx));
                    return menu
                        .item(change)
                        .item(link)
                        .item(item("Follows from the steps above", follow).checked(follows))
                        .separator()
                        .item(item("Move up", |s, id, _, cx| s.stands.update(cx, |st, cx| st.shift(id, false, cx))))
                        .item(item("Move down", |s, id, _, cx| s.stands.update(cx, |st, cx| st.shift(id, true, cx))))
                        .separator()
                        .item(delete);
                }
                menu.item(settled("Open", |s, id, _, cx| s.settle(id, Standing::Open, cx), Standing::Open))
                    .item(settled("Answered at the cursor", |s, id, window, cx| s.answered_here(id, window, cx), Standing::Answered))
                    .item(settled("Granted", |s, id, _, cx| s.settle(id, Standing::Granted, cx), Standing::Granted))
                    .item(settled("Set aside", |s, id, _, cx| s.settle(id, Standing::SetAside, cx), Standing::SetAside))
                    .separator()
                    .item(item("Discuss", |s, id, window, cx| s.discuss(id, window, cx)))
                    .item(change)
                    .item(link)
                    .separator()
                    .item(delete)
            })
            .into_any_element()
    }

    pub fn settle(&mut self, id: BesideId, to: Standing, cx: &mut Context<Self>) {
        self.stands.update(cx, |st, cx| st.settle(id, to, None, cx));
    }

    /// One of them, with `before` in front of its words.
    fn row(&self, i: &Seen, before: Option<Div>, cx: &mut Context<Self>) -> AnyElement {
        let id = i.of.id;
        if let Some((_, jot, _)) = self.changing.as_ref().filter(|(changing, ..)| *changing == id) {
            return jot.clone().into_any_element();
        }
        if i.deleted {
            let undo = shell::pressable(div().id(("undo-beside", 0_usize)), Role::Button, "Undo deleting")
                .text_size(px(12.5))
                .text_color(c(colors::ACCENT))
                .hover(|s| s.underline())
                .child("Undo")
                .on_click(cx.listener(|s, _: &ClickEvent, _, cx| s.stands.update(cx, |st, cx| st.undo_delete(cx))));
            let row = div().flex().flex_row().items_center().gap(px(10.)).child(shell::muted("Deleted")).child(undo);
            return row.into_any_element();
        }
        let (passage, answer) = (i.passage, i.answer);
        let settled = i.of.standing != Standing::Open;
        let words = div()
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(c(if settled { colors::TEXT_MUTED } else { colors::TEXT_BODY }))
            .child(i.of.text.clone());
        let note = |text: &'static str| shell::muted(text).text_size(px(11.5));
        let words = if passage.is_some() {
            shell::pressable(div().id(gpui_kit::SharedString::from(format!("beside-{id}"))), Role::Button, i.of.text.clone())
                .rounded(px(4.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(words)
                .on_click(cx.listener(move |s, _: &ClickEvent, window, cx| {
                    let passage = s.stands.read(cx).passage(id, cx);
                    s.show(passage, window, cx);
                }))
                .into_any_element()
        } else {
            words.into_any_element()
        };
        let under = match (i.of.kind, &i.of.about, passage.is_some(), i.of.standing) {
            (_, _, _, Standing::Answered) => {
                let shown = shell::pressable(
                    div().id(gpui_kit::SharedString::from(format!("answer-{id}"))),
                    Role::Button,
                    format!("Answered. Go to the answer to: {}", i.of.text),
                );
                let link = shown.text_size(px(11.5)).text_color(c(colors::ACCENT)).hover(|s| s.underline()).child("Answered");
                Some(match answer {
                    Some(_) => div().flex().child(link.on_click(cx.listener(move |s, _: &ClickEvent, window, cx| {
                        let answer = s.stands.read(cx).answer(id, cx);
                        s.show(answer, window, cx);
                    }))),
                    None => note("Answered, in a passage that is gone"),
                })
            }
            (_, _, _, Standing::Granted) => Some(note("Granted")),
            (_, _, _, Standing::SetAside) => Some(note("Set aside")),
            (BesideKind::Step, None, ..) => Some(note("Not in the essay yet")),
            (_, Some(_), false, _) => Some(note("Its passage is gone")),
            _ => None,
        };
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(6.))
            .children(before)
            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(words).children(under))
            .child(self.menu(i, cx))
            .into_any_element()
    }

    fn render_steps(&self, cx: &mut Context<Self>) -> Div {
        let mut rows = Vec::new();
        let mut n = 0;
        for i in &self.stands.read(cx).seen(BesideKind::Step, cx) {
            n += usize::from(!i.deleted);
            if i.of.follows && !i.deleted && n > 1 {
                rows.push(div().h(px(1.)).bg(c(colors::BORDER_STRONG)).into_any_element());
            }
            let number = div()
                .flex_none()
                .min_w(px(18.))
                .text_size(px(13.))
                .line_height(px(19.))
                .text_color(c(colors::TEXT_MUTED))
                .child(format!("{n}."));
            rows.push(self.row(i, (!i.deleted).then_some(number), cx));
        }
        let numbered = self.editor.read(cx).editor.doc.blocks.iter().any(|b| b.premise_label().is_some());
        let begin = (rows.is_empty() && numbered).then(|| {
            Button::new("steps-from-premises")
                .label("Begin with the numbered premises")
                .small()
                .ghost()
                .on_click(cx.listener(|s, _, _, cx| s.begin_with_premises(cx)))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(shell::section_title("Steps"))
            .children(rows)
            .child(self.step.clone())
            .children(begin)
    }

    fn render_objections(&self, cx: &mut Context<Self>) -> Div {
        let mut all = self.stands.read(cx).seen(BesideKind::Objection, cx);
        all.sort_by_key(|i| i.of.standing != Standing::Open);
        let mut rows = Vec::new();
        for i in &all {
            rows.push(self.row(i, None, cx));
        }
        let about = self.about.as_ref().map(|(_, begins)| {
            shell::muted(format!("About \u{201c}{begins}\u{201d}")).line_height(px(17.))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(shell::section_title("Objections"))
            .children(rows)
            .children(about)
            .child(self.objection.clone())
    }
}

impl Render for Argument {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().flex().flex_col().gap(px(22.)).child(self.render_steps(cx)).child(self.render_objections(cx))
    }
}

impl EssayScreen {
    /// Keeps something beside the essay, making its file if there is none.
    pub(super) fn keep_beside(
        &mut self,
        kind: BesideKind,
        text: String,
        about: Option<super::stands::About>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keep_beside_as(BesideId::new(), kind, text, about, window, cx);
    }

    /// The same with an id it was given before.
    pub(super) fn keep_beside_as(
        &mut self,
        id: BesideId,
        kind: BesideKind,
        text: String,
        about: Option<super::stands::About>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Without a file it waits there for one, also when making it does not work the first time.
        self.stands.update(cx, |st, cx| st.add_as(id, kind, text, about, cx));
        if self.doc.is_none() {
            self.with_file(window, cx, |_, _, _, _| {});
        }
    }

    /// Opens the argument with an objection to the passage at the cursor begun.
    pub fn write_objection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let passage = self.editor.read(cx).editor.passage_meant();
        // The box is in the side panel.
        crate::leave_focus_mode(window, cx);
        self.set_pane(Pane::Argument, cx);
        let argument = self.argument.clone();
        // When the box is there.
        cx.defer_in(window, move |_, window, cx| {
            argument.update(cx, |a, cx| match passage {
                Some(passage) => a.object_to(&passage, window, cx),
                None => a.objection.update(cx, |j, cx| j.focus(window, cx)),
            });
        });
    }
}
