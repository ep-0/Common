//! The page one reads: a chapter with its ideas, set like an essay, with the font, text size and line width chosen for
//! those. What an idea has beyond its text and its question is folded until it is asked for.

use cb_types::{Chapter, CourseView, Idea, LessonRef, LessonWork, WorkRef};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Screen, shell};
use gpui_kit::assets::IconName;
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::text::TextView;
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::book::{BookPage, Page};
use super::list::written_by;
use crate::plain::plain;
use crate::{earlier, essay_look, from_lesson, with_workspace};

/// The room left and right of the text, if the page is wide enough.
const MARGIN: f32 = 32.;
/// A text longer than this is drawn in parts: read in the background it would have no height at first.
const PART: usize = 4 * 1024;

/// How the page is set: like the essays.
pub(super) struct Type {
    font: SharedString,
    /// Of everything that isn't there to be read.
    ui: SharedString,
    size: f32,
    width: f32,
    margin: f32,
}

impl Type {
    /// For a page that is `wide`.
    pub(super) fn now(wide: f32, cx: &App) -> Self {
        let look = essay_look::look(cx);
        let ui = cb_ui_kit::families(cx).ui;
        let margin = crate::margin(wide).min(MARGIN);
        Type { font: look.font, ui, size: look.size, width: look.measure * look.size / 17., margin }
    }

    /// A part of the page, as wide as the text is.
    fn part(&self) -> Div {
        div().w_full().max_w(px(self.width + 2. * self.margin)).mx_auto().px(px(self.margin))
    }

    /// Words to be read.
    pub(super) fn text(&self) -> Div {
        div()
            .font_family(self.font.clone())
            .text_size(px(self.size))
            .line_height(px(self.size * 30. / 17.))
            .text_color(c(colors::TEXT_BODY))
    }

    /// The same, a little smaller, for what is unfolded.
    pub(super) fn aside(&self) -> Div {
        self.text().text_size(px(self.size * 0.94)).line_height(px(self.size * 27. / 17.))
    }

    fn heading(&self, id: String, text: &str, level: usize) -> Stateful<Div> {
        let (size, line) = if level == 1 { (28., 37.) } else { (21., 29.) };
        div()
            .id(SharedString::from(format!("{id}-heading")))
            .role(Role::Heading)
            .aria_level(level)
            .aria_label(text.to_owned())
            .font_family(self.font.clone())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(size * self.size / 17.))
            .line_height(px(line * self.size / 17.))
            .text_color(c(colors::TEXT_STRONG))
            .child(words(id, text))
    }
}

/// Tab scrolls the page to this control, as it does to the buttons of the kit.
pub(super) fn in_sight(control: Stateful<Div>) -> impl IntoElement {
    control.a11y_disabled(false)
}

/// Small words beside the text, such as a place in the book.
fn quiet(id: String, text: &str) -> Div {
    div().text_size(px(12.5)).line_height(px(19.)).text_color(c(colors::TEXT_MUTED)).child(words(id, text))
}

/// Plain words that can be selected.
pub(super) fn words(id: String, text: &str) -> Div {
    div().children(plain(&id, text))
}

/// Text with paragraphs, emphasis, lists and quotations.
pub(super) fn rich(id: &str, text: &str) -> Vec<TextView> {
    let mut parts = vec![String::new()];
    for paragraph in text.split_inclusive("\n\n") {
        if parts.last().is_some_and(|p| !p.is_empty() && p.len() + paragraph.len() > PART) {
            parts.push(String::new());
        }
        if let Some(part) = parts.last_mut() {
            part.push_str(paragraph);
        }
    }
    // Without a style of its own it has the colour of the text around it.
    let view = |(ix, part)| TextView::markdown(SharedString::from(format!("{id}-{ix}")), part).selectable(true);
    parts.into_iter().enumerate().map(view).collect()
}

