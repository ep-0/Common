//! The panel of a question: the notes that bear on it, a few good ones. What is known shows at once, then more are
//! looked for quietly. The person has the last word: they leave notes out and put others in.

use std::collections::{HashMap, HashSet};

use cb_types::{CoreEvent, EntryId, EntryKind, EntrySummary};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::ScreenView;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, div,
};

use super::{BookScreen, offer_line, section_label};
use crate::{InsertPicker, cut, set_status, with_workspace};

/// Notes shown before "Show all".
const SHOWN: usize = 5;
/// A question up to this long is a title as it is.
const TITLE: usize = 100;

pub struct BearsOn {
    question: EntryId,
    /// Which words of the question the notes were looked for with.
    version: u32,
    book: WeakEntity<BookScreen>,
    /// Those that were left out here are still among them, so that nothing moves.
    rows: Vec<EntrySummary>,
    out: HashSet<EntryId>,
    /// What was known before has been read.
    known: bool,
    looking: bool,
    all: bool,
    /// For the button on each note, which shows while the keyboard is on it.
    focus: HashMap<EntryId, FocusHandle>,
    _looking: Option<Task<()>>,
    _reading: Option<Task<()>>,
    _events: Subscription,
}

impl BearsOn {
    fn new(question: EntryId, version: u32, book: WeakEntity<BookScreen>, cx: &mut Context<Self>) -> Self {
        let events = cb_ui_kit::events::subscribe(cx, |b: &mut Self, ev, cx| {
            let here = |id: &EntryId| b.rows.iter().any(|r| r.id == *id);
            let read = match ev {
                CoreEvent::GatheredChanged(of) => *of == b.question,
                CoreEvent::EntryUpdated(s) => here(&s.id),
                CoreEvent::EntryRemoved(id) => here(id),
                CoreEvent::EntryRestored(_) => true,
                _ => false,
            };
            if read {
                b.read(cx);
            }
        });
        let mut b = BearsOn {
            question,
            version,
            book,
            rows: Vec::new(),
            out: HashSet::new(),
            known: false,
            looking: false,
            all: false,
            focus: HashMap::new(),
            _looking: None,
            _reading: None,
            _events: events,
        };
        b.look(cx);
        b
    }

    /// The notes that are shown, without those that were left out.
    pub fn notes(&self) -> Vec<EntrySummary> {
        self.rows.iter().filter(|r| !self.out.contains(&r.id)).cloned().collect()
    }

