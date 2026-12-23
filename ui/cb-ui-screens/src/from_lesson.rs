//! What is begun from an idea in a lesson: a dialogue about it, a note, an essay. What a lesson has to watch and to read,
//! with the notes on it beside. And the way back from each of them to the chapter.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use cb_api::{CoreApi, CoreError, Pending};
use cb_types::{
    Chapter, Course, EntryOrigin, LessonDocument, LessonPlace, LessonRef, LessonVideo, NoteSource, WorkRef,
};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::workspace::WorkspaceEvent;
use cb_ui_kit::{PageCommand, Screen, Workspace, shell};
use gpui_kit::{
    AnyElement, App, Context, Global, InteractiveElement as _, IntoElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use crate::video::{VideoScreen, part_at};
use crate::{GoToChapter, capture, lessons, set_status, with_workspace};

/// The chapter was taken out of the lessons, or they were deleted for good.
const GONE: &str = "That chapter is no longer in the lessons";

/// Opens the dialogue about an idea, the last one or, with `again`, a new one.
pub fn discuss(at: LessonRef, again: bool, window: &mut Window, cx: &mut App) {
    begin(
        move |core| core.discuss_idea(at, again),
        |v, ws, window, cx| ws.open(Screen::Dialogue { id: Some(v.id) }, window, cx),
        window,
        cx,
    );
}

/// Opens an empty box for a note about a chapter or an idea. `question` stands in it as long as nothing is written.
pub fn write_note(place: LessonPlace, source: NoteSource, question: Option<String>, window: &mut Window, cx: &mut App) {
    capture::open_about_lesson(source, place, question, window, cx);
}

/// Opens a blank essay that belongs to the chapter, named after `question`. With two pages it goes to the other side:
/// who writes about a chapter wants it in sight.
pub fn begin_essay(at: LessonRef, question: String, window: &mut Window, cx: &mut App) {
    begin(
        move |core| core.begin_lesson_essay(at, question),
        |doc, ws, window, cx| {
            let essay = Screen::Essay { doc: Some(doc) };
            if ws.beside.is_some() { ws.open_beside(essay, window, cx) } else { ws.open(essay, window, cx) }
            ws.refresh_lists(cx);
        },
        window,
        cx,
    );
}

/// Opens a video of a lesson with the notes on it beside: `this` one of its `videos`, or else the one that is open
/// already, or the first.
pub fn watch(at: LessonRef, videos: &[LessonVideo], this: Option<usize>, window: &mut Window, cx: &mut App) {
    let this = this.and_then(|ix| videos.get(ix));
    let shown = |screen: &Screen| match screen {
        Screen::YouTube { video, .. } => match this {
            Some(this) => Some(this).filter(|v| v.youtube == *video),
            None => videos.iter().find(|v| v.youtube == *video),
        },
        _ => None,
    };
    let open = Workspace::global(cx).and_then(|ws| {
        ws.read(cx).tabs.iter().find_map(|t| Some((shown(&t.screen)?, t.view.view.clone().downcast::<VideoScreen>().ok())))
    });
    let Some(video) = open.as_ref().map(|(video, _)| *video).or(this).or(videos.first()) else { return };
    let from = match &open {
        None => Some(video.from_secs).filter(|secs| *secs > 0),
        // It stays where it is, unless another part of the same video is asked for.
        Some((_, page)) => {
            let in_parts = videos.iter().filter(|v| v.youtube == video.youtube).count() > 1;
            let secs = page.as_ref().map_or(0.0, |page| page.read(cx).snapshot.position_secs);
            let begins = part_at(videos, &video.youtube, secs).map(|ix| videos[ix].from_secs);
            this.map(|this| this.from_secs).filter(|from| in_parts && begins != Some(*from))
        }
    };
    let screen = Screen::YouTube { video: video.youtube.clone(), title: video.title.clone().into() };
    with_notes(at, screen, from, window, cx);
}

/// Opens a text of a lesson with the notes on it beside.
pub fn read(at: LessonRef, document: &LessonDocument, window: &mut Window, cx: &mut App) {
    let screen = Screen::Web { address: document.address.clone(), title: document.title.clone().into() };
    with_notes(at, screen, None, window, cx);
}

fn with_notes(at: LessonRef, screen: Screen, from: Option<u32>, window: &mut Window, cx: &mut App) {
    begin(
        move |core| core.begin_lesson_notes(at),
        move |doc, ws, window, cx| {
            ws.open_with_notes(screen.clone(), Screen::Essay { doc: Some(doc) }, window, cx);
            if let Some(secs) = from {
                cx.emit(WorkspaceEvent::VideoAt { screen, secs, play: false });
            }
            ws.refresh_lists(cx);
        },
        window,
        cx,
    );
}

/// Opens the notes on a lesson beside the page in use, which shows what they are about.
pub(crate) fn open_notes(at: LessonRef, window: &mut Window, cx: &mut App) {
    begin(
        move |core| core.begin_lesson_notes(at),
        |doc, ws, window, cx| {
            ws.open_beside(Screen::Essay { doc: Some(doc) }, window, cx);
            ws.refresh_lists(cx);
        },
        window,
        cx,
    );
}

/// The lesson a video or a text belongs to, and its videos.
#[derive(Clone, Debug)]
pub(crate) struct InLesson {
    pub at: LessonRef,
    pub videos: Vec<LessonVideo>,
}

/// Looks for the lesson that `has` it: first in the course that was open last, and there where the person is.
pub(crate) async fn lesson_with(core: Arc<dyn CoreApi>, has: impl Fn(&Chapter) -> bool) -> Option<InLesson> {
    for course in core.courses().await.ok()? {
        let Ok(view) = core.course(course.id).await else { continue };
        let here = view.at.as_ref().and_then(|at| view.course.chapter(&at.chapter));
        if let Some(chapter) = here.into_iter().chain(&view.course.chapters).find(|c| has(c)) {
            let at = LessonRef { course: view.id, chapter: chapter.id.clone(), idea: None };
            return Some(InLesson { at, videos: chapter.videos.clone() });
        }
    }
    None
}

/// A dialogue or an essay is being begun: a second click on the button must not begin another.
#[derive(Default)]
struct Beginning(bool);
impl Global for Beginning {}

fn begin<T: 'static>(
    ask: impl FnOnce(&dyn CoreApi) -> Pending<T>,
    open: impl FnOnce(T, &mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if std::mem::replace(&mut cx.default_global::<Beginning>().0, true) {
        return;
    }
    let pending = ask(&*cb_ui_kit::core(cx));
    window
        .spawn(cx, async move |cx| {
            let begun: Result<T, CoreError> = pending.await;
            cx.update(|window, cx| {
                cx.default_global::<Beginning>().0 = false;
                match begun {
                    Ok(it) => with_workspace(window, cx, move |ws, window, cx| open(it, ws, window, cx)),
                    Err(e) => set_status(window, cx, e.to_string()),
                }
            })
            .ok();
        })
        .detach();
}

/// The book of these lessons, as a note names it. The year only if it is one: a lesson may say "c. 350 BC".
pub(crate) fn source_of(course: &Course) -> NoteSource {
    let author = Some(course.author.trim().to_owned()).filter(|a| !a.is_empty());
    let year = course.year.as_deref().and_then(|y| y.trim().parse().ok());
    NoteSource { author, work: course.work.clone(), year }
}

// ---- the way back ----

/// Where something was made from, and the lessons if that chapter is still in them.
#[derive(Clone, Debug)]
pub struct MadeFrom {
    pub place: LessonPlace,
    pub course: Option<Course>,
}

/// Looks up where a note, a dialogue or an essay was made from, with the names that are there now.
pub(crate) async fn made_from(core: Arc<dyn CoreApi>, what: WorkRef) -> Option<MadeFrom> {
    let mut place = core.lesson_of(what).await.ok().flatten()?;
    let course = core.course(place.at.course).await.ok().map(|v| v.course);
    let course = course.filter(|c| c.chapter(&place.at.chapter).is_some());
    if course.as_ref().is_some_and(|c| c.find(&place.at).is_none()) {
        // Only the idea is gone.
        place.at.idea = None;
    }
    Some(MadeFrom { place, course })
}

/// Does `then` with the lessons `what` was made from, and its place in them. Says so if that is gone.
pub(crate) fn with_lessons(
    what: WorkRef,
    then: impl FnOnce(LessonPlace, Course, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let found = made_from(cb_ui_kit::core(cx), what);
    window
        .spawn(cx, async move |cx| {
            let found = found.await;
            cx.update(|window, cx| match found {
                Some(MadeFrom { place, course: Some(course) }) => then(place, course, window, cx),
                _ => set_status(window, cx, GONE),
            })
            .ok();
        })
        .detach();
}

/// Opens the chapter something was made from, at its idea.
pub(crate) fn go_back(what: WorkRef, window: &mut Window, cx: &mut App) {
    with_lessons(what, |place, _, window, cx| lessons::show(place.at, window, cx), window, cx);
}

/// The open dialogues and essays that were begun from a chapter, for the palette and the menus.
#[derive(Default)]
struct FromLessons(HashSet<WorkRef>);
impl Global for FromLessons {}

pub(crate) fn remember(what: WorkRef, from_a_chapter: bool, cx: &mut App) {
    let known = &mut cx.default_global::<FromLessons>().0;
    if from_a_chapter { known.insert(what) } else { known.remove(&what) };
}

/// Whether there is a chapter to go back to.
pub(crate) fn has_chapter(what: WorkRef, cx: &App) -> bool {
    cx.try_global::<FromLessons>().is_some_and(|known| known.0.contains(&what))
}

pub(crate) fn palette_commands() -> Vec<PageCommand> {
    let about = |screen: &Screen, cx: &App| match screen {
        Screen::Dialogue { id: Some(id) } => has_chapter(WorkRef::Dialogue(*id), cx),
        Screen::Essay { doc: Some(doc) } => has_chapter(WorkRef::Essay(*doc), cx),
        _ => false,
    };
    vec![PageCommand { label: "Go to the chapter", about, action: Rc::new(GoToChapter) }]
}

/// Whether a note may be one made from lessons: written about an idea, or kept from a dialogue, which may be about one.
pub(crate) fn may_be(origin: &EntryOrigin) -> bool {
    matches!(origin, EntryOrigin::Lesson { .. } | EntryOrigin::Dialogue { .. })
}

/// The line on the page of a note that leads back to the chapter. Only words if that is gone.
pub(crate) fn row(made: &MadeFrom) -> AnyElement {
    let words = format!("Lessons: {}", made.place.chapter_title);
    let line = div().text_size(px(13.)).line_height(px(20.)).text_color(c(colors::TEXT_STATUS));
    if made.course.is_none() {
        return line.child(words).into_any_element();
    }
    let at = made.place.at.clone();
    // As wide as its words, so that only they can be clicked.
    let link = shell::pressable(div().id("note-lessons"), Role::Link, words.clone())
        .min_w_0()
        .hover(|s| s.underline().text_color(c(colors::TEXT)))
        .child(words)
        .on_click(move |_, window, cx| lessons::show(at.clone(), window, cx));
    line.flex().child(link).into_any_element()
}
