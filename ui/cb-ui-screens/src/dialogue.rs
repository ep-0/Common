//! Dialogue screen (studio-ui.md §4.7). A new dialogue is one box asking what is on the writer's
//! mind; after the first message it becomes a transcript with the same box under it. The way of
//! talking (open, Socratic, …) is a small menu in the box, next to the moves the partner offers.
//! A reply is shown once it is complete. Until then a line in its place says what the AI is doing; the dialogue itself is
//! read when the reply begins and when it is over.
//!
//! TODO(prototype): Alt+1..4 for moves, phase strip, challenge/use-book controls, context panel and meter, seed card,
//! thinking rows.

mod begin;
mod change;
mod copy;
mod depth;
mod header;
pub mod keep;
mod lesson;
mod unsent;

use std::time::Duration;

use cb_api::{CoreApi, CoreError, Pending};
use cb_types::{
    Challenge, CoreEvent, DialogueControl, DialogueEvent, DialogueId, DialogueMode, DialogueView, Seed, StartDialogue,
    TurnId, TurnOptions, TurnRole, TurnStatus,
};
pub(crate) use cb_types::dialogue_title as title_from;
use cb_ui_kit::{AnswerNow, NameBox, Screen, WorkingLine};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    Anchor, AnyView, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    Task, Window, div, point,
};

use crate::{GoToChapter, KeepWorkedOut, NARROW, RenameDialogue, Submit, set_status, with_workspace};

pub const CONTEXT: &str = "Dialogue";

/// The column the transcript and the box share.
const COLUMN: f32 = 680.;
/// What is between two turns.
const GAP: f32 = 20.;

/// The box has room for so many lines when little is in it, and grows with the text ...
const ROWS: usize = 3;
/// ... until it takes this part of the window. Only a longer message scrolls in it.
const MOST: f32 = 0.5;
/// Before anything was said it may take the whole page, but for this: the tabs, the question over it and the buttons.
const AROUND: f32 = 270.;
/// At least so much of a reply is in sight under the message it answers.
const BEGINNING: f32 = 100.;

/// The note or passage a dialogue is about is folded to so many lines when it is longer than that.
const FOLDED_LINES: usize = 6;
const FOLDED_CHARS: usize = 480;

/// The core says when a reply is over. While one is being written the dialogue is still looked at this often, in case that
/// was missed.
const LOOK: Duration = Duration::from_secs(5);
/// It could not be read and is tried again after this long.
const AGAIN: Duration = Duration::from_millis(250);
/// So many looks may fail in a row before it is said.
const MAX_MISSED: u32 = 8;

const MODES: [(DialogueMode, &str, &str); 6] = [
    (DialogueMode::Open, "Open conversation", "Think out loud with a patient partner."),
    (DialogueMode::Socratic, "Socratic", "Questions that test what you believe and why."),
    (DialogueMode::DevilsAdvocate, "Devil's advocate", "The strongest case against your view."),
    (DialogueMode::Steelman, "Steelman", "Build the best version of an opposing view."),
    (DialogueMode::Clarify, "Clarify", "Pin down what you actually mean."),
    (DialogueMode::EssayCritic, "Essay critic", "A careful reader's response to a draft."),
];

fn mode_label(m: DialogueMode) -> String {
    MODES.iter().find(|(pm, ..)| *pm == m).map(|(_, n, _)| n.to_string()).unwrap_or_else(|| format!("{m:?}"))
}

/// What the box says as long as nothing is in it, before and after something was said.
const FIRST_WORDS: &str = "A question, a half-formed idea, something you read";
/// It is in one line, so that a narrow box has room for less.
const FEWER_WORDS: &str = "A question, a half-formed idea";
const NEXT_WORDS: &str = "Reply";

/// What is said when another answer was asked for and was stopped, or broke off, before it was whole.
const STAYS: &str = "The earlier answer stays.";
const BROKE_STAYS: &str = "The new answer could not be finished. The earlier one stays.";

/// The turns the reader sees. A dialogue may begin with the AI: the turn that asked for that is not one.
fn shown(v: &DialogueView) -> impl Iterator<Item = &cb_types::Turn> {
    v.turns.iter().filter(|t| {
        t.status != TurnStatus::Superseded && !(t.role == TurnRole::User && t.content.trim().is_empty())
    })
}

/// A reply that is being written, and the line that stands in its place.
struct Writing {
    turn: TurnId,
    line: Entity<WorkingLine>,
    _hurry: gpui_kit::Subscription,
}

