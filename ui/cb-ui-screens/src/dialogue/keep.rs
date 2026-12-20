//! Keeping what a dialogue worked out: the AI finds the points that were reached, and the ones the writer ticks become
//! notes. Nothing is kept by itself.

use cb_types::{
    CoreEvent, DialogueId, HarvestResult, InsightCandidate, InsightKind, JobId, NoticeLevel, RewordedPoint, TurnId, TurnRole,
};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{PageCommand, Screen, ScreenView, WorkingLine};
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Task, WeakEntity, Window,
    div,
};

use super::{DialogueScreen, shown};
use crate::{KeepWorkedOut, Submit, set_status, with_workspace};

pub(crate) const CONTEXT: &str = "KeepPoints";

/// The writer has to have said so much before there can be anything to keep.
const LEAST_SAID: usize = 2;

pub(crate) fn palette_commands() -> Vec<PageCommand> {
    vec![PageCommand {
        label: "Keep what you worked out",
        about: |screen, _| matches!(screen, Screen::Dialogue { id: Some(_) }),
        action: std::rc::Rc::new(KeepWorkedOut),
    }]
}

const ALL_KEPT: &str = "You have kept everything that was worked out so far.";

/// The points found in a dialogue, and the turn it ended with then. They stay when the dialog is closed, until something
/// more is said. What was changed in them goes over into the next list. Without a turn the dialogue could not be read,
/// and these are only the ones from before.
pub(super) type Found = (Option<TurnId>, Entity<Keep>);

impl DialogueScreen {
    /// Lists what was worked out, to keep some of it.
    pub fn keep_worked_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = self.view.as_ref().filter(|_| self.has_name()) else { return };
        if self.is_busy() {
            return set_status(window, cx, "The reply has to be written first");
        }
        let (id, last) = (v.id, shown(v).last().map(|t| t.id));
        let said = shown(v).filter(|t| t.role == TurnRole::User).count();
        let found = self.found.as_ref().filter(|(at, _)| *at == last).map(|(_, keep)| keep.clone());
        let me = cx.entity().downgrade();
        with_workspace(window, cx, move |ws, window, cx| {
            let cannot = match ws.ai_note() {
                _ if said < LEAST_SAID => Some("There is nothing to keep yet.".to_string()),
                Some(note) => Some(format!("{note}, so the dialogue can't be read. See Local AI in Settings.")),
                None => None,
            };
            let keep = found.unwrap_or_else(|| cx.new(|cx| Keep::new(me, id, last, cannot, window, cx)));
            let focus = keep.read(cx).focus.clone();
            ws.show_overlay(ScreenView { view: keep.into(), focus: Some(focus) }, window, cx);
        });
    }

    /// The points that were put in other words and are not kept.
    pub(super) fn reworded(&self, cx: &App) -> Vec<RewordedPoint> {
        match &self.found {
            Some((_, keep)) => keep.read(cx).points.iter().filter_map(|p| p.reworded(cx)).collect(),
            None => self.carried.clone(),
        }
    }

    /// The points with these texts are notes now. They are not offered again, however they were worded at first.
    fn were_kept(&mut self, texts: &[String], at_first: Vec<String>, cx: &mut Context<Self>) {
        self.kept.extend(texts.iter().cloned().chain(at_first));
        self.carried.retain(|p| !texts.contains(&p.text));
        if let Some((_, keep)) = &self.found {
            keep.update(cx, |keep, cx| keep.take_out(texts, cx));
        }
    }
}

/// A point that can be kept.
pub struct Point {
    found: InsightCandidate,
    /// What stood in the box at first: the writer's own words, or the AI's.
    first: String,
    pub text: Entity<TextareaState>,
    pub ticked: bool,
    _changed: Subscription,
}

impl Point {
    fn new(found: InsightCandidate, window: &mut Window, cx: &mut Context<Keep>) -> Self {
        let first = as_found(&found).to_owned();
        Self::with_words(found, first, window, cx)
    }

    /// A point with the words the writer gave it in an earlier list.
    fn carried(p: RewordedPoint, window: &mut Window, cx: &mut Context<Keep>) -> Self {
        Point { ticked: p.ticked, ..Self::with_words(p.point, p.text, window, cx) }
    }

    fn with_words(found: InsightCandidate, words: String, window: &mut Window, cx: &mut Context<Keep>) -> Self {
        let first = as_found(&found).to_owned();
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 8).default_value(words));
        let changed = cx.subscribe(&text, |keep: &mut Keep, text, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                // Nobody works on a point they do not want.
                keep.points.iter_mut().filter(|p| p.text == text).for_each(|p| p.ticked = true);
                cx.notify();
            }
        });
        Point { found, first, text, ticked: false, _changed: changed }
    }

    fn now(&self, cx: &App) -> String {
        self.text.read(cx).value().trim().to_string()
    }

    /// The point with the words the writer gave it, if they are others.
    fn reworded(&self, cx: &App) -> Option<RewordedPoint> {
        let text = self.now(cx);
        (!text.is_empty() && text != self.first.trim())
            .then(|| RewordedPoint { point: self.found.clone(), text, ticked: self.ticked })
    }

    /// Whether the writer said it like that, or has since changed how it is said.
    pub fn is_own(&self, cx: &App) -> bool {
        self.found.user_words.is_some() || self.now(cx) != self.first.trim()
    }

    fn to_keep(&self, cx: &App) -> Option<InsightCandidate> {
        let text = Some(self.now(cx)).filter(|t| self.ticked && !t.is_empty())?;
        let user_words = self.is_own(cx).then(|| text.clone());
        Some(InsightCandidate { statement: text, user_words, ..self.found.clone() })
    }
}

