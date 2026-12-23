//! Something to read on the web, a page or a PDF, beside the notes on it: what a lesson leads to. It is shown by the web
//! view of Windows (`webview.rs`). Its links lead on within its site, others open in the browser.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use cb_types::{Chapter, NoticeLevel};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Workspace, shell};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement as _, IntoElement,
    Keystroke, OperatingSystem, ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div,
};

use crate::from_lesson::{self, InLesson, lesson_with};
use crate::online;
use crate::video::message;
use crate::video::youtube::NO_WEB_VIEW;
use crate::webview::{self, Event, Fault, GO_BACK, Page, Show, Web, What};

/// How often the page asks the web view what happened and tells it where it lies: while somebody sees it, and else.
const WHILE_SEEN: Duration = Duration::from_millis(33);
const WHILE_HIDDEN: Duration = Duration::from_millis(250);

pub struct WebScreen {
    title: SharedString,
    pub focus: FocusHandle,
    /// Where it is now, and whether it can go back from there.
    pub at: String,
    can_go_back: bool,
    /// The last page that came, to go back to from one that doesn't.
    good: String,
    /// The text itself, as the site calls it: the first page that came.
    first: Option<String>,
    attempt: u32,
    orders: Vec<String>,
    stage: Rc<Cell<Bounds<Pixels>>>,
    fault: Option<Fault>,
    /// It was on the stage, and stays as it is while something lies over it.
    shown: bool,
    /// Offline mode is on, and nobody asked for this page in spite of it.
    offline: bool,
    in_spite_of_offline: bool,
    under_menu: bool,
    /// The page has the keyboard, and somebody came to it with that.
    has_keyboard: bool,
    by_keyboard: bool,
    /// The lesson it belongs to.
    lesson: Option<InLesson>,
    closing: bool,
}

/// Every page to read that is open.
fn all(cx: &App) -> Vec<Entity<WebScreen>> {
    let Some(ws) = Workspace::global(cx) else { return Vec::new() };
    ws.read(cx).tabs.iter().filter_map(|t| t.view.view.clone().downcast().ok()).collect()
}

/// The window is closing: the web view, which is a window in it, closes before.
pub fn close_all(cx: &mut App) {
    for page in all(cx) {
        page.update(cx, |page, _| page.closing = true);
    }
}

