//! Lessons: the books one reads chapter by chapter (`list.rs`), and one book with its chapters and ideas (`book.rs`,
//! `chapter.rs`, `steps.rs`). They are added from a file that was written elsewhere (`adding.rs`, `how_to.rs`).

mod adding;
mod book;
mod chapter;
mod how_to;
mod list;
mod steps;

use cb_types::{CourseId, LessonRef};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Place, Screen, shell};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding,
    ParentElement as _, Render, Role, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription,
    Window, actions, div,
};

pub use adding::{Adding, Says, add, add_from_clipboard, add_from_file};
pub use book::{BookPage, Page};
pub use how_to::{HowTo, how_to_write};
pub use list::ListPage;

use crate::with_workspace;

actions!(lessons, [NextChapter, PreviousChapter]);

const CONTEXT: &str = "Lessons";

/// Binds the keys of these pages and adds their commands to the palette.
pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("alt-down", NextChapter, Some(CONTEXT)),
        KeyBinding::new("alt-up", PreviousChapter, Some(CONTEXT)),
    ]);
    cb_ui_kit::add_command(cx, "Add lessons from a file", add_from_file);
    cb_ui_kit::add_command(cx, "Add lessons from the clipboard", add_from_clipboard);
    cb_ui_kit::add_command(cx, "How to write lessons", how_to_write);
}

/// Opens a book at a chapter, or at an idea in it.
pub fn show(at: LessonRef, window: &mut Window, cx: &mut App) {
    with_workspace(window, cx, move |ws, window, cx| {
        let screen = Screen::Lessons { id: Some(at.course) };
        ws.open(screen.clone(), window, cx);
        let tab = ws.tabs.iter().find(|t| t.screen == screen).map(|t| t.view.view.clone());
        let page = tab.and_then(|v| v.downcast::<LessonsScreen>().ok());
        if let Some(book) = page.and_then(|p| p.read(cx).book().cloned()) {
            book.update(cx, |book, cx| book.go(at, window, cx));
        }
    });
}

/// What the page shows.
enum Body {
    List(Entity<ListPage>),
    Book(Entity<BookPage>),
}

pub struct LessonsScreen {
    /// `None`: the list of books.
    pub course: Option<CourseId>,
    pub focus: FocusHandle,
    body: Body,
    /// What its tab is called.
    title: SharedString,
    _subs: Vec<Subscription>,
}

impl LessonsScreen {
    pub fn new(course: Option<CourseId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = SharedString::from("Lessons");
        let Some(id) = course else {
            let list = cx.new(ListPage::new);
            let focus = list.read(cx).focus.clone();
            return Self { course, focus, body: Body::List(list), title, _subs: Vec::new() };
        };
        let tab = cx.entity_id();
        let book = cx.new(|cx| BookPage::new(id, tab, window, cx));
        let focus = book.read(cx).focus.clone();
        let named = cx.observe_in(&book, window, |this: &mut Self, book, window, cx| {
            let Some(title) = book.read(cx).title().filter(|t| *t != this.title) else { return };
            this.title = title.clone();
            let me: AnyView = cx.entity().into();
            with_workspace(window, cx, move |ws, _, cx| ws.set_title_for(&me, title, cx));
        });
        Self { course, focus, body: Body::Book(book), title, _subs: vec![named] }
    }

    /// The page of one book.
    pub fn book(&self) -> Option<&Entity<BookPage>> {
        match &self.body {
            Body::Book(book) => Some(book),
            Body::List(_) => None,
        }
    }

    /// The list of books.
    pub fn list(&self) -> Option<&Entity<ListPage>> {
        match &self.body {
            Body::List(list) => Some(list),
            Body::Book(_) => None,
        }
    }

    /// How far the page is scrolled, for the next start. The chapter is kept by the core.
    pub(crate) fn place(&self, cx: &App) -> Place {
        Place { scrolled: self.book().map_or(0., |b| b.read(cx).scrolled()), ..Place::default() }
    }
}

impl Render for LessonsScreen {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        match &self.body {
            Body::List(list) => div().size_full().child(list.clone()),
            Body::Book(book) => div().size_full().child(book.clone()),
        }
    }
}

/// A dialog of these pages, with its heading.
fn dialog(heading: &'static str, width: f32, focus: &FocusHandle) -> Stateful<Div> {
    let title = div().id("lessons-dialog-title").role(Role::Heading).aria_level(1).aria_label(heading);
    shell::card()
        .id("lessons-dialog")
        .track_focus(focus)
        .w(px(width))
        .p(px(20.))
        .flex()
        .flex_col()
        .gap(px(12.))
        .rounded(px(12.))
        .text_size(px(13.))
        .line_height(px(20.))
        .child(title.text_size(px(14.)).text_color(c(colors::TEXT_STRONG)).child(heading))
}

/// The row of buttons at the bottom of a dialog.
fn buttons() -> Div {
    div().flex().flex_row().justify_end().gap(px(6.))
}

fn close_dialog(window: &mut Window, cx: &mut App) {
    with_workspace(window, cx, |ws, window, cx| ws.close_overlay(window, cx));
}

/// How much of the window's height the text in a dialog may take.
fn room(window: &Window) -> f32 {
    let height = f32::from(window.viewport_size().height) / cb_ui_kit::theme::scale();
    (height - 300.).clamp(120., 460.)
}

/// A quiet line in the middle of a page. Something can be put under it.
fn alone(line: impl Into<SharedString>) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(14.))
        .child(shell::muted(line).max_w(px(480.)).text_center())
}
