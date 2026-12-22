//! Adding lessons: from a file, from the clipboard, or the ones that come with the app. Lessons without mistakes are
//! there at once. Only when something has to be said or asked a dialog comes.

use cb_api::CoreError;
use cb_types::{CourseId, KnownLessons, LessonsCheck, LessonsFrom, NoticeLevel};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Screen, ScreenView, shell};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::{buttons, close_dialog, dialog, room};
use crate::{say, with_workspace};

/// Says in the status bar what went wrong, as the core put it.
pub(super) fn fail(e: &CoreError, window: &mut Window, cx: &mut App) {
    let text = if e.detail.is_empty() { e.title.clone() } else { format!("{}. {}", e.title, e.detail) };
    with_workspace(window, cx, move |ws, _, cx| ws.tell(text, NoticeLevel::Error, cx));
}

/// Asks for a lesson file and adds what is in it.
pub fn add_from_file(window: &mut Window, cx: &mut App) {
    from_file("Add lessons", None, window, cx);
}

/// Asks for a newer lesson file for `book`.
pub(super) fn update_from_file(book: CourseId, window: &mut Window, cx: &mut App) {
    from_file("Update lessons", Some(book), window, cx);
}

fn from_file(prompt: &'static str, book: Option<CourseId>, window: &mut Window, cx: &mut App) {
    let options = PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(prompt.into()) };
    let chosen = cx.prompt_for_paths(options);
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(files))) = chosen.await else { return };
            let Some(file) = files.into_iter().next() else { return };
            cx.update(|window, cx| check(LessonsFrom::File(file), book, window, cx)).ok();
        })
        .detach();
}

/// Adds the lessons that were copied, from the answer of an AI for instance. The clipboard is read only here.
pub fn add_from_clipboard(window: &mut Window, cx: &mut App) {
    match cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.trim().is_empty()) {
        Some(text) => add(LessonsFrom::Text(text), window, cx),
        None => say(window, cx, "There is no text on the clipboard. Copy the lessons first."),
    }
}

/// Reads and checks lessons, adds them, and opens the book.
pub fn add(from: LessonsFrom, window: &mut Window, cx: &mut App) {
    check(from, None, window, cx);
}

/// `book` is the one they are meant for, when newer lessons for it were asked for.
fn check(from: LessonsFrom, book: Option<CourseId>, window: &mut Window, cx: &mut App) {
    let checked = cb_ui_kit::core(cx).check_lessons(from);
    window
        .spawn(cx, async move |cx| {
            let checked = checked.await;
            cx.update(|window, cx| match checked {
                Ok(checked) => take(checked, book, window, cx),
                Err(e) => fail(&e, window, cx),
            })
            .ok();
        })
        .detach();
}

fn take(check: LessonsCheck, book: Option<CourseId>, window: &mut Window, cx: &mut App) {
    if !check.can_be_added() {
        let mistakes = check.problems.iter().filter(|p| p.stops).map(|p| p.text.clone()).collect();
        return show(Says::Mistakes(mistakes), window, cx);
    }
    // Newer lessons that don't go by the id of this book: the core knows whether they can be for it.
    match (check.known.filter(|k| book.is_none_or(|b| b == k.id)), book) {
        (Some(known), _) if (known.changed, known.added, known.gone) == (0, 0, 0) => {
            put(check, Some(known.id), "You already have these lessons", window, cx);
        }
        (Some(known), _) => show(Says::Known(known, check), window, cx),
        (None, Some(book)) => put(check, Some(book), "Lessons updated", window, cx),
        (None, None) => put(check, None, "Lessons added", window, cx),
    }
}

fn put(check: LessonsCheck, update: Option<CourseId>, done: &'static str, window: &mut Window, cx: &mut App) {
    let left_out: Vec<String> = check.problems.into_iter().map(|p| p.text).collect();
    let added = cb_ui_kit::core(cx).add_lessons(check.text, update);
    window
        .spawn(cx, async move |cx| {
            let added = added.await;
            cx.update(|window, cx| match added {
                Ok(id) => {
                    with_workspace(window, cx, move |ws, window, cx| {
                        ws.open(Screen::Lessons { id: Some(id) }, window, cx);
                        ws.tell(done, NoticeLevel::Info, cx);
                    });
                    if !left_out.is_empty() {
                        show(Says::LeftOut(left_out), window, cx);
                    }
                }
                Err(e) => fail(&e, window, cx),
            })
            .ok();
        })
        .detach();
}

/// What has to be said about a lesson file.
#[derive(Clone, Debug, PartialEq)]
pub enum Says {
    /// Nothing was added, because of these.
    Mistakes(Vec<String>),
    /// The lessons were added, without some things.
    LeftOut(Vec<String>),
    /// There are lessons for this book. Are they to be replaced?
    Known(KnownLessons, LessonsCheck),
}

