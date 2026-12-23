//! The list of books, each with the chapter one was at.

use cb_text::lessons::{INCLUDED, Included};
use cb_types::{CoreEvent, CourseSummary, LessonsFrom};
use cb_ui_kit::Screen;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};

use super::{add, add_from_clipboard, add_from_file, alone, how_to_write};
use crate::with_workspace;

pub struct ListPage {
    /// `None` until they are read.
    pub books: Option<Vec<CourseSummary>>,
    pub focus: FocusHandle,
    problem: Option<SharedString>,
    _load: Option<Task<()>>,
    _sub: Subscription,
}

impl ListPage {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let sub = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
            if matches!(ev, CoreEvent::LessonsChanged | CoreEvent::ListsChanged) {
                this.reload(cx);
            }
        });
        let mut page = Self { books: None, focus: cx.focus_handle(), problem: None, _load: None, _sub: sub };
        page.reload(cx);
        page
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let books = cb_ui_kit::core(cx).courses();
        self._load = Some(cx.spawn(async move |this, cx| {
            let books = books.await;
            this.update(cx, |this, cx| {
                match books {
                    Ok(books) => (this.books, this.problem) = (Some(books), None),
                    Err(e) => this.problem = Some(e.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        }));
    }
}

/// Adds lessons that come with the app, or opens them if they are there.
fn add_included(book: &Included, window: &mut Window, cx: &mut App) {
    add(LessonsFrom::Text(book.text.to_owned()), window, cx);
}

/// The button with the ways to add lessons.
fn add_button(button: Button) -> impl IntoElement {
    button.small().dropdown_menu(|menu, _, _| {
        let menu = INCLUDED.iter().fold(menu, |menu, book| {
            menu.item(PopupMenuItem::new(book.title).on_click(move |_, window, cx| add_included(book, window, cx)))
        });
        menu.separator()
            .item(PopupMenuItem::new("From a file…").on_click(|_, window, cx| add_from_file(window, cx)))
            .item(PopupMenuItem::new("From the clipboard").on_click(|_, window, cx| add_from_clipboard(window, cx)))
            .separator()
            .item(PopupMenuItem::new("How to write lessons").on_click(|_, window, cx| how_to_write(window, cx)))
    })
}

/// "David Hume, 1739".
pub(super) fn written_by(author: &str, year: Option<&str>) -> String {
    year.map_or_else(|| author.to_owned(), |year| format!("{author}, {year}"))
}

fn row(ix: usize, book: &CourseSummary) -> AnyElement {
    let id = book.id;
    let by = written_by(&book.author, book.year.as_deref());
    let at = book.at.as_ref().map(|(_, chapter)| format!("You were at: {chapter}"));
    let name = [Some(book.title.clone()), Some(by.clone()), at.clone()].into_iter().flatten().collect::<Vec<_>>().join(". ");
    let open = move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        with_workspace(window, cx, move |ws, window, cx| ws.open(Screen::Lessons { id: Some(id) }, window, cx));
    };
    let title = div().text_size(px(15.)).line_height(px(22.)).text_color(c(colors::TEXT_STRONG)).child(book.title.clone());
    div()
        .id(("lessons-row", ix))
        .role(Role::ListItem)
        .child(
            shell::pressable(div().id(("lessons-book", ix)), Role::Button, name)
                .px(px(14.))
                .py(px(12.))
                .flex()
                .flex_col()
                .gap(px(3.))
                .rounded(px(8.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(title)
                .child(shell::muted(by))
                .children(at.map(shell::muted))
                .on_click(open),
        )
        .into_any_element()
}

impl Render for ListPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let none = self.books.as_ref().is_some_and(Vec::is_empty);
        let body = match (&self.books, &self.problem) {
            (_, Some(problem)) => alone(problem.clone()).into_any_element(),
            (None, None) => div().into_any_element(), // For a moment.
            (Some(_), None) if none => {
                let included = INCLUDED.iter().enumerate().map(|(ix, book)| {
                    Button::new(("included", ix))
                        .label(book.title)
                        .outline()
                        .on_click(move |_, window, cx| add_included(book, window, cx))
                });
                alone("Follow a course lesson by lesson, or read a book chapter by chapter and talk its ideas over.")
                    .child(div().flex().flex_col().gap(px(8.)).children(included))
                    .child(add_button(Button::new("add-lessons").label("Add other lessons").ghost()))
                    .into_any_element()
            }
            (Some(books), None) => cb_ui_kit::scrolls(
                div()
                    .id("lessons-list")
                    .size_full()
                    .child(
                        div()
                            .id("lessons-books")
                            .role(Role::List)
                            .aria_label("Lessons")
                            .max_w(px(680.))
                            .mx_auto()
                            .px(px(16.))
                            .py(px(24.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .children(books.iter().enumerate().map(|(ix, book)| row(ix, book))),
                    ),
            )
                .into_any_element(),
        };
        div()
            .size_full()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .child(shell::page_header("Lessons", div().pr(px(6.)).children((!none).then(|| add_button(Button::new("add-lessons").label("Add lessons").outline())))))
            .child(div().flex_1().min_h_0().child(body))
    }
}