/// Where the transcript goes the next time it is drawn. It keeps its place otherwise, and its end in sight if it was.
enum Go {
    /// To the last message and the reply to it.
    Last,
    /// Nowhere, although it gets longer.
    Nowhere,
}

pub struct DialogueScreen {
    pub view: Option<DialogueView>,
    pub mode: DialogueMode,
    /// How long the AI may take.
    choice: depth::Choice,
    /// Recent notes a dialogue can begin with, once they were asked for.
    pub notes: Option<Vec<String>>,
    pub composer: Entity<TextareaState>,
    /// How wide the page is.
    wide: f32,
    /// The most lines the box shows in a window of this height.
    rows: usize,
    pub transcript: ScrollHandle,
    go: Option<Go>,
    /// All of a long note or passage is shown.
    unfolded: bool,
    _subs: Vec<gpui_kit::Subscription>,
    busy: bool,
    /// The lesson's hint or next question was asked for and isn't there yet.
    lesson_speaks: bool,
    writing: Option<Writing>,
    /// The reply that was asked for last in place of another, or the rest of one, until it is over.
    asked_again: Option<TurnId>,
    /// How the last reply ended.
    ended: Option<(TurnId, TurnStatus)>,
    /// Another answer was asked for and did not come: said under the one that is still there.
    stays: Option<&'static str>,
    /// The dialogue this screen was opened on, until it has been read.
    opening: Option<DialogueId>,
    pub error: Option<String>,
    /// The last message is in the box to be changed.
    changing: Option<change::Changing>,
    /// What was found to keep, as long as nothing more is said.
    found: Option<keep::Found>,
    /// What the points said that were kept as notes since it was opened.
    kept: Vec<String>,
    /// Points that were put in other words when this dialogue was open before.
    carried: Vec<cb_types::RewordedPoint>,
    renaming: Option<(Entity<NameBox>, gpui_kit::Subscription)>,
    _poll: Option<Task<()>>,
}