impl WebScreen {
    pub fn new(address: String, title: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // On its own, not kept by the page: the page may go while gpui is at work, and the web view must not be closed
        // then (webview.rs).
        cx.spawn_in(window, async move |this, cx| {
            let mut web = Web::default();
            let mut wait = WHILE_SEEN;
            loop {
                cx.background_executor().timer(wait).await;
                let (page, events) = web.events();
                let next = this.update_in(cx, |this, window, cx| {
                    if page == this.attempt {
                        this.take_in(events, window, cx);
                    }
                    this.on_stage(window, cx)
                });
                let Ok((next, show)) = next else { break };
                web.show(show);
                wait = next;
            }
        })
        .detach();
        let (core, wanted, called) = (cb_ui_kit::core(cx), address.clone(), title.clone());
        cx.spawn(async move |this, cx| {
            // Two texts can begin on the same page of a book.
            let this_one = |c: &Chapter| c.documents.iter().any(|d| d.address == wanted && d.title == *called);
            let found = match lesson_with(core.clone(), this_one).await {
                Some(found) => Some(found),
                None => lesson_with(core, |c| c.documents.iter().any(|d| d.address == wanted)).await,
            };
            this.update(cx, |this, cx| {
                this.lesson = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self {
            title,
            focus: cx.focus_handle(),
            good: address.clone(),
            first: None,
            at: address,
            can_go_back: false,
            attempt: 1,
            orders: Vec::new(),
            stage: Rc::new(Cell::new(Bounds::default())),
            fault: None,
            shown: false,
            offline: false,
            in_spite_of_offline: false,
            under_menu: false,
            has_keyboard: false,
            by_keyboard: false,
            lesson: None,
            closing: false,
        }
    }

    /// What the web view reports.
    fn take_in(&mut self, events: Vec<Event>, window: &mut Window, cx: &mut Context<Self>) {
        for event in events {
            match event {
                Event::Clicked => {
                    window.focus(&self.focus, cx);
                    (self.has_keyboard, self.by_keyboard) = (true, false);
                }
                Event::Link(address) => cx.open_url(&address),
                Event::At { address, back } => {
                    if address.starts_with("https://") {
                        self.at = address;
                    }
                    if self.can_go_back != back {
                        self.can_go_back = back;
                        cx.notify();
                    }
                }
                Event::Came => {
                    self.good.clone_from(&self.at);
                    self.first.get_or_insert_with(|| self.at.clone());
                }
                // Later, and not to this page alone: it may close it.
                Event::Key(key) => {
                    self.by_keyboard = false;
                    let me = cx.entity().downgrade();
                    window.defer(cx, move |window, cx| {
                        if let Ok(key) = Keystroke::parse_with_os(&key, OperatingSystem::Windows) {
                            window.dispatch_keystroke(key, cx);
                        }
                        // If that did not lead away from the page, the keyboard goes into it again.
                        me.update(cx, |this, _| this.has_keyboard = false).ok();
                    });
                }
                Event::OnlyAFile => cx.defer(|cx| {
                    if let Some(ws) = Workspace::global(cx) {
                        let says = "Files are not downloaded here. “Open in browser” opens the page where they are.";
                        ws.update(cx, |ws, cx| ws.tell(says, NoticeLevel::Info, cx));
                    }
                }),
                Event::Failed(fault) => {
                    self.fault = Some(fault);
                    cx.notify();
                }
                // Only of YouTube's player.
                Event::Message(_) => {}
            }
        }
    }

    /// When to ask again, and what the web view is to show, and where. `None` closes it.
    fn on_stage(&mut self, window: &Window, cx: &mut Context<Self>) -> (Duration, Option<Show>) {
        let in_sight =
            window.is_visible() && Workspace::global(cx).is_none_or(|ws| ws.read(cx).in_sight(cx.entity_id()));
        let wait = if in_sight { WHILE_SEEN } else { WHILE_HIDDEN };
        // It was said of the Offline mode that was on then.
        self.in_spite_of_offline &= online::is_offline(cx);
        let offline = online::is_offline(cx) && !self.in_spite_of_offline;
        if offline != self.offline {
            self.offline = offline;
            cx.notify();
        }
        let (bounds, may) = (self.stage.get(), online::is_known(cx) && !offline);
        let drawn = bounds.size.width > gpui_kit::px(1.);
        let free = in_sight && may && drawn && !webview::is_covered(&mut self.under_menu, bounds, window, cx);
        self.shown = may && (self.shown || free);
        if self.closing || !self.shown || self.fault.is_some() {
            return (wait, None);
        }
        let has_keyboard = self.focus.is_focused(window);
        if has_keyboard != self.has_keyboard {
            self.has_keyboard = has_keyboard;
            self.by_keyboard = has_keyboard && window.last_input_was_keyboard();
        }
        // From another program it comes back to where it was.
        let by_keyboard = self.by_keyboard && window.is_window_active();
        let orders = std::mem::take(&mut self.orders);
        let page = Page { what: What::Reading, attempt: self.attempt, address: self.at.clone(), orders };
        (wait, Some(Show::new(page, free.then_some(bounds), window).by_keyboard(by_keyboard)))
    }

    /// Offline mode is on, and the page asks before it goes online.
    pub fn is_waiting_for_leave(&self) -> bool {
        self.offline
    }

    /// Whether there is a page to go back to. One that did not come has taken the web view with it, and what that knew.
    pub fn has_one_before(&self) -> bool {
        match self.fault {
            Some(_) => self.before().is_some(),
            None => !self.offline && (self.can_go_back || self.attempt > 1 && self.before().is_some()),
        }
    }

    /// Where it leads back to when the web view knows of nothing before: from a page that did not come to the last one that
    /// did, and from there to the text itself.
    fn before(&self) -> Option<&String> {
        let last = self.fault.and(Some(&self.good)).filter(|good| **good != self.at);
        last.or(self.first.as_ref()).filter(|before| **before != self.at)
    }

    /// The page before this one.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.fault.is_none() && self.can_go_back {
            self.orders.push(GO_BACK.to_owned());
            cx.notify();
        } else if let Some(before) = self.before().cloned() {
            self.at = before;
            self.try_again(cx);
        }
    }

    pub fn try_again(&mut self, cx: &mut Context<Self>) {
        self.fault = None;
        self.can_go_back = false;
        self.orders.clear();
        self.attempt += 1;
        cx.notify();
    }

    fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let beside = Workspace::global(cx).is_some_and(|ws| ws.read(cx).both_in_sight(window));
        let notes = self.lesson.as_ref().filter(|_| !beside).map(|lesson| {
            let at = lesson.at.clone();
            Button::new("web-notes-beside")
                .icon(IconName::FileText)
                .label("Take notes beside")
                .xsmall()
                .outline()
                .on_click(move |_, window, cx| from_lesson::open_notes(at.clone(), window, cx))
        });
        let back = self.has_one_before().then(|| {
            shell::bare_icon_button("web-back", IconName::ArrowLeft, 26., colors::TEXT_NAV, "Back")
                .ml(px(-6.))
                .on_click(cx.listener(|this, _, _, cx| this.back(cx)))
        });
        // No tooltips: they would lie behind the page.
        div()
            .flex_none()
            .h(px(40.))
            .px(px(14.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(c(colors::BORDER))
            .children(back)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(colors::TEXT_STRONG))
                    .child(self.title.clone()),
            )
            .children(notes)
            .child(self.in_browser("web-in-browser").xsmall().ghost())
    }

    fn in_browser(&self, id: &'static str) -> Button {
        let address = self.at.clone();
        Button::new(id).label("Open in browser").on_click(move |_, _, cx| cx.open_url(&address))
    }

    /// What stands there while the page does not.
    fn render_instead(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.offline {
            let open = Button::new("web-in-spite").label("Open it anyway").small().outline();
            let open = open.on_click(cx.listener(|this, _, _, cx| {
                this.in_spite_of_offline = true;
                cx.notify();
            }));
            let says = "Offline mode is on. This page would come from the internet.";
            return Some(message().child(shell::muted(says)).child(open).into_any_element());
        }
        let says = match self.fault? {
            Fault::NoWebView => format!("Showing web pages needs {NO_WEB_VIEW}"),
            Fault::Stopped => "The page has stopped.".to_owned(),
            Fault::Unreachable => "The page did not come. Is this PC online?".to_owned(),
        };
        let again = Button::new("web-try-again").label("Try again").small().outline();
        let buttons = div()
            .flex()
            .flex_row()
            .gap(px(8.))
            .child(again.on_click(cx.listener(|this, _, _, cx| this.try_again(cx))))
            .child(self.in_browser("web-instead-in-browser").small().outline());
        let title = div()
            .text_size(px(15.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(c(colors::TEXT_STRONG))
            .child("Could not open this page");
        Some(message().child(title).child(shell::muted(says)).child(buttons).into_any_element())
    }
}

impl Focusable for WebScreen {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for WebScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let stage = self.stage.clone();
        div()
            .id("web-screen")
            .key_context("WebPage")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_header(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .relative()
                    .children(self.render_instead(cx))
                    .child(canvas(move |bounds, _, _| stage.set(bounds), |_, _, _, _| ()).absolute().inset_0()),
            )
    }
}