    /// Shows what is known, then looks for more. Going to another note ends it.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = true;
        let (core, question) = (cb_ui_kit::core(cx), self.question);
        self._looking = Some(cx.spawn(async move |this, cx| {
            let known = core.gathered(question).await;
            let there = this.update(cx, |b, cx| {
                b.known = true;
                b.take(known.unwrap_or_default(), cx);
            });
            if there.is_err() {
                return;
            }
            let found = core.gather_for(question).await;
            this.update(cx, |b, cx| {
                b.looking = false;
                if let Ok(found) = found {
                    b.take(found, cx);
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let known = cb_ui_kit::core(cx).gathered(self.question);
        self._reading = Some(cx.spawn(async move |this, cx| {
            if let Ok(known) = known.await {
                this.update(cx, |b, cx| b.take(known, cx)).ok();
            }
        }));
    }

    /// New notes come after those that are there already, so that nothing moves while the person reads.
    fn take(&mut self, now: Vec<EntrySummary>, cx: &mut Context<Self>) {
        let out = &self.out;
        self.rows.retain_mut(|r| match now.iter().find(|n| n.id == r.id) {
            Some(n) => {
                r.clone_from(n);
                true
            }
            None => out.contains(&r.id),
        });
        for n in now {
            if !self.rows.iter().any(|r| r.id == n.id) {
                self.rows.push(n);
            }
        }
        cx.notify();
    }

    pub fn leave_out(&mut self, note: EntryId, out: bool, window: &mut Window, cx: &mut Context<Self>) {
        if out {
            self.out.insert(note);
        } else {
            self.out.remove(&note);
        }
        // The button that was pressed goes, and the keyboard must not go with it.
        self.book.read_with(cx, |b, _| b.panel.clone()).ok().inspect(|panel| panel.focus(window, cx));
        let said = cb_ui_kit::core(cx).leave_out(self.question, note, out);
        self.say(said, window, cx);
        cx.notify();
    }

    /// Puts a note in by hand: on top, where it is seen.
    pub(crate) fn put(&mut self, note: EntrySummary, window: &mut Window, cx: &mut Context<Self>) {
        let said = cb_ui_kit::core(cx).put_to(self.question, note.id);
        self.out.remove(&note.id);
        self.rows.retain(|r| r.id != note.id);
        self.rows.insert(0, note);
        self.say(said, window, cx);
        cx.notify();
    }

    /// Waits for what the person said to be kept. If it is not, what is known is shown again.
    fn say(&mut self, said: cb_api::Pending<()>, window: &mut Window, cx: &mut Context<Self>) {
        let keeping = cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = said.await {
                this.update_in(cx, |b, window, cx| {
                    b.out.clear();
                    b.read(cx);
                    set_status(window, cx, e.title);
                })
                .ok();
            }
        });
        keeping.detach();
    }

    pub fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (bears, question) = (cx.entity(), self.question);
        let picker = cx.new(|cx| InsertPicker::for_question(bears, question, window, cx));
        let focus = picker.read(cx).focus(cx);
        with_workspace(window, cx, move |ws, window, cx| {
            ws.show_overlay(ScreenView { view: picker.into(), focus: Some(focus) }, window, cx)
        });
    }

    /// The picker is done: the keyboard goes back to the note.
    pub(crate) fn back(&self, cx: &gpui_kit::App) -> Option<FocusHandle> {
        self.book.read_with(cx, |b, _| b.panel.clone()).ok()
    }

    fn row(&self, ix: usize, r: &EntrySummary, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let id = r.id;
        let out = self.out.contains(&id);
        let group: SharedString = format!("bears-{ix}").into();
        let text = div()
            .flex_1()
            .min_w_0()
            .text_size(px(12.5))
            .line_height(px(19.))
            .text_color(c(colors::TEXT_BODY))
            .line_clamp(2)
            .child(r.display_text.clone());
        let note = |el: gpui_kit::Stateful<gpui_kit::Div>| {
            el.py(px(4.)).flex().flex_row().gap(px(8.)).rounded(px(5.)).child(shell::icon(IconName::FileText, 14., colors::TEXT_MUTED))
        };
        let row = div().id(SharedString::from(format!("bears-on-{id}"))).relative();
        if out {
            let back = cx.listener(move |b, _, window, cx| b.leave_out(id, false, window, cx));
            // The note still takes its place, so the ones under it stay where they are.
            return row
                .child(note(div().id("left-out")).invisible().child(text))
                .child(
                    div()
                        .id("said")
                        .absolute()
                        .left_0()
                        .top(px(4.))
                        .role(Role::Status)
                        .child(offer_line("Left out", "leave-out-undo", "Undo", "Undo: put the note back", back)),
                )
                .into_any_element();
        }
        let short = cut(&r.display_text, 60);
        let has_focus = self.focus.get(&id).is_some_and(|f| f.contains_focused(window, cx));
        let button = Button::new("leave-out")
            .label("Leave out")
            .accessibility_label(format!("Leave out: {short}"))
            .xsmall()
            .ghost()
            .on_click(cx.listener(move |b, _, window, cx| b.leave_out(id, true, window, cx)));
        row.group(group.clone())
            .child(
                note(shell::pressable(div().id("open"), Role::Button, r.display_text.clone()))
                    .hover(|s| s.bg(c(colors::HOVER)))
                    .child(text)
                    .on_click(cx.listener(move |b, _, _, cx| {
                        b.book.update(cx, |book, cx| book.select(id, cx)).ok();
                    })),
            )
            .child(
                // Over the row's corner, so a row that is not pointed at leaves no gap for it.
                div()
                    .absolute()
                    .right(px(4.))
                    .bottom(px(4.))
                    .rounded(px(6.))
                    .bg(c(colors::POPOVER))
                    .border_1()
                    .border_color(c(colors::BORDER))
                    .children(self.focus.get(&id).map(|f| div().track_focus(f).child(button)))
                    .opacity(if has_focus { 1. } else { 0. })
                    .group_hover(group, |s| s.opacity(1.)),
            )
            .into_any_element()
    }
}

impl Render for BearsOn {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for r in &self.rows {
            self.focus.entry(r.id).or_insert_with(|| cx.focus_handle());
        }
        let shown = if self.all { self.rows.len() } else { SHOWN.min(self.rows.len()) };
        let rows: Vec<_> = self.rows.iter().take(shown).enumerate().map(|(ix, r)| self.row(ix, r, window, cx)).collect();
        let quiet = match (self.rows.is_empty(), self.looking) {
            (true, true) => Some("Looking through your notes…"),
            (true, false) => Some("Nothing in your notes bears on this yet."),
            _ => None,
        };
        let button = |id: &'static str, label: &'static str| Button::new(id).label(label).xsmall().ghost();
        div()
            .id("bears-on-this")
            .pt(px(12.))
            .border_t_1()
            .border_color(c(colors::BORDER))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(section_label("Bears on this"))
            .children(rows)
            .children(quiet.filter(|_| self.known).map(|text| {
                div().id("bears-quiet").role(Role::Status).aria_label(text).child(shell::muted(text))
            }))
            .child(
                div()
                    .ml(px(-8.))
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(4.))
                    .children((self.rows.len() > SHOWN).then(|| {
                        button("bears-all", if self.all { "Show fewer" } else { "Show all" }).on_click(cx.listener(|b, _, _, cx| {
                            b.all = !b.all;
                            cx.notify();
                        }))
                    }))
                    .child(button("bears-add", "Add a note…").on_click(cx.listener(|b, _, window, cx| b.open_picker(window, cx))))
                    .children((self.rows.len() > self.out.len()).then(|| {
                        button("bears-essay", "New essay from these").on_click(cx.listener(|b, _, window, cx| {
                            let notes = b.notes();
                            b.book.update(cx, |book, cx| book.essay_on_question(notes, window, cx)).ok();
                        }))
                    })),
            )
    }
}

impl BookScreen {
    /// Gathers what bears on the open note, if that is a question.
    pub(super) fn gather(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref().filter(|d| d.summary.kind == EntryKind::Question) else {
            self.bears = None;
            return;
        };
        let (question, version) = (d.summary.id, d.originals.iter().map(|o| o.version).max().unwrap_or(1));
        if let Some(there) = self.bears.as_ref().filter(|b| b.read(cx).question == question) {
            return there.update(cx, |b, cx| {
                if std::mem::replace(&mut b.version, version) != version {
                    b.look(cx);
                }
            });
        }
        let book = cx.weak_entity();
        self.bears = Some(cx.new(|cx| BearsOn::new(question, version, book, cx)));
    }

    /// Begins an essay with these notes in it, which has the open question as its title.
    fn essay_on_question(&mut self, notes: Vec<EntrySummary>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(q) = self.detail.as_ref().map(|d| &d.summary) else { return };
        let words = q.display_text.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = if words.chars().count() <= TITLE { words } else { q.title.clone() };
        self.essay_from(notes, Some(title), window, cx);
    }
}