fn show(says: Says, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| Adding { says, copied: false, focus: cx.focus_handle() });
    let focus = view.read(cx).focus.clone();
    with_workspace(window, cx, move |ws, window, cx| {
        ws.show_overlay(ScreenView { view: view.into(), focus: Some(focus) }, window, cx)
    });
}

/// "3 chapters change, 1 is new and 1 is no longer there."
fn what_changes(k: &KnownLessons) -> String {
    let mut parts: Vec<String> = Vec::new();
    for (n, one, many) in [
        (k.changed, "changes", "change"),
        (k.added, "is new", "are new"),
        (k.gone, "is no longer there", "are no longer there"),
    ] {
        let what = match (parts.is_empty(), n) {
            (_, 0) => continue,
            (true, 1) => " chapter",
            (true, _) => " chapters",
            (false, _) => "",
        };
        parts.push(format!("{n}{what} {}", if n == 1 { one } else { many }));
    }
    match parts.split_last() {
        Some((last, [])) => format!("{last}."),
        Some((last, rest)) => format!("{} and {last}.", rest.join(", ")),
        None => String::new(),
    }
}

/// The dialog that says it.
pub struct Adding {
    pub says: Says,
    pub copied: bool,
    focus: FocusHandle,
}

impl Adding {
    /// The list, for whoever wrote the file.
    pub fn copy(&mut self, cx: &mut Context<Self>) {
        let (head, list) = match &self.says {
            Says::Mistakes(list) => (concat!("These lessons can't be added to ", cb_types::app_name!(), " yet:"), list),
            Says::LeftOut(list) => (concat!("Left out or changed when these lessons were added to ", cb_types::app_name!(), ":"), list),
            Says::Known(..) => return,
        };
        let list: String = list.iter().map(|line| format!("\n- {line}")).collect();
        cx.write_to_clipboard(ClipboardItem::new_string(format!("{head}\n{list}\n")));
        self.copied = true;
        cx.notify();
    }

    /// Puts the newer lessons in place of the older ones.
    pub fn update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Says::Known(known, check) = &self.says {
            let (id, check) = (known.id, check.clone());
            close_dialog(window, cx);
            put(check, Some(id), "Lessons updated", window, cx);
        }
    }

    fn render_list(&self, list: &[String], window: &Window, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let lines = list.iter().enumerate().map(|(ix, line)| {
            div()
                .id(("lessons-mistake", ix))
                .role(Role::ListItem)
                .aria_label(line.clone())
                .pb(px(8.))
                .text_color(c(colors::TEXT_BODY))
                .child(line.clone())
        });
        let shown = cb_ui_kit::scrolls(
            div()
                .id("lessons-mistakes")
                .role(Role::List)
                .max_h(px(room(window)))
                .children(lines),
        );
        let close = Button::new("lessons-close").label("Close").small().ghost();
        let copy = Button::new("lessons-copy").label(if self.copied { "Copied" } else { "Copy the list" }).small().primary();
        let end = buttons()
            .child(close.on_click(|_, window, cx| close_dialog(window, cx)))
            .child(copy.on_click(cx.listener(|this, _, _, cx| this.copy(cx))));
        [shown.into_any_element(), end.into_any_element()]
    }
}

impl Render for Adding {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (heading, about, list) = match &self.says {
            Says::Mistakes(list) => {
                ("These lessons can't be added yet", "Whoever wrote the file can use this list to correct it:", list)
            }
            Says::LeftOut(list) => ("These lessons were added", "Some of the file was left out or changed:", list),
            Says::Known(known, _) => {
                let says = format!("{} Your notes, dialogues and essays stay.", what_changes(known));
                let cancel = Button::new("lessons-cancel").label("Cancel").small().ghost();
                let update = Button::new("lessons-update").label("Update").small().primary();
                return dialog("You already have lessons for this book", 480., &self.focus)
                    .child(div().text_color(c(colors::TEXT_BODY)).child(says))
                    .child(
                        buttons()
                            .child(cancel.on_click(|_, window, cx| close_dialog(window, cx)))
                            .child(update.on_click(cx.listener(|this, _, window, cx| this.update(window, cx)))),
                    );
            }
        };
        dialog(heading, 560., &self.focus).child(shell::muted(about)).children(self.render_list(list, window, cx))
    }
}

#[cfg(test)]
mod tests {
    use cb_types::{CourseId, KnownLessons};

    #[test]
    fn what_newer_lessons_change_is_a_sentence() {
        let says = |changed, added, gone| super::what_changes(&KnownLessons { id: CourseId::new(), changed, added, gone });
        assert_eq!(says(3, 1, 0), "3 chapters change and 1 is new.");
        assert_eq!(says(1, 0, 0), "1 chapter changes.");
        assert_eq!(says(0, 2, 0), "2 chapters are new.");
        assert_eq!(says(2, 1, 1), "2 chapters change, 1 is new and 1 is no longer there.");
    }
}
