//! What there is to do in a lesson of a course, one step after the other: something to watch, something to read, and
//! questions. Only the step one is at is open.

use cb_types::{Chapter, CourseView, LessonDocument, LessonDone, LessonRef, LessonStep, LessonVideo};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::adding::fail;
use super::book::{BookPage, Page};
use super::chapter::{Type, in_sight, rich, words};
use crate::from_lesson;

/// Where the words of a step begin: after its number.
const INDENT: f32 = 34.;

fn name_of(step: LessonStep) -> &'static str {
    match step {
        LessonStep::Watch => "Watch",
        LessonStep::Read => "Read",
        LessonStep::Check => "Check yourself",
    }
}

/// "1 video", "3 questions".
fn some(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// How much a step is: "4 videos, 26 min".
fn how_much(step: LessonStep, chapter: &Chapter) -> String {
    match step {
        LessonStep::Watch => {
            let videos = some(chapter.videos.len(), "video");
            let minutes: Option<u32> = chapter.videos.iter().map(|v| v.minutes).sum();
            minutes.map_or_else(|| videos.clone(), |m| format!("{videos}, {m} min"))
        }
        LessonStep::Read => match chapter.documents.as_slice() {
            [one] => one.title.clone(),
            several => format!("{} texts", several.len()),
        },
        LessonStep::Check => some(chapter.checks.len(), "question"),
    }
}

/// Where a document comes from, in a word: "PDF", "openstax.org".
fn kind_of(document: &LessonDocument) -> String {
    if document.is_pdf() {
        return "PDF".to_owned();
    }
    let site = document.address.split('/').nth(2).unwrap_or_default();
    site.strip_prefix("www.").unwrap_or(site).to_owned()
}

/// The number before a step, or a tick.
fn number(n: usize, done: bool, open: bool) -> Div {
    let circle = div().size(px(22.)).flex_none().flex().items_center().justify_center().rounded_full();
    if done {
        return circle.bg(c(colors::SELECTED)).child(shell::icon(IconName::Check, 13., colors::ACCENT));
    }
    let (line, text) = if open { (colors::ACCENT, colors::TEXT_STRONG) } else { (colors::BORDER_STRONG, colors::TEXT_MUTED) };
    circle.border_1().border_color(c(line)).text_size(px(12.)).text_color(c(text)).child(n.to_string())
}

/// One video or text of a step. A click opens it with the notes.
fn row(
    id: (&'static str, usize),
    glyph: IconName,
    title: &str,
    beside: Option<String>,
    open: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let name = [Some(title.to_owned()), beside.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let row = shell::pressable(div().id(id), Role::Button, name)
        .min_h(px(30.))
        .mx(px(-8.))
        .px(px(8.))
        .py(px(4.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(9.))
        .rounded(px(6.))
        .text_size(px(13.5))
        .line_height(px(20.))
        .text_color(c(colors::TEXT))
        .hover(|s| s.bg(c(colors::HOVER)))
        .child(shell::icon(glyph, 14., colors::TEXT_MUTED))
        .child(div().flex_1().min_w_0().child(title.to_owned()))
        .children(beside.map(|b| div().flex_none().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(b)))
        .on_click(move |_, window, cx| open(window, cx));
    in_sight(row).into_any_element()
}

impl BookPage {
    /// The step that is open: the one that was asked for, or else the first that isn't done.
    fn open_step(&self, v: &CourseView, chapter: &Chapter) -> Option<LessonStep> {
        let next = || chapter.steps().into_iter().find(|step| !v.is_done(&chapter.id, *step));
        self.chosen.unwrap_or_else(next)
    }

    /// Opens a step of the lesson, or closes the one that is open.
    pub fn choose(&mut self, step: Option<LessonStep>, cx: &mut Context<Self>) {
        self.chosen = Some(step);
        cx.notify();
    }

    /// Marks a step as done, and the next one opens. Or as not done any more, and it stays open.
    pub fn mark(&mut self, step: LessonStep, done: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(Page::Chapter(chapter)), Some(v)) = (&self.page, &mut self.view) else { return };
        let what = LessonDone { chapter: chapter.clone(), step };
        v.done.retain(|d| *d != what);
        if done {
            v.done.push(what.clone());
        }
        self.chosen = (!done).then_some(Some(step));
        cx.notify();
        let marked = cb_ui_kit::core(cx).mark_lesson_step(self.id, what, done);
        cx.spawn_in(window, async move |this, cx| {
            let Err(e) = marked.await else { return };
            this.update_in(cx, |this, window, cx| {
                fail(&e, window, cx);
                this.reload(cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn render_steps(&self, v: &CourseView, chapter: &Chapter, t: &Type, cx: &mut Context<Self>) -> Div {
        let open = self.open_step(v, chapter);
        let steps = chapter.steps();
        let all = steps.len();
        let rows = steps.into_iter().enumerate().map(|(ix, step)| {
            let (is_open, done) = (open == Some(step), v.is_done(&chapter.id, step));
            let much = how_much(step, chapter);
            let name = format!("{}: {much}. Step {} of {all}{}", name_of(step), ix + 1, if done { ", done" } else { "" });
            let head = shell::pressable(div().id(("lesson-step", ix)), Role::Button, name)
                .aria_expanded(is_open)
                .mx(px(-8.))
                .px(px(8.))
                .py(px(9.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(INDENT - 22.))
                .rounded(px(8.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(number(ix + 1, done, is_open))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(if done && !is_open { colors::TEXT_NAV } else { colors::TEXT_STRONG }))
                        .child(name_of(step)),
                )
                .child(div().flex_1().min_w_0().truncate().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(much))
                .on_click(cx.listener(move |this, _, _, cx| this.choose((!is_open).then_some(step), cx)));
            let body = is_open.then(|| {
                let body = match step {
                    LessonStep::Watch => self.render_watch(chapter, t),
                    LessonStep::Read => self.render_read(chapter, t),
                    LessonStep::Check => self.render_check(chapter, t, cx),
                };
                div().pl(px(INDENT)).pt(px(4.)).pb(px(18.)).child(body).child(self.render_doing(chapter, step, done, cx))
            });
            div().border_b_1().border_color(c(colors::BORDER)).py(px(3.)).child(in_sight(head)).children(body)
        });
        div().pt(px(28.)).child(div().border_t_1().border_color(c(colors::BORDER)).children(rows))
    }

    fn lesson(&self, chapter: &Chapter) -> LessonRef {
        LessonRef { course: self.id, chapter: chapter.id.clone(), idea: None }
    }

    /// The buttons of the step that is open.
    fn render_doing(&self, chapter: &Chapter, step: LessonStep, done: bool, cx: &mut Context<Self>) -> Div {
        let at = self.lesson(chapter);
        let with_notes = match step {
            LessonStep::Watch => {
                let videos = chapter.videos.clone();
                let watch = Button::new("lesson-watch").label("Watch with notes");
                Some(watch.on_click(move |_, window, cx| from_lesson::watch(at.clone(), &videos, None, window, cx)))
            }
            LessonStep::Read => chapter.documents.first().cloned().map(|first| {
                let read = Button::new("lesson-read").label("Read with notes");
                read.on_click(move |_, window, cx| from_lesson::read(at.clone(), &first, window, cx))
            }),
            LessonStep::Check => None,
        };
        let says = if done { "Mark as not done" } else { "Done" };
        let alone = with_notes.is_none() && !done;
        let mark = Button::new("lesson-done").label(says).small();
        let mark = if alone { mark.outline() } else { mark.ghost() };
        let mark = mark.on_click(cx.listener(move |this, _, window, cx| this.mark(step, !done, window, cx)));
        let buttons = with_notes.map(|b| b.small().outline());
        div().pt(px(14.)).flex().flex_row().flex_wrap().items_center().gap(px(6.)).children(buttons).child(mark)
    }

    fn render_watch(&self, chapter: &Chapter, t: &Type) -> Div {
        let video = |(ix, video): (usize, &LessonVideo)| {
            let (at, all) = (self.lesson(chapter), chapter.videos.clone());
            let long = video.minutes.map(|m| format!("{m} min"));
            row(("lesson-video", ix), IconName::Play, &video.title, long, move |window, cx| {
                from_lesson::watch(at.clone(), &all, Some(ix), window, cx);
            })
        };
        self.render_what(&chapter.watch, format!("{}/watch", chapter.id), t)
            .children(chapter.videos.iter().enumerate().map(video))
    }

    fn render_read(&self, chapter: &Chapter, t: &Type) -> Div {
        let document = |(ix, document): (usize, &LessonDocument)| {
            let (at, this) = (self.lesson(chapter), document.clone());
            row(("lesson-document", ix), IconName::FileText, &document.title, Some(kind_of(document)), move |window, cx| {
                from_lesson::read(at.clone(), &this, window, cx);
            })
        };
        self.render_what(&chapter.read, format!("{}/read", chapter.id), t)
            .children(chapter.documents.iter().enumerate().map(document))
    }

    /// What to look out for, over the videos or the texts.
    fn render_what(&self, text: &str, key: String, t: &Type) -> Div {
        let text = (!text.is_empty()).then(|| t.aside().pb(px(8.)).children(rich(&key, text)));
        div().flex().flex_col().children(text)
    }

    fn render_check(&self, chapter: &Chapter, t: &Type, cx: &mut Context<Self>) -> Div {
        let checks = chapter.checks.iter().enumerate().map(|(ix, check)| {
            let key = |part: &str| format!("{}/check-{ix}/{part}", chapter.id);
            let folded = |text: String| {
                move |key: &str| t.aside().children(rich(key, &text)).into_any_element()
            };
            let hint = check.hint.clone().map(|h| self.foldable(key("hint"), "Hint", &check.question, folded(h), cx));
            let answer = self.foldable(key("answer"), "Answer", &check.question, folded(check.answer.clone()), cx);
            div()
                .child(t.aside().text_color(c(colors::TEXT_STRONG)).child(words(key("question"), &check.question)))
                .child(div().pt(px(4.)).children(hint).child(answer))
        });
        let checks: Vec<_> = checks.collect();
        div().flex().flex_col().gap(px(18.)).children(checks)
    }
}