/// The quiet word over a part of the chapter.
fn label(text: &'static str) -> Stateful<Div> {
    div()
        .id(text)
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(text)
        .pb(px(6.))
        .text_size(px(12.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(c(colors::TEXT_MUTED))
        .child(text)
}

/// A line with a dash before it.
fn point(id: String, text: &str) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(10.))
        .child(div().flex_none().text_color(c(colors::TEXT_MUTED)).child("–"))
        .child(div().flex_1().min_w_0().child(words(id, text)))
}

/// Something the person made, on one line.
fn work(ix: usize, w: &LessonWork) -> AnyElement {
    let (glyph, kind) = match w.what {
        WorkRef::Note(_) => (IconName::BookOpen, "Note"),
        WorkRef::Dialogue(_) => (IconName::MessagesSquare, "Dialogue"),
        WorkRef::Essay(_) => (IconName::FileText, "Essay"),
    };
    let title = if w.title.trim().is_empty() { cb_types::UNTITLED.to_owned() } else { w.title.clone() };
    let what = w.what;
    let row = shell::pressable(div().id(("lesson-work", ix)), Role::Link, format!("{kind}: {title}"))
        .h(px(28.))
        .ml(px(-8.))
        .px(px(8.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .rounded(px(6.))
        .text_size(px(13.))
        .text_color(c(colors::TEXT_NAV))
        .hover(|s| s.bg(c(colors::HOVER)))
        .child(shell::icon(glyph, 14., colors::TEXT_MUTED))
        .child(div().min_w_0().truncate().child(title))
        .on_click(move |_, window, cx| open_work(what, window, cx));
    in_sight(row).into_any_element()
}

fn open_work(what: WorkRef, window: &mut Window, cx: &mut App) {
    let screen = match what {
        WorkRef::Note(id) => return earlier::open_note(id, window, cx),
        WorkRef::Dialogue(id) => Screen::Dialogue { id: Some(id) },
        WorkRef::Essay(id) => Screen::Essay { doc: Some(id) },
    };
    with_workspace(window, cx, move |ws, window, cx| ws.open(screen, window, cx));
}

impl BookPage {
    /// A line that unfolds something. `key` tells it from the others, `about` what it belongs to.
    pub(super) fn foldable(
        &self,
        key: String,
        says: &'static str,
        about: &str,
        body: impl FnOnce(&str) -> AnyElement,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.is_unfolded(&key);
        let glyph = if open { IconName::ChevronDown } else { IconName::ChevronRight };
        let body = open.then(|| div().pt(px(6.)).pb(px(8.)).pl(px(18.)).child(body(&key)));
        let id = SharedString::from(format!("{key}-fold"));
        div()
            .child(
                div().flex().child(
                    in_sight(shell::pressable(div().id(id), Role::Button, format!("{says}: {about}"))
                        .aria_expanded(open)
                        .h(px(26.))
                        .ml(px(-4.))
                        .pr(px(8.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .rounded(px(5.))
                        .text_size(px(13.))
                        .text_color(c(colors::TEXT_STATUS))
                        .hover(|s| s.bg(c(colors::HOVER)))
                        .child(shell::icon(glyph, 14., colors::TEXT_MUTED))
                        .child(says)
                        .on_click(cx.listener(move |this, _, _, cx| this.fold(&key, cx)))),
                ),
            )
            .children(body)
    }

    /// The person's own notes, dialogues and essays about `at`.
    fn own<'a>(&self, v: &'a CourseView, at: &LessonRef) -> Vec<(usize, &'a LessonWork)> {
        v.yours.iter().enumerate().filter(|(_, w)| w.at == *at).collect()
    }

    pub(super) fn render_chapter(
        &self,
        v: &CourseView,
        chapter: &Chapter,
        t: &Type,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let key = |part: &str| format!("{}/{part}", chapter.id);
        let in_steps = !chapter.steps().is_empty();
        // In a step it stands over the texts.
        let read = (!chapter.read.is_empty() && chapter.documents.is_empty()).then(|| {
            div().pt(px(26.)).child(label("To read")).child(t.text().children(rich(&key("read"), &chapter.read)))
        });
        let argument = (!chapter.argument.is_empty()).then(|| {
            let steps = |key: &str| {
                let step = |(ix, step): (usize, &String)| {
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.))
                        .child(div().w(px(20.)).flex_none().text_color(c(colors::TEXT_MUTED)).child(format!("{}.", ix + 1)))
                        .child(div().flex_1().min_w_0().child(words(format!("{key}-{ix}"), step)))
                };
                t.aside().flex().flex_col().gap(px(6.)).children(chapter.argument.iter().enumerate().map(step)).into_any_element()
            };
            let says = if in_steps { "The lesson in short" } else { "The argument in short" };
            div().pt(px(16.)).child(self.foldable(key("argument"), says, &chapter.title, steps, cx))
        });
        let where_it_is = [chapter.part.as_deref(), chapter.place.as_deref()].into_iter().flatten().collect::<Vec<_>>();
        let where_it_is = (!where_it_is.is_empty()).then(|| where_it_is.join(" · "));
        let head = t
            .part()
            .pt(px(44.))
            .child(t.heading(key("title"), &chapter.title, 1))
            .children(where_it_is.map(|p| quiet(key("place"), &p).pt(px(6.))))
            .children(chapter.goal.as_deref().map(|goal| t.text().pt(px(18.)).child(words(key("goal"), goal))))
            .children(read)
            .children(in_steps.then(|| self.render_steps(v, chapter, t, cx)))
            .children(argument)
            .into_any_element();
        let ideas = chapter.ideas.iter().enumerate().map(|(ix, idea)| self.render_idea(v, chapter, ix, idea, t, cx));
        let ideas: Vec<AnyElement> = ideas.collect();
        let end = self.render_end(v, chapter, t, cx);
        [head].into_iter().chain(ideas).chain([end]).collect()
    }

    fn render_idea(
        &self,
        v: &CourseView,
        chapter: &Chapter,
        ix: usize,
        idea: &Idea,
        t: &Type,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = |part: &str| format!("{}/{}/{part}", chapter.id, idea.id);
        let at = LessonRef { course: v.id, chapter: chapter.id.clone(), idea: Some(idea.id.clone()) };
        let passages = idea.passages.iter().enumerate().map(|(ix, p)| {
            div()
                .mt(px(18.))
                .pl(px(18.))
                .border_l_2()
                .border_color(c(colors::BORDER_STRONG))
                .child(t.text().child(words(key(&format!("passage-{ix}")), &format!("“{}”", p.quote))))
                .children(p.place.as_deref().map(|p| quiet(key(&format!("place-{ix}")), p).pt(px(2.))))
        });
        let misread = (!idea.misreadings.is_empty()).then(|| {
            let body = |key: &str| {
                let each = idea.misreadings.iter().enumerate().map(|(ix, m)| words(format!("{key}-{ix}"), m));
                t.aside().flex().flex_col().gap(px(10.)).children(each).into_any_element()
            };
            self.foldable(key("misread"), "Easily misread", &idea.title, body, cx)
        });
        let objections = (!idea.objections.is_empty()).then(|| {
            let body = |key: &str| {
                let each = idea.objections.iter().enumerate().map(|(ix, o)| {
                    let reply = o.reply.as_deref().map(|r| {
                        div()
                            .pt(px(8.))
                            .child(shell::muted("Reply").font_family(t.ui.clone()))
                            .child(words(format!("{key}-{ix}-reply"), r))
                    });
                    div().child(words(format!("{key}-{ix}"), &o.text)).children(reply)
                });
                t.aside().flex().flex_col().gap(px(18.)).children(each).into_any_element()
            };
            let says = if idea.objections.len() == 1 { "An objection" } else { "Objections" };
            self.foldable(key("objections"), says, &idea.title, body, cx)
        });
        let more = (misread.is_some() || objections.is_some())
            .then(|| div().pt(px(14.)).flex().flex_col().children(misread).children(objections));
        let question = idea.questions.first().map(|q| q.text.clone()).unwrap_or_default();
        let asked = t.text().pt(px(22.)).text_color(c(colors::TEXT_STRONG)).font_weight(FontWeight::MEDIUM);
        let looks_for = idea.questions.iter().any(|q| !q.covers.is_empty()).then(|| {
            let body = |key: &str| {
                // The only question stands right above.
                let several = idea.questions.len() > 1;
                let each = idea.questions.iter().enumerate().map(|(ix, q)| {
                    let points = q.covers.iter().enumerate().map(|(p, text)| point(format!("{key}-{ix}-{p}"), text));
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .children(several.then(|| {
                            div().text_color(c(colors::TEXT_STRONG)).child(words(format!("{key}-{ix}"), &q.text))
                        }))
                        .children(points)
                });
                t.aside().flex().flex_col().gap(px(18.)).children(each).into_any_element()
            };
            div().pt(px(8.)).child(self.foldable(key("looks-for"), "What the lesson looks for", &idea.title, body, cx))
        });
        let own = self.own(v, &at);
        let talked = own.iter().any(|(_, w)| matches!(w.what, WorkRef::Dialogue(_)));
        let own = (!own.is_empty()).then(|| div().pt(px(8.)).children(own.into_iter().map(|(ix, w)| work(ix, w))));
        t.part()
            .pt(px(52.))
            .child(t.heading(key("title"), &idea.title, 2))
            .child(t.text().pt(px(8.)).children(rich(&key("text"), &idea.text)))
            .children(passages)
            .children(more)
            .child(asked.child(words(key("question"), &question)))
            .child(self.render_begin(ix, idea, at, question, talked))
            .children(looks_for)
            .children(own)
            .into_any_element()
    }

    /// What can be begun from an idea.
    fn render_begin(&self, ix: usize, idea: &Idea, at: LessonRef, question: String, talked: bool) -> impl IntoElement {
        let name = |what: &str| format!("{what}: {}", idea.title);
        let talk = if talked { "Go on with the dialogue" } else { "Discuss" };
        let (first, anew) = (at.clone(), at.clone());
        let discuss = Button::new(("lesson-discuss", ix))
            .label(talk)
            .accessibility_label(name(talk))
            .small()
            .outline()
            .on_click(move |_, window, cx| from_lesson::discuss(first.clone(), false, window, cx));
        let again = talked.then(|| {
            Button::new(("lesson-again", ix))
                .icon(IconName::ChevronDown)
                .tooltip("More about the dialogue")
                .small()
                .ghost()
                .dropdown_menu(move |menu, _, _| {
                    let at = anew.clone();
                    menu.item(
                        PopupMenuItem::new("Start again")
                            .on_click(move |_, window, cx| from_lesson::discuss(at.clone(), true, window, cx)),
                    )
                })
        });
        let write = self.place(&idea.id).zip(self.source()).map(|(place, source)| {
            let question = question.clone();
            Button::new(("lesson-note", ix))
                .label("Write a note")
                .accessibility_label(name("Write a note"))
                .small()
                .ghost()
                .on_click(move |_, window, cx| {
                    from_lesson::write_note(place.clone(), source.clone(), Some(question.clone()), window, cx)
                })
        });
        let essay = Button::new(("lesson-essay", ix))
            .label("Begin an essay")
            .accessibility_label(name("Begin an essay"))
            .small()
            .ghost()
            .on_click(move |_, window, cx| from_lesson::begin_essay(at.clone(), question.clone(), window, cx));
        div()
            .pt(px(12.))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .child(discuss)
            .children(again)
            .children(write)
            .child(essay)
    }

    /// What stands under the last idea.
    fn render_end(&self, v: &CourseView, chapter: &Chapter, t: &Type, cx: &mut Context<Self>) -> AnyElement {
        let key = |part: &str| format!("{}/{part}", chapter.id);
        let terms = (!chapter.terms.is_empty()).then(|| {
            let body = |key: &str| {
                let each = chapter.terms.iter().enumerate().map(|(ix, term)| {
                    let word = words(format!("{key}-{ix}-word"), &term.word);
                    div()
                        .child(div().font_weight(FontWeight::SEMIBOLD).text_color(c(colors::TEXT_STRONG)).child(word))
                        .child(words(format!("{key}-{ix}"), &term.meaning))
                });
                t.aside().flex().flex_col().gap(px(12.)).children(each).into_any_element()
            };
            div().pt(px(48.)).child(self.foldable(key("terms"), "Words used here", &chapter.title, body, cx))
        });
        let others = chapter.connections.iter().enumerate().map(|(ix, to)| {
            let other = to.to.as_deref().and_then(|id| v.course.chapter(id));
            let link = other.map(|other| {
                let page = Page::Chapter(other.id.clone());
                div().flex().child(
                    in_sight(shell::pressable(div().id(("lesson-goes-with", ix)), Role::Link, format!("Go to {}", other.title))
                        .text_color(c(colors::ACCENT))
                        .hover(|s| s.underline())
                        .child(other.title.clone())
                        .on_click(cx.listener(move |this, _, window, cx| this.open(page.clone(), window, cx)))),
                )
            });
            let says = (!to.text.is_empty()).then(|| words(key(&format!("goes-with-{ix}")), &to.text));
            div().children(link).children(says)
        });
        let others: Vec<_> = others.collect();
        let others = (!others.is_empty()).then(|| {
            div().pt(px(40.)).child(label("Goes with")).child(t.aside().flex().flex_col().gap(px(10.)).children(others))
        });
        let at = LessonRef { course: v.id, chapter: chapter.id.clone(), idea: None };
        let questions = chapter.essay_questions.iter().enumerate().map(|(ix, question)| {
            let (at, name, asks) = (at.clone(), format!("Begin an essay: {question}"), question.clone());
            let begin = Button::new(("lesson-essay-on", ix))
                .label("Begin an essay")
                .accessibility_label(name)
                .small()
                .ghost()
                .on_click(move |_, window, cx| from_lesson::begin_essay(at.clone(), asks.clone(), window, cx));
            div()
                .child(t.text().child(words(key(&format!("essay-{ix}")), question)))
                .child(div().flex().ml(px(-8.)).pt(px(2.)).child(begin))
        });
        let questions: Vec<_> = questions.collect();
        let own = self.own(v, &at);
        let in_steps = !chapter.steps().is_empty();
        let to_write = (!questions.is_empty() || !own.is_empty()).then(|| {
            div()
                .pt(px(40.))
                .child(label(if questions.is_empty() && in_steps { "Your notes" } else { "To write about" }))
                .child(div().flex().flex_col().gap(px(14.)).children(questions))
                .children((!own.is_empty()).then(|| div().pt(px(8.)).children(own.into_iter().map(|(ix, w)| work(ix, w)))))
        });
        let next = self.beside(true).filter(|p| matches!(p, Page::Chapter(_)));
        t.part()
            .pb(px(72.))
            .children(terms)
            .children(others)
            .children(to_write)
            .children(next.map(|next| div().pt(px(48.)).child(self.render_next(self.call(v).next, next, v, cx))))
            .children(self.render_by(v))
            .into_any_element()
    }

    /// "Next chapter: The wax".
    fn render_next(&self, says: &'static str, to: Page, v: &CourseView, cx: &mut Context<Self>) -> AnyElement {
        let Page::Chapter(id) = &to else { return div().into_any_element() };
        let title = v.course.chapter(id).map(|c| c.title.clone()).unwrap_or_default();
        let name = format!("{says}: {title}");
        div()
            .flex()
            .child(
                in_sight(shell::pressable(div().id("lesson-next"), Role::Button, name.clone())
                    .aria_keyshortcuts("Alt+Down")
                    .min_w_0()
                    .ml(px(-12.))
                    .px(px(12.))
                    .py(px(7.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .text_size(px(13.5))
                    .text_color(c(colors::TEXT))
                    .hover(|s| s.bg(c(colors::HOVER)))
                    .child(div().min_w_0().child(name))
                    .child(shell::icon(IconName::ChevronRight, 15., colors::TEXT_MUTED))
                    .on_click(cx.listener(move |this, _, window, cx| this.open(to.clone(), window, cx)))),
            )
            .into_any_element()
    }

    /// Whose words these are: not the book's.
    fn render_by(&self, v: &CourseView) -> Option<Div> {
        let by = v.course.lessons_by.as_deref()?;
        Some(shell::muted(format!("Lessons by {by}")).pt(px(28.)))
    }

    pub(super) fn render_front(&self, v: &CourseView, t: &Type, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let course = &v.course;
        let by = written_by(&course.author, course.year.as_deref());
        // The lessons may have a name of their own.
        let by = if course.title.contains(&course.work) { by } else { format!("{by}. {}", course.work) };
        let link = self.link().map(|link| {
            Button::new("lesson-link")
                .label(self.call(v).page)
                .small()
                .ghost()
                .on_click(move |_, window, cx| crate::source::open(&link, window, cx))
        });
        let first = course.chapters.first().map(|c| Page::Chapter(c.id.clone()));
        let page = t
            .part()
            .pt(px(44.))
            .pb(px(72.))
            .child(t.heading("front-title".into(), &course.title, 1))
            .child(quiet("front-by".into(), &by).pt(px(6.)))
            .children((!course.about.is_empty()).then(|| t.text().pt(px(24.)).children(rich("front-about", &course.about))))
            .children(course.edition.as_deref().map(|e| {
                div().pt(px(26.)).child(label("Edition")).child(t.aside().child(words("front-edition".into(), e)))
            }))
            .children(link.map(|link| div().flex().pt(px(16.)).ml(px(-8.)).child(link)))
            .children(first.map(|first| div().pt(px(36.)).child(self.render_next(self.call(v).first, first, v, cx))))
            .children(self.render_by(v));
        vec![page.into_any_element()]
    }

    /// What was made from chapters and ideas that are gone, under the names those had.
    pub(super) fn render_gone(&self, t: &Type) -> Vec<AnyElement> {
        let mut groups: Vec<(&LessonWork, Vec<AnyElement>)> = Vec::new();
        for (ix, w) in self.gone() {
            let row = work(ix, w);
            let same = |of: &LessonWork| of.chapter_title == w.chapter_title && of.idea_title == w.idea_title;
            match groups.iter_mut().find(|(of, _)| same(of)) {
                Some((_, rows)) => rows.push(row),
                None => groups.push((w, vec![row])),
            }
        }
        let groups = groups.into_iter().enumerate().map(|(ix, (of, rows))| {
            let (name, under) = match &of.idea_title {
                Some(idea) => (idea, Some(of.chapter_title.clone())),
                None => (&of.chapter_title, None),
            };
            t.part()
                .pt(px(32.))
                .child(t.heading(format!("gone-{ix}"), name, 2))
                .children(under.map(shell::muted))
                .child(div().pt(px(6.)).children(rows))
                .into_any_element()
        });
        let groups: Vec<_> = groups.collect();
        let about = "These chapters and ideas are not in the newer lessons. What you made from them is still here.";
        let head = t
            .part()
            .pt(px(44.))
            .child(t.heading("gone-title".into(), "No longer in the lessons", 1))
            .child(shell::muted(about).pt(px(6.)));
        [head.into_any_element()].into_iter().chain(groups).chain([div().h(px(72.)).into_any_element()]).collect()
    }
}