/// What stands in the box of a point at first.
fn as_found(p: &InsightCandidate) -> &str {
    p.user_words.as_deref().filter(|w| !w.trim().is_empty()).unwrap_or(&p.statement)
}

/// The dialog.
pub struct Keep {
    dialogue: WeakEntity<DialogueScreen>,
    id: DialogueId,
    /// The turn the dialogue ends with.
    last: Option<TurnId>,
    focus: FocusHandle,
    pub points: Vec<Point>,
    /// Why there is nothing to tick.
    pub nothing: Option<String>,
    /// Why they were not kept.
    error: Option<String>,
    saving: bool,
    /// Dropped with the dialog, which stops the AI.
    reading: Option<Reading>,
}

/// The AI is reading the dialogue.
struct Reading {
    line: Entity<WorkingLine>,
    _told: Subscription,
    _found: Task<()>,
}

impl Keep {
    fn new(
        dialogue: WeakEntity<DialogueScreen>,
        id: DialogueId,
        last: Option<TurnId>,
        cannot: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut keep = Keep {
            dialogue,
            id,
            last,
            focus: cx.focus_handle(),
            points: Vec::new(),
            nothing: cannot,
            error: None,
            saving: false,
            reading: None,
        };
        match keep.nothing.take() {
            None => keep.read(window, cx),
            Some(why) => keep.unread(why, window, cx),
        }
        keep
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let job = JobId::new();
        let line = cx.new(|cx| WorkingLine::named("Reading the dialogue…", cx));
        let told = cb_ui_kit::events::subscribe(cx, {
            let line = line.clone();
            move |_, ev, cx| match ev {
                CoreEvent::Working { job: of, now } if *of == job => line.update(cx, |line, cx| line.tell(*now, cx)),
                _ => {}
            }
        });
        let found = cb_ui_kit::core(cx).harvest(self.id, job);
        let found = cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            this.update_in(cx, |keep, window, cx| {
                keep.reading = None;
                match found {
                    Ok(found) => keep.list(found, window, cx),
                    Err(e) => keep.unread(format!("{}. {}", e.title, e.detail), window, cx),
                }
                cx.notify();
            })
            .ok();
        });
        self.reading = Some(Reading { line, _told: told, _found: found });
    }

    /// The line that shows how far the reading is.
    pub fn working(&self) -> Option<&Entity<WorkingLine>> {
        self.reading.as_ref().map(|r| &r.line)
    }

    /// There is no new list. What was changed in the one before is still there to be kept.
    fn unread(&mut self, why: String, window: &mut Window, cx: &mut Context<Self>) {
        // So that it is read the next time.
        self.last = None;
        self.list(HarvestResult::default(), window, cx);
        match self.points.is_empty() {
            true => self.nothing = Some(why),
            false => self.error = Some(why),
        }
    }

    fn list(&mut self, found: HarvestResult, window: &mut Window, cx: &mut Context<Self>) {
        let dialogue = self.dialogue.upgrade();
        let changed = dialogue.as_ref().map(|d| d.read(cx).reworded(cx)).unwrap_or_default();
        let kept = dialogue.map(|d| d.read(cx).kept.clone()).unwrap_or_default();
        let mut new = found.insights;
        new.retain(|p| !p.is_among(&kept));
        new.retain(|p| !changed.iter().any(|c| [c.text.trim(), as_found(&c.point).trim()].contains(&as_found(p).trim())));
        let changed: Vec<_> = changed.into_iter().map(|p| Point::carried(p, window, cx)).collect();
        self.points = changed.into_iter().chain(new.into_iter().map(|p| Point::new(p, window, cx))).collect();
        if self.points.is_empty() {
            let why = if kept.is_empty() { "There is nothing new to keep in this dialogue." } else { ALL_KEPT };
            self.nothing = Some(why.into());
            return;
        }
        // What is changed in them now is the writer's: closing the dialog must not lose it.
        let found = (self.last, cx.entity());
        self.dialogue.update(cx, |d, _| d.found = Some(found)).ok();
    }

    pub fn tick(&mut self, ix: usize, on: bool, cx: &mut Context<Self>) {
        if let Some(p) = self.points.get_mut(ix) {
            p.ticked = on;
            cx.notify();
        }
    }

    /// The points with these texts are notes now. The others stay, with what was changed in them.
    fn take_out(&mut self, texts: &[String], cx: &mut Context<Self>) {
        self.saving = false;
        self.points.retain(|p| !texts.contains(&p.now(cx)));
        if self.points.is_empty() {
            self.nothing = Some(ALL_KEPT.into());
        }
        cx.notify();
    }

    /// Makes notes of the points that are ticked.
    pub fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picks: Vec<_> = self.points.iter().filter_map(|p| p.to_keep(cx)).collect();
        if picks.is_empty() || std::mem::replace(&mut self.saving, true) {
            return;
        }
        self.error = None;
        let texts: Vec<String> = picks.iter().map(|p| p.statement.clone()).collect();
        let sent = self.points.iter().filter(|p| p.to_keep(cx).is_some());
        let at_first = sent.flat_map(|p| [p.first.clone(), p.found.statement.clone()]).collect();
        let kept = cb_ui_kit::core(cx).save_insights(self.id, picks);
        let (dialogue, id) = (self.dialogue.clone(), self.id);
        cx.spawn_in(window, async move |this, cx| {
            let kept = kept.await;
            cx.update(|window, cx| match kept {
                Ok(notes) => {
                    this.update(cx, |keep, cx| keep.take_out(&texts, cx)).ok();
                    if dialogue.update(cx, |d, cx| d.were_kept(&texts, at_first, cx)).is_err() {
                        cb_ui_kit::unsent::kept(id, &texts, cx);
                    }
                    let said = match notes.len() {
                        1 => "Note kept. You find it in your Common Book.".to_string(),
                        n => format!("{n} notes kept. You find them in your Common Book."),
                    };
                    with_workspace(window, cx, move |ws, window, cx| {
                        let open = ws.overlay_view().map(gpui_kit::AnyView::entity_id);
                        if open.is_some_and(|open| this.upgrade().is_some_and(|keep| keep.entity_id() == open)) {
                            ws.close_overlay(window, cx);
                        }
                        ws.tell(said, NoticeLevel::Success, cx);
                    });
                }
                Err(e) => {
                    let why = format!("Not kept: {}. {}", e.title, e.detail);
                    this.update(cx, |keep, cx| {
                        keep.saving = false;
                        keep.error = Some(why);
                        cx.notify();
                    })
                    .ok();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn render_point(&self, ix: usize, p: &Point, cx: &mut Context<Self>) -> AnyElement {
        let by = if p.is_own(cx) { "Your words" } else { "Worded by the AI" };
        let tick = Checkbox::new(("keep-point", ix))
            .checked(p.ticked)
            .accessibility_label(format!("Keep: {}", p.now(cx)))
            .on_change(cx.listener(move |keep, on: &bool, _, cx| keep.tick(ix, *on, cx)));
        div()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(10.))
            .child(div().pt(px(10.)).child(tick))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(Textarea::new(&p.text).aria_label("Text of the note"))
                    .child(shell::muted(by).pl(px(2.))),
            )
            .into_any_element()
    }

    fn render_points(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = Vec::new();
        for (ix, p) in self.points.iter().enumerate() {
            let question = |p: &Point| p.found.kind == InsightKind::Question;
            let first_open = question(p) && !self.points[..ix].iter().any(question);
            rows.extend(first_open.then(|| shell::muted("Still open").pt(px(4.)).into_any_element()));
            rows.push(self.render_point(ix, p, cx));
        }
        let any = self.points.iter().any(|p| p.ticked);
        div()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(shell::muted("Tick what should become a note. You can change the words first."))
            .child(
                cb_ui_kit::scrolls(div().id("points").min_h_0().pr(px(14.)).flex().flex_col().gap(px(12.)).children(rows)),
            )
            .children(self.error.clone().map(|e| div().text_size(px(12.5)).text_color(c(colors::ERROR)).child(e)))
            .child(
                div().flex().flex_row().justify_end().gap(px(8.)).child(close_button("Cancel")).child(
                    Button::new("keep-points")
                        .label(if self.saving { "Keeping…" } else { "Keep" })
                        .tooltip("Keep what is ticked (Ctrl+Enter)")
                        .small()
                        .primary()
                        .disabled(!any || self.saving)
                        .on_click(cx.listener(|keep, _, window, cx| keep.keep(window, cx))),
                ),
            )
            .into_any_element()
    }
}

fn close_button(label: &'static str) -> Button {
    Button::new("close-keep").label(label).small().ghost().on_click(|_, window, cx| {
        with_workspace(window, cx, |ws, window, cx| ws.close_overlay(window, cx));
    })
}

impl Render for Keep {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if !self.points.is_empty() {
            self.render_points(cx)
        } else {
            let (says, label) = match (&self.nothing, &self.reading) {
                (None, Some(r)) => (r.line.clone().into_any_element(), "Cancel"),
                (why, _) => {
                    let why = why.clone().unwrap_or_default();
                    (shell::muted(why).line_height(px(19.)).into_any_element(), "Close")
                }
            };
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(says)
                .child(div().flex().flex_row().justify_end().child(close_button(label)))
                .into_any_element()
        };
        div()
            .id("keep-worked-out")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|keep, _: &Submit, window, cx| keep.keep(window, cx)))
            .w(px(600.))
            .max_h(px(560.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .text_color(c(colors::TEXT))
            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child("Keep what you worked out"))
            .child(body)
    }
}