impl DialogueScreen {
    pub fn new(id: Option<DialogueId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| {
            let words = if id.is_some() { NEXT_WORDS } else { FIRST_WORDS };
            TextareaState::new(window, cx).auto_grow(ROWS, ROWS).placeholder(words)
        });
        let sub = cx.subscribe_in(&composer, window, |this, _, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: true, .. } = ev {
                this.submit(window, cx);
            }
        });
        let events = cb_ui_kit::events::hub(cx);
        let told = cx.subscribe_in(&events, window, |this, _, ev: &CoreEvent, window, cx| {
            this.on_core_event(ev, window, cx);
        });
        let settings = cb_ui_kit::core(cx).settings();
        cx.spawn(async move |this, cx| {
            if let Ok(s) = settings.await {
                this.update(cx, |this, cx| {
                    this.choice.is_saved(s.dialogue.depth);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        let mut s = DialogueScreen {
            view: None,
            mode: DialogueMode::Open,
            choice: depth::Choice::default(),
            notes: None,
            composer,
            wide: f32::INFINITY,
            rows: ROWS,
            transcript: ScrollHandle::new(),
            go: None,
            unfolded: false,
            _subs: vec![sub, told],
            busy: false,
            lesson_speaks: false,
            writing: None,
            asked_again: None,
            ended: None,
            stays: None,
            opening: id,
            error: None,
            changing: None,
            found: None,
            kept: Vec::new(),
            carried: Vec::new(),
            renaming: None,
            _poll: None,
        };
        s.take_unsent(id, window, cx);
        s.read_times(cx);
        match id {
            Some(id) => s.refresh(id, window, cx),
            // So the first answer does not wait for the model to load.
            None => cb_ui_kit::core(cx).prewarm(cb_types::ModelRole::Primary),
        }
        s
    }

    pub fn set_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |c, cx| c.set_value(text.to_string(), window, cx));
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    pub fn composer_focus(&self, cx: &App) -> FocusHandle {
        self.composer.focus_handle(cx)
    }

    /// Reads the dialogue, and looks at it again from time to time while the last turn is being written. A dialogue that
    /// cannot be read any more is said to be so: it never waits for ever.
    fn refresh(&mut self, id: DialogueId, window: &mut Window, cx: &mut Context<Self>) {
        let core = cb_ui_kit::core(cx);
        self._poll = Some(cx.spawn_in(window, async move |this, cx| {
            let mut missed = 0;
            loop {
                let wait = match core.dialogue(id).await {
                    Ok(v) => {
                        missed = 0;
                        let writing = v.turns.last().is_some_and(|t| t.status == TurnStatus::Streaming);
                        let open = this.update_in(cx, |s, window, cx| s.show(v, window, cx)).is_ok();
                        if !open || !writing {
                            return;
                        }
                        LOOK
                    }
                    Err(_) if missed < MAX_MISSED => {
                        missed += 1;
                        AGAIN
                    }
                    Err(e) => {
                        this.update(cx, |s, cx| {
                            s.busy = false;
                            s.writing = None;
                            s.error = Some(format!("This dialogue can't be read right now: {}", e.title));
                            cx.notify();
                        })
                        .ok();
                        return;
                    }
                };
                cx.background_executor().timer(wait).await;
            }
        }));
    }

    /// Takes over what the core has of the dialogue.
    fn show(&mut self, v: DialogueView, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = v.turns.last().is_some_and(|t| t.status == TurnStatus::Streaming);
        self.opening = None;
        self.follow(&v, window, cx);
        if self.view.as_ref().is_none_or(|old| old.title != v.title) {
            let view: AnyView = cx.entity().into();
            let title = v.title.clone();
            with_workspace(window, cx, move |ws, _, cx| ws.set_title_for(&view, title, cx));
        }
        let said = |v: &DialogueView| shown(v).filter(|t| t.role == TurnRole::User).last().map(|t| t.id);
        let end = |v: &DialogueView| shown(v).last().map(|t| (t.id, t.status == TurnStatus::Streaming));
        let go = match &self.view {
            None => true,
            Some(old) if said(old) != said(&v) => true,
            // Nobody who reads something further up is taken away from it by a reply.
            Some(old) => end(old) != end(&v) && self.end_in_sight(px(40.)),
        };
        if go {
            self.go = Some(Go::Last);
        }
        crate::from_lesson::remember(cb_types::WorkRef::Dialogue(v.id), v.lesson.is_some(), cx);
        self.view = Some(v);
        self.invite(window, cx);
        if self.wants_notes() && self.notes.is_none() {
            self.load_notes(cx);
        }
        cx.notify();
    }

    /// Shows how the reply is getting on that is being written, if there is one. If one is over that was to take the place
    /// of another and is not there, that other one has stayed.
    fn follow(&mut self, v: &DialogueView, window: &mut Window, cx: &mut Context<Self>) {
        let writing = v.turns.last().filter(|t| t.status == TurnStatus::Streaming).map(|t| t.id);
        let now = v.writing.unwrap_or_default();
        let Some(turn) = writing else {
            self.writing = None;
            let gone = self.asked_again.take().filter(|turn| !shown(v).any(|t| t.id == *turn));
            if let Some(turn) = gone {
                let broke = matches!(self.ended, Some((t, TurnStatus::Failed | TurnStatus::Partial)) if t == turn);
                self.stays = Some(if broke { BROKE_STAYS } else { STAYS });
            }
            return;
        };
        match &self.writing {
            Some(w) if w.turn == turn => w.line.update(cx, |line, cx| line.tell(now, cx)),
            _ => {
                let line = cx.new(|cx| WorkingLine::new(now, cx));
                let hurry = cx.subscribe_in(&line, window, |s, _, _: &AnswerNow, window, cx| s.hurry(window, cx));
                self.writing = Some(Writing { turn, line, _hurry: hurry });
            }
        }
    }

    /// The line in place of the reply that is being written.
    pub fn working(&self) -> Option<&Entity<WorkingLine>> {
        self.writing.as_ref().map(|w| &w.line)
    }

    /// What is said under an answer that another one was to replace.
    pub fn stays(&self) -> Option<&'static str> {
        self.stays
    }

    /// Whether the transcript is at its end, or not further from it than `near`.
    fn end_in_sight(&self, near: Pixels) -> bool {
        self.transcript.max_offset().y + self.transcript.offset().y <= near
    }

    /// Before the transcript is drawn: it goes to the last message, or keeps its end in sight when the box under it has
    /// grown or the window has changed.
    fn place(&mut self, window: &mut Window) {
        match self.go.take() {
            Some(Go::Last) => self.go_to_last(window),
            Some(Go::Nowhere) => {}
            // Less than a pixel: whoever leaves the end slowly must not be brought back to it.
            None if self.end_in_sight(gpui_kit::px(0.5)) => self.transcript.scroll_to_bottom(),
            None => {}
        }
    }

    /// Shows the last message from its first line, with the reply under it. Of a message that leaves no room for the
    /// beginning of the reply as much is shown as there is room for.
    fn go_to_last(&self, window: &mut Window) {
        let Some(v) = &self.view else { return };
        let roles: Vec<TurnRole> = shown(v).map(|t| t.role).collect();
        let Some(last) = roles.len().checked_sub(1) else { return };
        let said = roles.iter().rposition(|r| *r == TurnRole::User).filter(|ix| ix + 1 >= last).unwrap_or(last);
        let before = usize::from(!v.seed_text.is_empty());
        let transcript = self.transcript.clone();
        // How long they are is known once they were drawn.
        window.on_next_frame(move |window, _| {
            let turn = |ix: usize| transcript.bounds_for_item(before + ix);
            let (Some(said), Some(reply)) = (turn(said), turn(last)) else { return };
            let page = transcript.bounds();
            let top = (said.top() - px(GAP)).max(reply.top() + px(BEGINNING) - page.size.height);
            transcript.set_offset(point(px(0.), (page.top() - top).min(px(0.))));
            window.refresh();
        });
    }

    /// What the empty box says.
    fn invite(&self, window: &mut Window, cx: &mut Context<Self>) {
        let words = match self.nothing_said() {
            true if self.wide < NARROW => FEWER_WORDS,
            true => FIRST_WORDS,
            false => NEXT_WORDS,
        };
        self.composer.update(cx, |c, cx| c.set_placeholder(words, window, cx));
    }

    /// Goes by the width the page has now.
    fn fit_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was = std::mem::replace(&mut self.wide, crate::page_width(cx.entity_id(), window, cx));
        if (was < NARROW) != (self.wide < NARROW) && self.opening.is_none() {
            self.invite(window, cx);
        }
    }

    /// Lets the box grow as far as the window has room for it.
    fn fit_composer(&mut self, window: &Window, cx: &mut Context<Self>) {
        let line = window.rem_size() * 1.25;
        let window = window.viewport_size().height;
        let half = window * MOST;
        let most = if self.nothing_said() { half.max(window - px(AROUND)) } else { half };
        let rows = ((most / line) as usize).max(ROWS);
        if rows != self.rows {
            self.rows = rows;
            self.composer.update(cx, |c, cx| c.set_auto_grow(ROWS, rows, cx));
        }
    }

    fn on_core_event(&mut self, ev: &CoreEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            CoreEvent::SettingsChanged(s) => self.choice.is_saved(s.dialogue.depth),
            CoreEvent::Dialogue(DialogueEvent::Working { turn, now, .. }) => {
                if let Some(w) = self.writing.as_ref().filter(|w| w.turn == *turn) {
                    w.line.update(cx, |line, cx| line.tell(*now, cx));
                }
                return;
            }
            CoreEvent::Dialogue(DialogueEvent::TurnFinished { dialogue, turn, status, .. }) => {
                if self.view.as_ref().map(|v| v.id).or(self.opening) != Some(*dialogue) {
                    return;
                }
                self.ended = Some((*turn, *status));
                self.refresh(*dialogue, window, cx);
                self.read_times(cx);
                return;
            }
            CoreEvent::Dialogue(DialogueEvent::Renamed { dialogue, title }) => {
                let Some(v) = self.view.as_mut().filter(|v| v.id == *dialogue) else { return };
                v.title.clone_from(title);
            }
            _ => return,
        }
        cx.notify();
    }

    /// Nothing stands there yet: the page asks what is on the writer's mind.
    fn nothing_said(&self) -> bool {
        match &self.view {
            None => self.opening.is_none(),
            Some(v) => v.seed_text.is_empty() && shown(v).next().is_none(),
        }
    }

    /// Only the first words of a way to discuss stand there, and there is nothing they could be about.
    fn wants_notes(&self) -> bool {
        let Some(v) = &self.view else { return false };
        let mut turns = shown(v).peekable();
        v.seed_text.is_empty() && turns.peek().is_some() && turns.all(|t| t.role == TurnRole::Assistant)
    }

    fn load_notes(&mut self, cx: &mut Context<Self>) {
        let pending = cb_ui_kit::core(cx).query_entries(begin::recent_notes());
        cx.spawn(async move |this, cx| {
            let notes = pending.await.map(|p| begin::worth_offering(p.items)).unwrap_or_default();
            this.update(cx, |s, cx| {
                s.notes = Some(notes);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// What every reply is asked for with.
    fn options(&self) -> TurnOptions {
        TurnOptions { depth: Some(self.depth()), ..TurnOptions::default() }
    }

    /// Something is sent: what was said about the last try is over.
    fn begin_sending(&mut self) {
        self.busy = true;
        self.error = None;
        self.stays = None;
    }

    /// Asks for the last reply again, or for the rest of it.
    fn ask_again(
        &mut self,
        how: impl FnOnce(&dyn CoreApi, DialogueId, TurnOptions) -> Pending<TurnId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.view.as_ref().map(|v| v.id).filter(|_| !self.busy) else { return };
        self.begin_sending();
        let pending = how(&*cb_ui_kit::core(cx), id, self.options());
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| {
                match r {
                    Ok(turn) => {
                        s.asked_again = Some(turn);
                        s.refresh(id, window, cx);
                    }
                    Err(e) => {
                        s.busy = false;
                        s.error = Some(e.to_string());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.send(None, window, cx);
    }

    /// A way to discuss was chosen in the menu. Text in the box is sent in it; with an empty box the AI speaks first.
    /// Plain discussion says nothing by itself.
    pub fn choose_mode(&mut self, mode: DialogueMode, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.view.as_ref().map_or(self.mode, |v| v.mode);
        self.mode = mode;
        cx.notify();
        let id = self.view.as_ref().map(|v| v.id);
        if self.busy {
            // The next reply follows it.
            let Some(id) = id else { return };
            let p = cb_ui_kit::core(cx).dialogue_control(id, DialogueControl::SwitchMode(mode));
            self.after(id, p, window, cx);
            return;
        }
        let text = self.composer.read(cx).value().trim().to_string();
        if !text.is_empty() {
            self.composer.update(cx, |c, cx| c.set_value("", window, cx));
            self.ask(text, true, None, Some(mode), window, cx);
            return;
        }
        let core = cb_ui_kit::core(cx);
        match id {
            Some(id) if mode != before => {
                self.begin_sending();
                let p = core.open_in_mode(id, mode, self.options());
                self.after(id, async move { p.await.map(drop) }, window, cx);
            }
            None if mode != DialogueMode::Open => self.start(None, window, cx),
            _ => {}
        }
    }

    /// Sends the composer text (a move chip may send with empty text).
    pub fn send(&mut self, move_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        if (text.is_empty() && (move_id.is_none() || self.view.is_none())) || self.busy {
            return;
        }
        self.composer.update(cx, |c, cx| c.set_value("", window, cx));
        self.ask(text, true, move_id, None, window, cx);
    }

    /// Says `text` for the writer (one of their own notes). What is in the box stays there.
    pub fn say(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy {
            self.ask(text, false, None, None, window, cx);
        }
    }

    /// Asks for a reply to `text`, in `mode` if another one was chosen with it. `typed`: it came out of the box, and
    /// goes back there if it could not be sent.
    fn ask(
        &mut self,
        text: String,
        typed: bool,
        move_id: Option<String>,
        mode: Option<DialogueMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.view.as_ref().map(|v| v.id) else {
            self.start(Some(text), window, cx);
            return;
        };
        self.begin_sending();
        let changing = self.changing.take_if(|_| typed);
        if let Some(changing) = &changing {
            self.put_in_box(changing.before.clone(), window, cx);
        }
        let changed = changing.map(|c| c.turn);
        let sent = typed.then(|| cb_ui_kit::unsent::send(Some(id), &text, cx));
        let core = cb_ui_kit::core(cx);
        let options = TurnOptions { move_id, ..self.options() };
        cx.spawn_in(window, async move |this, cx| {
            let sending = async {
                if let Some(mode) = mode {
                    core.dialogue_control(id, DialogueControl::SwitchMode(mode)).await?;
                }
                match changed {
                    Some(turn) => core.edit_and_resend(id, turn, text.clone(), options).await,
                    None => core.send_turn(id, text.clone(), options).await,
                }
            };
            let r: Result<TurnId, CoreError> = sending.await;
            // It may be stored although something went wrong after that.
            let now = match (&r, changed) {
                (Err(_), Some(_)) => core.dialogue(id).await.ok(),
                _ => None,
            };
            unsent::settle(sent, r.is_err(), &this, cx);
            this.update_in(cx, |s, window, cx| match (r, changed) {
                (Ok(_), _) => s.refresh(id, window, cx),
                (Err(e), Some(turn)) => s.not_changed(turn, now, text, e.to_string(), window, cx),
                (Err(e), None) => s.not_sent(if typed { &text } else { "" }, e.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Begins the dialogue, with what the writer said or with the AI's first words in `self.mode`.
    fn start(&mut self, first: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_sending();
        let sent = first.as_deref().map(|text| cb_ui_kit::unsent::send(None, text, cx));
        let pending = cb_ui_kit::core(cx).start_dialogue(StartDialogue {
            mode: self.mode,
            seed: Seed::None,
            title: first.as_deref().map(title_from),
            first_message: first.clone(),
            challenge: Challenge::Gentle,
            use_book: true,
            depth: Some(self.depth()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            unsent::settle(sent, r.is_err(), &this, cx);
            this.update_in(cx, |s, window, cx| match r {
                Ok(v) => {
                    let id = v.id;
                    let view: AnyView = cx.entity().into();
                    with_workspace(window, cx, move |ws, _, cx| {
                        ws.set_screen_for(&view, Screen::Dialogue { id: Some(id) }, cx);
                    });
                    s.show(v, window, cx);
                    s.refresh(id, window, cx);
                }
                Err(e) => {
                    set_status(window, cx, "Couldn't start the dialogue");
                    if first.is_none() {
                        s.mode = DialogueMode::Open;
                    }
                    s.not_sent(first.as_deref().unwrap_or_default(), e.to_string(), window, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Looks at the dialogue again after `change`, and says why if it could not be made.
    fn after(
        &mut self,
        id: DialogueId,
        change: impl Future<Output = Result<(), CoreError>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let failed = change.await.err();
            this.update_in(cx, |s, window, cx| {
                s.error = failed.map(|e| e.to_string());
                s.refresh(id, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Says why a message did not go out and gives it back.
    fn not_sent(&mut self, typed: &str, why: String, window: &mut Window, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(why);
        self.composer.update(cx, |c, cx| {
            let text = crate::put_back(typed, &c.value(), "\n\n");
            let end = text.len();
            c.set_value(text, window, cx);
            c.set_selected_range(end..end, cx);
        });
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.view.as_ref().map(|v| v.id) {
            let p = cb_ui_kit::core(cx).stop_turn(id);
            cx.spawn(async move |_, _| {
                let _ = p.await;
            })
            .detach();
        }
    }

    /// The thinking ends here, and the answer is written from what there is.
    fn hurry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.view.as_ref().map(|v| v.id) else { return };
        let pending = cb_ui_kit::core(cx).hurry_turn(id);
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = pending.await {
                cx.update(|window, cx| set_status(window, cx, e.to_string())).ok();
            }
        })
        .detach();
    }

    /// The way of talking: a quiet menu with one line on each.
    fn render_mode_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mode = self.view.as_ref().map(|v| v.mode).unwrap_or(self.mode);
        let label = mode_label(mode);
        let me = cx.entity().downgrade();
        Button::new("mode-button")
            .label(label.clone())
            .accessibility_label(format!("Way of talking: {label}"))
            .tooltip("How your partner talks with you")
            .small()
            .ghost()
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                MODES.iter().fold(menu.min_w(px(300.)), |menu, (m, name, blurb)| {
                    let (m, me) = (*m, me.clone());
                    menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .py(px(3.))
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(13.)).child(*name))
                                .child(shell::muted(*blurb))
                        })
                        .accessibility_label(format!("{name}. {blurb}"))
                        .checked(m == mode)
                        .on_click(move |_, window, cx| {
                            me.update(cx, |s, cx| s.choose_mode(m, window, cx)).ok();
                        }),
                    )
                })
            })
    }

    /// What the AI can be asked to do next, over the box. Nothing as long as there is nothing to do it to, or while a
    /// reply is being written.
    fn render_moves(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let v = self.view.as_ref().filter(|_| !self.busy && !self.nothing_said() && !self.wants_notes())?;
        if self.is_changing() {
            return None;
        }
        let lesson = self.lesson_buttons(cx);
        let moves = v.state.moves.iter().take(4 - lesson.len()).enumerate().map(|(ix, (id, label))| {
            let id = id.clone();
            Button::new(("move", ix))
                .label(label.clone())
                .small()
                .ghost()
                .text_color(c(colors::TEXT_NAV))
                .on_click(cx.listener(move |s, _, window, cx| s.send(Some(id.clone()), window, cx)))
        });
        let moves: Vec<_> = lesson.into_iter().chain(moves).collect();
        (!moves.is_empty()).then(|| div().flex().flex_row().flex_wrap().gap(px(4.)).children(moves))
    }

    /// The box to write in, with the two menus and Send (or Stop).
    fn render_composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let name = match () {
            () if self.is_changing() => "Your last message",
            () if self.nothing_said() => "What's on your mind?",
            () => "Reply",
        };
        div()
            .w_full()
            .max_w(px(COLUMN))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(self.error.clone().map(|e| div().text_size(px(12.)).text_color(c(colors::ERROR)).child(e)))
            .children(self.render_moves(cx))
            .children(self.render_changing(cx))
            .child(
                div()
                    .capture_action(cx.listener(Self::on_up))
                    .capture_action(cx.listener(Self::on_escape))
                    .p(px(8.))
                    .rounded(px(12.))
                    .bg(c(colors::POPOVER))
                    .border_1()
                    .border_color(c(colors::BORDER_STRONG))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(Textarea::new(&self.composer).appearance(false).aria_label(name))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(self.render_mode_menu(cx))
                                    .child(self.render_depth_menu(cx)),
                            )
                            .child(if self.busy {
                                Button::new("stop")
                                    .icon(gpui_kit::assets::IconName::Square)
                                    .label("Stop")
                                    .small()
                                    .ghost()
                                    .on_click(cx.listener(|s, _, _, cx| s.stop(cx)))
                            } else {
                                Button::new("send")
                                    .label("Send")
                                    .tooltip("Send (Ctrl+Enter)")
                                    .small()
                                    .primary()
                                    .on_click(cx.listener(|s, _, window, cx| s.submit(window, cx)))
                            }),
                    ),
            )
    }

    fn render_start(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .px(px(crate::margin(self.wide)))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(18.))
            .child(
                div()
                    .w_full()
                    .max_w(px(COLUMN))
                    .px(px(4.))
                    .font_family(cb_ui_kit::families(cx).prose)
                    .text_size(px(28.))
                    .line_height(px(36.))
                    .text_color(c(colors::TEXT_STRONG))
                    .child("What's on your mind?"),
            )
            .child(self.render_composer(cx))
            // Keeps the box over the middle of the page, as long as it leaves room for that.
            .child(div().h(px(102.)).min_h_0())
            .into_any_element()
    }

    /// The note, the passage or the idea the dialogue is about.
    fn render_seed(&self, text: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let long = text.chars().count() > FOLDED_CHARS || text.lines().count() > FOLDED_LINES;
        let folded = long && !self.unfolded;
        // Folded, it runs on: only lines that are wrapped count for `line_clamp`.
        let words = if folded {
            let text = if self.is_about_an_idea() { lesson::in_short(text) } else { text };
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            div().line_clamp(FOLDED_LINES).text_ellipsis().child(words)
        } else {
            div().children(crate::plain::plain("seed", text))
        };
        let fold = long.then(|| {
            Button::new("unfold")
                .label(if self.unfolded { "Show less" } else { "Show all" })
                .small()
                .ghost()
                .ml(px(-8.))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.unfolded = !s.unfolded;
                    s.go = Some(Go::Nowhere);
                    cx.notify();
                }))
        });
        shell::card()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.))
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(c(colors::TEXT_NAV))
            .children(self.is_about_an_idea().then(|| shell::muted("From the lessons")))
            .child(words)
            .children(fold)
    }

    /// The quiet line under a turn. Under the last one, when no whole reply came, what can be done about it.
    fn render_state(
        &self,
        text: String,
        t: &cb_types::Turn,
        can_retry: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let partly = t.role == TurnRole::Assistant && !t.content.trim().is_empty();
        let more = (can_retry && partly && t.status != TurnStatus::Failed).then(|| {
            Button::new("continue-reply").label("Continue").small().ghost().on_click(
                cx.listener(|s, _, window, cx| s.ask_again(|core, id, _| core.continue_reply(id), window, cx)),
            )
        });
        let again = can_retry.then(|| {
            Button::new("try-again").label("Try again").small().ghost().on_click(cx.listener(|s, _, window, cx| {
                s.ask_again(|core, id, o| core.regenerate(id, o), window, cx)
            }))
        });
        div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(div().mr(px(4.)).child(shell::muted(text)))
            .children(more)
            .children(again)
    }

    /// Before the dialogue this screen was opened on has been read.
    fn render_opening(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let failed = self.error.clone().map(|e| {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(shell::muted(e))
                .child(Button::new("open-again").label("Try again").small().ghost().on_click(cx.listener(
                    |s, _, window, cx| {
                        s.error = None;
                        if let Some(id) = s.opening {
                            s.refresh(id, window, cx);
                        }
                        cx.notify();
                    },
                )))
        });
        let page = div().flex_1().px(px(crate::margin(self.wide))).flex().items_center().justify_center();
        page.children(failed).into_any_element()
    }

    fn render_transcript(&self, v: &DialogueView, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let prose = cb_ui_kit::families(cx).prose;
        let last = shown(v).last().map(|t| t.id);
        let changeable = self.changeable().map(|t| t.id).filter(|_| !self.is_changing());
        let notes = self.notes.as_deref().filter(|n| !n.is_empty() && self.wants_notes() && !self.busy);
        let notes = notes.map(|n| begin::render(n, cx));
        // One of these is one item of the transcript: `go_to_last` counts them.
        let item = || div().flex_none().w_full().max_w(px(COLUMN));
        let turns = shown(v).map(|t| {
            let writing = t.status == TurnStatus::Streaming;
            let state = match t.status {
                _ if writing => None,
                TurnStatus::Cancelled => Some("Stopped.".to_string()),
                // A message the app closed on before its reply was begun.
                _ if t.role == TurnRole::User && Some(t.id) == last && !self.busy => Some("No reply yet.".to_string()),
                _ => t.problem.clone(),
            };
            let state = state.map(|s| self.render_state(s, t, Some(t.id) == last && !self.busy, cx).into_any_element());
            let line = self.writing.as_ref().filter(|w| w.turn == t.id).map(|w| w.line.clone().into_any_element());
            let stays = self.stays.filter(|_| Some(t.id) == last).map(|s| shell::muted(s).into_any_element());
            let el = match t.role {
                TurnRole::User => div()
                    .group("said")
                    .flex()
                    .items_center()
                    .justify_end()
                    .children((changeable == Some(t.id)).then(|| self.render_pencil("said".into(), cx)))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(540.))
                            .px(px(14.))
                            .py(px(10.))
                            .rounded(px(12.))
                            .bg(c(colors::HOVER))
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .text_color(c(colors::TEXT))
                            .child(copy::as_written(t)),
                    ),
                TurnRole::Assistant => div()
                    .font_family(prose.clone())
                    .text_size(px(17.))
                    .line_height(px(29.))
                    .text_color(c(colors::TEXT_BODY))
                    // A reply appears when it is complete.
                    .children((!writing).then(|| copy::formatted(t)).into_iter().flatten()),
                TurnRole::Note => shell::muted("").child(copy::as_written(t)),
            };
            let el = if writing { el.into_any_element() } else { self.with_menu(el.into_any_element(), t, cx) };
            item().flex().flex_col().gap(px(6.)).child(el).children(state.or(line)).children(stays)
        });
        let turns: Vec<_> = turns.collect();
        let seed = (!v.seed_text.is_empty()).then(|| item().child(self.render_seed(&v.seed_text, cx)));
        let margin = crate::margin(self.wide);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                cb_ui_kit::scrolls(
                    div()
                        .id("transcript")
                        .role(Role::Log)
                        .aria_label("Dialogue")
                        .flex_1()
                        .min_h_0()
                        .capture_any_mouse_down(cx.listener(Self::selecting))
                        .px(px(margin))
                        .py(px(24.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(GAP))
                        .children(seed)
                        .children(turns)
                        .children(notes.map(|n| item().child(n))),
                ).tracked(&self.transcript),
            )
            .child(div().px(px(margin)).pb(px(16.)).pt(px(8.)).flex().justify_center().child(self.render_composer(cx)))
            .into_any_element()
    }
}

impl Render for DialogueScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit_page(window, cx);
        self.fit_composer(window, cx);
        self.place(window);
        let body = match self.view.clone() {
            Some(v) if !self.nothing_said() => self.render_transcript(&v, cx),
            None if self.opening.is_some() => self.render_opening(cx),
            _ => self.render_start(cx),
        };
        div()
            .id("dialogue")
            .key_context(CONTEXT)
            .on_action(cx.listener(|s, _: &Submit, window, cx| s.submit(window, cx)))
            .on_action(cx.listener(|s, _: &RenameDialogue, window, cx| s.rename(window, cx)))
            .on_action(cx.listener(|s, _: &KeepWorkedOut, window, cx| s.keep_worked_out(window, cx)))
            .on_action(cx.listener(|s, _: &GoToChapter, window, cx| s.go_to_chapter(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_header(cx))
            .child(body)
    }
}
