//! A dialogue about an idea from the lessons for a book: where it belongs, what the lesson itself offers over the box, and
//! what else can be begun from the idea.

use cb_text::lessons::last_question;
use cb_types::{LessonNow, LessonSay, LessonSeed, Seed, Turn, TurnRole, WorkRef};
use cb_ui_kit::Screen;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::{DialogueScreen, Go, shown};
use crate::{cut, from_lesson, lessons, with_workspace};

/// So much of the next idea's title is on its button, if the page is wide enough.
const TITLE: usize = 48;

impl DialogueScreen {
    /// The idea this dialogue is about, as the lesson had it, and what the lesson offers now.
    fn idea(&self) -> Option<(&LessonSeed, &LessonNow)> {
        let v = self.view.as_ref()?;
        match &v.seed {
            Seed::Lesson(seed) => Some((seed, v.lesson.as_ref()?)),
            _ => None,
        }
    }

    pub(super) fn is_about_an_idea(&self) -> bool {
        self.idea().is_some()
    }

    /// Something was said, so that there is something to start again from.
    pub(super) fn is_begun(&self) -> bool {
        self.view.as_ref().is_some_and(|v| shown(v).any(|t| t.role == TurnRole::User))
    }

    /// What stands before the name of the dialogue: the lessons, the chapter and the idea, each of which opens its page.
    /// And whether the name says something else than the idea. On a `narrow` page it is the chapter and, after it, what
    /// the dialogue is called: the rest is a step further from the chapter.
    pub(super) fn render_where(&self, narrow: bool) -> Option<(Vec<AnyElement>, bool)> {
        let (_, now) = self.idea()?;
        let v = self.view.as_ref()?;
        let what = WorkRef::Dialogue(v.id);
        let idea = now.place.idea_title.clone().unwrap_or_default();
        let renamed = v.title != idea;
        let part = |id: &'static str, words: String, name: String, go: fn(WorkRef, &mut Window, &mut App)| {
            shell::pressable(div().id(id), Role::Link, name)
                .min_w_0()
                .px(px(6.))
                .py(px(3.))
                .rounded(px(5.))
                .truncate()
                .hover(|s| s.bg(c(colors::HOVER)).text_color(c(colors::TEXT)))
                .child(words)
                .on_click(move |_, window, cx| go(what, window, cx))
        };
        let between = || div().flex_none().child("›").into_any_element();
        let all = part("to-lessons", "Lessons".into(), "All lessons".into(), |_, window, cx| {
            with_workspace(window, cx, |ws, window, cx| ws.open(Screen::Lessons { id: None }, window, cx));
        });
        let chapter = now.place.chapter_title.clone();
        let name = format!("Go to the chapter {chapter}");
        let chapter = part("to-chapter", chapter, name, |what, window, cx| {
            let at_its_top = |place: cb_types::LessonPlace, _, window: &mut Window, cx: &mut App| {
                lessons::show(cb_types::LessonRef { idea: None, ..place.at }, window, cx);
            };
            from_lesson::with_lessons(what, at_its_top, window, cx);
        });
        let name = format!("Go to the idea {idea}");
        let idea = part("to-idea", idea, name, from_lesson::go_back).text_color(c(colors::TEXT));
        let named = renamed || self.name_box().is_some();
        if narrow {
            let mut parts = vec![chapter.ml(px(-6.)).into_any_element(), between()];
            parts.extend((!named).then(|| idea.into_any_element()));
            return Some((parts, renamed));
        }
        let mut parts = vec![
            all.flex_none().ml(px(-6.)).into_any_element(),
            between(),
            chapter.into_any_element(),
            between(),
            idea.into_any_element(),
        ];
        if named {
            parts.push(between());
        }
        Some((parts, renamed))
    }

    /// What the lesson offers, for the row over the box.
    pub(super) fn lesson_buttons(&self, cx: &mut Context<Self>) -> Vec<Button> {
        let Some((_, now)) = self.idea() else { return Vec::new() };
        let button = |id: &'static str, label: String| {
            Button::new(id).label(label).small().ghost().text_color(c(colors::TEXT_NAV))
        };
        let hint = now.hint.then(|| {
            button("lesson-hint", "Give me a hint".into())
                .on_click(cx.listener(|s, _, window, cx| s.lesson_say(LessonSay::Hint, window, cx)))
        });
        // As with every move, what is in the box goes with it.
        let missing = now.missing.then(|| {
            button("lesson-missing", "What am I missing?".into())
                .on_click(cx.listener(|s, _, window, cx| s.send(Some("lesson_gap".into()), window, cx)))
        });
        let next = now.next_question.then(|| {
            button("lesson-next", "Next question".into())
                .on_click(cx.listener(|s, _, window, cx| s.lesson_say(LessonSay::NextQuestion, window, cx)))
        });
        let room = (self.wide - 2. * crate::margin(self.wide) - 100.) / 7.5;
        let idea = now.next_idea.clone().map(|(at, title)| {
            button("lesson-idea", format!("Next idea: {}", cut(&title, (room as usize).min(TITLE))))
                .accessibility_label(format!("Next idea: {title}"))
                .on_click(move |_, window, cx| from_lesson::discuss(at.clone(), false, window, cx))
        });
        [hint, missing, next, idea].into_iter().flatten().collect()
    }

    /// Puts the lesson's hint or its next question there. The AI has no part in it, and what is in the box stays.
    pub fn lesson_say(&mut self, say: LessonSay, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.view.as_ref().map(|v| v.id).filter(|_| !self.busy) else { return };
        if std::mem::replace(&mut self.lesson_speaks, true) {
            return;
        }
        (self.error, self.stays) = (None, None);
        // The button goes away when it is said, and an answer is written next.
        let composer = self.composer.focus_handle(cx);
        window.focus(&composer, cx);
        let pending = cb_ui_kit::core(cx).lesson_say(id, say);
        cx.spawn_in(window, async move |this, cx| {
            let said = pending.await;
            this.update_in(cx, |s, window, cx| {
                s.lesson_speaks = false;
                match said {
                    // A message went out in the meantime: this view may be older than that.
                    Ok(_) if s.busy => s.refresh(id, window, cx),
                    Ok(v) => {
                        s.show(v, window, cx);
                        s.go = Some(Go::Last);
                    }
                    Err(e) => s.error = Some(e.to_string()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The dialogue, and the question it has come to, or the idea's title.
    fn at_question(&self) -> Option<(WorkRef, String)> {
        let (seed, now) = self.idea()?;
        let v = self.view.as_ref()?;
        let question = last_question(seed, &v.turns).map(|q| q.text.clone());
        Some((WorkRef::Dialogue(v.id), question.or_else(|| now.place.idea_title.clone())?))
    }

    pub fn go_to_chapter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((what, _)) = self.at_question() {
            from_lesson::go_back(what, window, cx);
        }
    }

    /// Opens the box for a note about the idea.
    pub fn write_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((what, question)) = self.at_question() else { return };
        let write = |place, course: cb_types::Course, window: &mut Window, cx: &mut App| {
            from_lesson::write_note(place, from_lesson::source_of(&course), Some(question), window, cx);
        };
        from_lesson::with_lessons(what, write, window, cx);
    }

    /// Opens a blank essay named after the question.
    pub fn begin_essay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((what, question)) = self.at_question() else { return };
        let begin = |place: cb_types::LessonPlace, _, window: &mut Window, cx: &mut App| {
            from_lesson::begin_essay(place.at, question, window, cx);
        };
        from_lesson::with_lessons(what, begin, window, cx);
    }

    /// Opens another dialogue about the idea, from its first question. This one stays as it is.
    pub fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((what, _)) = self.at_question() else { return };
        let begin = |place: cb_types::LessonPlace, _, window: &mut Window, cx: &mut App| {
            from_lesson::discuss(place.at, true, window, cx);
        };
        from_lesson::with_lessons(what, begin, window, cx);
    }
}

/// What the folded card shows of a lesson: the idea itself. The book and the chapter, which come first, stand over the
/// dialogue, and the steps of the chapter are there when it is unfolded.
pub(super) fn in_short(text: &str) -> &str {
    let after_head = text.split_once("\n\n").map_or("", |(_, rest)| rest);
    let after_steps = match after_head.split_once("\n\n") {
        Some((steps, rest)) if steps.starts_with("The chapter argues:") => rest,
        _ => after_head,
    };
    if after_steps.trim().is_empty() { text } else { after_steps }
}

/// Whether `t` is the lesson's own question, hint or answer, which no AI wrote.
pub(super) fn is_the_lessons(seed: &Seed, t: &Turn) -> bool {
    let Seed::Lesson(seed) = seed else { return false };
    let says = |words: &str| t.content.trim() == words.trim();
    let told = |q: &cb_types::LessonQuestion| cb_text::lessons::answer(q).as_deref().is_some_and(says);
    let of_it = |q: &cb_types::LessonQuestion| says(&q.text) || q.hint.as_deref().is_some_and(says) || told(q);
    t.role == TurnRole::Assistant && t.model.is_none() && seed.questions.iter().any(of_it)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folded_card_begins_with_the_idea() {
        // As `cb_text::lessons` writes it.
        let read = cb_text::lessons::read(cb_text::lessons::INCLUDED[0].text).course.expect("lessons");
        for (chapter, idea) in read.chapters.iter().flat_map(|c| c.ideas.iter().map(move |i| (c, i))) {
            let course = cb_types::CourseId::new();
            let at = cb_types::LessonRef { course, chapter: chapter.id.clone(), idea: Some(idea.id.clone()) };
            let seed = cb_text::lessons::seed(&read, &at).expect("the idea");
            let begins: String = idea.text.chars().take_while(|c| c.is_alphanumeric() || *c == ' ').take(20).collect();
            assert!(in_short(&seed.text).starts_with(&begins), "{}", in_short(&seed.text));
        }
        assert_eq!(in_short("Only a title"), "Only a title");
    }
}
