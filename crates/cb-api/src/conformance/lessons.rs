//! Lessons: what a person made from them outlives every change to them. None of these cases needs a model.

use cb_types::{
    Capture, CoreEvent, CourseId, DialogueMode, DialogueQuery, DialogueView, EntryOrigin, LessonDone, LessonPlace,
    LessonRef, LessonSay, LessonStep, LessonsFrom, SaveReason, TrashRef, TurnOptions, TurnRole, TurnStatus, WorkRef,
};

use super::support::{Ctx, WORK_LIMIT, ensure, fails, ok, run_case};

type Outcome = (&'static str, Result<(), String>);

pub(super) async fn all(cx: &Ctx) -> Vec<Outcome> {
    let limit = super::CASE_LIMIT;
    let mut out = Vec::new();
    macro_rules! case {
        ($($name:ident),* $(,)?) => {$(
            out.push((stringify!($name), run_case(stringify!($name), limit, $name(cx)).await));
        )*};
    }
    case!(
        lessons_are_updated_and_put_back,
        lessons_removed_leave_what_was_made,
        an_idea_begins_with_its_question,
        an_essay_begins_from_a_chapter,
        the_notes_on_a_lesson_begin_with_its_topics,
        the_steps_of_a_lesson_are_marked,
    );
    out
}

/// Lessons of two chapters for a book called `tok`.
fn lessons(tok: &str) -> String {
    format!(
        "---\ncommon-lessons: 1\nid: {tok}\nwork: {tok}\nauthor: Somebody\n---\n# Reading {tok}\n\
         ## The first {{#one}}\n\
         ### Idea: The way in {{#in}}\nText: It begins here.\nQuestion: Where does {tok} begin?\n\
         A good answer covers:\n- It begins here.\nHint: Look at the first page of {tok}.\nQuestion: And then?\n\
         ### Idea: The way on {{#on}}\nQuestion: Where does it go?\n\
         ## The second {{#two}}\n\
         ### Idea: The way out {{#out}}\nQuestion: Where does it end?\n"
    )
}

/// The same, changed: the second chapter has another title and another idea, and there is a third one.
fn newer(tok: &str) -> String {
    lessons(tok).replace("The second", "The other").replace("The way out {#out}", "The door {#door}")
        + "## The third {#three}\n### Idea: After it {#after}\nQuestion: What now?\n"
}

fn at(course: CourseId, chapter: &str, idea: Option<&str>) -> LessonRef {
    LessonRef { course, chapter: chapter.to_owned(), idea: idea.map(str::to_owned) }
}

async fn add(cx: &Ctx, text: String) -> Result<CourseId, String> {
    let id = ok("add_lessons", cx.api.add_lessons(text, None)).await?;
    cx.wait_event("LessonsChanged", WORK_LIMIT, |e| matches!(e, CoreEvent::LessonsChanged)).await?;
    Ok(id)
}

/// A note on the idea "The way out" of the second chapter.
async fn note(cx: &Ctx, course: CourseId, tok: &str) -> Result<WorkRef, String> {
    let place = LessonPlace {
        at: at(course, "two", Some("out")),
        course_title: format!("Reading {tok}"),
        chapter_title: "The second".to_owned(),
        idea_title: Some("The way out".to_owned()),
    };
    let c = Capture { origin: EntryOrigin::Lesson { place }, ..Ctx::new_capture(format!("What I think of it {tok}")) };
    cx.capture(&c).await?;
    Ok(WorkRef::Note(c.id))
}

async fn is_there(cx: &Ctx, note: WorkRef) -> Result<(), String> {
    let WorkRef::Note(id) = note else { return Err("not a note".to_owned()) };
    ok("entry_detail", cx.api.entry_detail(id)).await?.map(|_| ()).ok_or_else(|| "the note is gone".to_owned())
}

pub(super) async fn lessons_are_updated_and_put_back(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let check = ok("check_lessons", cx.api.check_lessons(LessonsFrom::Text(lessons(&tok)))).await?;
    ensure!(check.can_be_added() && check.known.is_none() && check.chapters == 2, "a first check says {check:?}");
    let id = add(cx, check.text).await?;
    fails("adding them twice", cx.api.add_lessons(lessons(&tok), None)).await?;
    fails("adding what is no lesson file", cx.api.add_lessons(tok.clone(), None)).await?;
    ok("leave_off", cx.api.leave_off(at(id, "two", Some("out")))).await?;
    let mine = note(cx, id, &tok).await?;
    let was = ok("course", cx.api.course(id)).await?;
    ensure!(was.yours.len() == 1 && was.yours[0].what == mine, "the note belongs to the idea: {:?}", was.yours);
    ensure!(!was.can_go_back && !was.deleted, "nothing was updated or deleted yet");

    let check = ok("check_lessons", cx.api.check_lessons(LessonsFrom::Text(newer(&tok)))).await?;
    let known = check.known.ok_or("the lessons that are there are recognised")?;
    ensure!((known.id, known.changed, known.added, known.gone) == (id, 1, 1, 0), "what is new: {known:?}");
    let same = ok("updating", cx.api.add_lessons(check.text, Some(id))).await?;
    ensure!(same == id, "newer lessons take the place of the older ones");
    let now = ok("course", cx.api.course(id)).await?;
    ensure!(now.can_go_back && now.course.chapters.len() == 3, "the newer ones are there");
    ensure!(now.at.as_ref().is_some_and(|a| a.chapter == "two"), "they are where they were: {:?}", now.at);
    let w = now.yours.first().ok_or("the note is still listed")?;
    ensure!(w.what == mine && w.chapter_title == "The other", "it stands under its chapter: {w:?}");
    ensure!(now.course.find(&w.at).is_none(), "and under no idea that it wasn't made from: {w:?}");

    ok("lessons_before", cx.api.lessons_before(id)).await?;
    let back = ok("course", cx.api.course(id)).await?;
    ensure!(back.course == was.course && back.yours == was.yours, "the ones from before are back as they were");
    ok("lessons_before", cx.api.lessons_before(id)).await?;
    ensure!(ok("course", cx.api.course(id)).await?.course == now.course, "doing it twice changes nothing");

    let other = lessons(&cx.token());
    fails("lessons for another book in their place", cx.api.add_lessons(other, Some(id))).await?;
    Ok(())
}

pub(super) async fn lessons_removed_leave_what_was_made(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let id = add(cx, lessons(&tok)).await?;
    let mine = note(cx, id, &tok).await?;
    ok("remove_lessons", cx.api.remove_lessons(id)).await?;
    let listed = async || Ok::<_, String>(ok("courses", cx.api.courses()).await?.iter().any(|c| c.id == id));
    ensure!(!listed().await?, "removed lessons aren't listed");
    ensure!(ok("course", cx.api.course(id)).await?.deleted, "but can still be read");
    let in_trash = ok("trash", cx.api.trash()).await?.into_iter().find(|t| t.what == TrashRef::Lessons(id));
    ensure!(in_trash.is_some_and(|t| t.title == format!("Reading {tok}")), "they are in the trash by their title");
    is_there(cx, mine).await?;

    ok("restore", cx.api.restore_from_trash(TrashRef::Lessons(id))).await?;
    ensure!(listed().await?, "they are back");
    ensure!(ok("course", cx.api.course(id)).await?.yours.len() == 1, "with what was made from them");

    ok("remove_lessons", cx.api.remove_lessons(id)).await?;
    add(cx, newer(&tok)).await?;
    ensure!(listed().await?, "added again, they are the ones that were removed");
    ensure!(ok("course", cx.api.course(id)).await?.yours.len() == 1, "or what was made from them would hang on the trash");

    // Other lessons for the book, which took over the id the removed ones have.
    ok("remove_lessons", cx.api.remove_lessons(id)).await?;
    let second = add(cx, lessons(&tok).replace(&format!("id: {tok}"), &format!("id: {tok}-2"))).await?;
    ok("updating", cx.api.add_lessons(lessons(&tok), Some(second))).await?;
    fails("two lessons with one id", cx.api.restore_from_trash(TrashRef::Lessons(id))).await?;
    ok("remove_lessons", cx.api.remove_lessons(second)).await?;
    ok("restore", cx.api.restore_from_trash(TrashRef::Lessons(id))).await?;

    ok("remove_lessons", cx.api.remove_lessons(id)).await?;
    let both = vec![TrashRef::Lessons(id), TrashRef::Lessons(second)];
    let gone = ok("delete_for_good", cx.api.delete_for_good(both)).await?;
    ensure!(gone == 2, "{gone} of two were deleted");
    fails("lessons that are gone", cx.api.course(id)).await?;
    is_there(cx, mine).await?;
    let place = ok("lesson_of", cx.api.lesson_of(mine)).await?.ok_or("the note still says where it is from")?;
    ensure!(place.chapter_title == "The second", "by the names it was made under: {place:?}");
    Ok(())
}

/// What stands in the dialogue, without what isn't shown.
fn shown(v: &DialogueView) -> Vec<&str> {
    let live = v.turns.iter().filter(|t| t.status != TurnStatus::Superseded && !t.content.is_empty());
    live.map(|t| t.content.as_str()).collect()
}

pub(super) async fn an_idea_begins_with_its_question(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let id = add(cx, lessons(&tok)).await?;
    let idea = at(id, "one", Some("in"));
    let question = format!("Where does {tok} begin?");
    let v = ok("discuss_idea", cx.api.discuss_idea(idea.clone(), false)).await?;
    ensure!(shown(&v) == [question.as_str()] && v.writing.is_none(), "it begins with the question: {:?}", shown(&v));
    ensure!(v.turns.iter().all(|t| t.role == TurnRole::User || t.model.is_none()), "no model was asked");
    let offers = v.lesson.as_ref().ok_or("what the lesson offers")?;
    ensure!(offers.hint && offers.next_question && !offers.missing, "it offers {offers:?}");

    let again = ok("discuss_idea", cx.api.discuss_idea(idea.clone(), false)).await?;
    ensure!(again.id == v.id, "the same idea is the same dialogue");
    let q = DialogueQuery { text: Some("The way in".to_owned()), include_archived: true, offset: 0, limit: 1000 };
    let list = ok("list_dialogues", cx.api.list_dialogues(q)).await?;
    ensure!(list.items.iter().all(|d| d.id != v.id), "one that was only opened isn't listed");
    ensure!(ok("course", cx.api.course(id)).await?.yours.is_empty(), "nor is it the reader's");

    let hint = ok("lesson_say", cx.api.lesson_say(v.id, LessonSay::Hint)).await?;
    ensure!(shown(&hint).len() == 2 && hint.lesson.as_ref().is_some_and(|l| !l.hint), "the hint: {:?}", shown(&hint));
    let twice = ok("lesson_say", cx.api.lesson_say(v.id, LessonSay::Hint)).await?;
    ensure!(shown(&twice).len() == 2, "a hint is given once");
    let o = TurnOptions { move_id: Some("lesson_gap".to_owned()), ..TurnOptions::default() };
    fails("what is missing before anything was said", cx.api.send_turn(v.id, String::new(), o)).await?;
    fails("the lesson's words written by a model", cx.api.regenerate(v.id, TurnOptions::default())).await?;

    let mode = ok("open_in_mode", cx.api.open_in_mode(v.id, DialogueMode::Socratic, TurnOptions::default())).await?;
    ensure!(mode.mode == DialogueMode::Socratic && shown(&mode) == shown(&hint), "the question stays: {:?}", shown(&mode));
    let next = ok("lesson_say", cx.api.lesson_say(v.id, LessonSay::NextQuestion)).await?;
    ensure!(shown(&next).last() == Some(&"And then?"), "the next question: {:?}", shown(&next));
    let on = next.lesson.and_then(|l| l.next_idea).ok_or("after the last question comes the next idea")?;
    ensure!(on.0 == at(id, "one", Some("on")) && on.1 == "The way on", "it is {on:?}");

    let new = ok("discuss_idea", cx.api.discuss_idea(idea, true)).await?;
    ensure!(new.id != v.id && shown(&new) == [question.as_str()], "a new one when it is asked for");
    fails("an idea that isn't there", cx.api.discuss_idea(at(id, "one", Some("out")), false)).await?;
    Ok(())
}

pub(super) async fn an_essay_begins_from_a_chapter(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let id = add(cx, lessons(&tok)).await?;
    let mine = note(cx, id, &tok).await?;
    let chapter = at(id, "two", None);
    let question = format!("Is {tok} a book about its own end, and {}?", "what would follow from that ".repeat(4));
    let blank = ok("begin_lesson_essay", cx.api.begin_lesson_essay(chapter.clone(), question.clone())).await?;
    let essay = ok("begin_lesson_essay", cx.api.begin_lesson_essay(chapter.clone(), question)).await?;
    ensure!(blank != essay, "each is an essay of its own");
    let folio = ok("folio", cx.api.folio(essay)).await?;
    ensure!(folio.notes.iter().any(|n| WorkRef::Note(n.entry.id) == mine), "the chapter's notes lie beside it");
    let place = ok("lesson_of", cx.api.lesson_of(WorkRef::Essay(essay))).await?;
    ensure!(place.is_some_and(|p| p.at == chapter), "it belongs to the chapter");
    let yours = ok("course", cx.api.course(id)).await?.yours;
    let titled = yours.iter().find(|w| w.what == WorkRef::Essay(essay)).map(|w| w.title.clone());
    let titled = titled.ok_or("it is listed there")?;
    ensure!(titled.starts_with(&format!("Is {tok}")) && titled.chars().count() <= 84, "it is called {titled:?}");

    ok("save_doc", cx.api.save_doc(essay, format!("It is. {tok}"), SaveReason::Autosave)).await?;
    for doc in [blank, essay] {
        ok("close_doc", cx.api.close_doc(doc, None, None)).await?;
    }
    let yours = ok("course", cx.api.course(id)).await?.yours;
    ensure!(yours.iter().any(|w| w.what == WorkRef::Essay(essay)), "the one with words stays: {yours:?}");
    ensure!(yours.iter().all(|w| w.what != WorkRef::Essay(blank)), "the blank one is gone: {yours:?}");
    is_there(cx, mine).await?;
    let recent = ok("recent_docs", cx.api.recent_docs(0)).await?;
    ensure!(recent.iter().all(|d| d.meta.id != blank), "nor is the blank one among the essays");
    Ok(())
}

/// Two lessons of a course called `tok`, each with a video, a text and a question.
fn in_steps(tok: &str) -> String {
    let lesson = |title: &str, id: &str| {
        format!(
            "## {title} {{#{id}}}\nWatch:\n- [A video](https://www.youtube.com/watch?v=aqz-KE-bpKQ)\n\
             Read:\n- [A text](https://example.org/{tok}/{id})\nTopics:\n- What moves\n- What rests\n\
             ### Check yourself\nQuestion: Does it move?\nAnswer: It does.\n"
        )
    };
    let head = format!("---\ncommon-lessons: 1\nid: {tok}\nwork: Course {tok}\nauthor: Somebody\n---\n");
    head + &lesson("Motion", "one") + &lesson("Rest", "two")
}

pub(super) async fn the_notes_on_a_lesson_begin_with_its_topics(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let id = add(cx, in_steps(&tok)).await?;
    let notes = |chapter: &str| cx.api.begin_lesson_notes(at(id, chapter, None));
    let doc = ok("begin_lesson_notes", notes("one")).await?;
    let place = ok("lesson_of", cx.api.lesson_of(WorkRef::Essay(doc))).await?;
    ensure!(place.is_some_and(|p| p.at == at(id, "one", None)), "they belong to the lesson");
    let opened = ok("open_essay", cx.api.open_essay(doc)).await?;
    ensure!(opened.sheet && opened.meta.title == "Motion", "it is a sheet for notes: {:?}", opened.meta);
    let text = opened.text.replace("\r\n", "\n");
    ensure!(text.starts_with("# Motion\n") && text.contains("\n## What moves\n"), "with headings: {text}");
    ensure!(text.contains(&format!("https://example.org/{tok}/one")), "and what there is to read: {text}");
    let folder = opened.meta.path.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    ensure!(folder.as_deref() == Some(format!("Course {tok}").as_str()), "in a folder for the course: {folder:?}");

    ensure!(ok("again", notes("one")).await? == doc, "there is one sheet for each lesson");
    let other = ok("begin_lesson_notes", notes("two")).await?;
    ensure!(other != doc, "another lesson has its own");
    ok("save_doc", cx.api.save_doc(doc, format!("{text}\nIt does move. {tok}"), SaveReason::Autosave)).await?;
    for doc in [doc, other] {
        ok("close_doc", cx.api.close_doc(doc, None, None)).await?;
    }
    let yours = ok("course", cx.api.course(id)).await?.yours;
    ensure!(yours.iter().any(|w| w.what == WorkRef::Essay(doc)), "the ones with words stay: {yours:?}");
    ensure!(yours.iter().all(|w| w.what != WorkRef::Essay(other)), "where nothing was written they go: {yours:?}");
    ensure!(ok("again", notes("one")).await? == doc, "they are found again after they were closed");
    let kept = ok("open_essay", cx.api.open_essay(doc)).await?;
    ensure!(kept.text.contains("It does move."), "with what was written");
    let new = ok("begin_lesson_notes", notes("two")).await?;
    ensure!(new != other, "and new ones can be begun");
    ok("set_where_stopped", cx.api.set_where_stopped(new, Some(format!("Go on with the video. {tok}")))).await?;
    ok("close_doc", cx.api.close_doc(new, None, None)).await?;
    ensure!(ok("again", notes("two")).await? == new, "a note for next time keeps the sheet it was left on");
    // What was written and taken out again is in the versions, and those go with the sheet.
    let opened = ok("open_essay", cx.api.open_essay(new)).await?;
    ok("set_where_stopped", cx.api.set_where_stopped(new, None)).await?;
    for text in [format!("{}\nIt rests. {tok}", opened.text), opened.text] {
        ok("save_doc", cx.api.save_doc(new, text, SaveReason::Explicit)).await?;
    }
    ok("close_doc", cx.api.close_doc(new, None, None)).await?;
    ensure!(ok("again", notes("two")).await? == new, "so a sheet with words in its versions stays");
    fails("notes on a lesson that isn't there", notes("three")).await?;
    Ok(())
}

pub(super) async fn the_steps_of_a_lesson_are_marked(cx: &Ctx) -> Result<(), String> {
    let tok = cx.token();
    let id = add(cx, in_steps(&tok)).await?;
    let step = |step: LessonStep| LessonDone { chapter: "one".to_owned(), step };
    for s in [LessonStep::Watch, LessonStep::Read, LessonStep::Watch] {
        ok("mark_lesson_step", cx.api.mark_lesson_step(id, step(s), true)).await?;
    }
    let v = ok("course", cx.api.course(id)).await?;
    ensure!(v.done == [step(LessonStep::Watch), step(LessonStep::Read)], "each is marked once: {:?}", v.done);
    let one = v.course.chapter("one").ok_or("the first lesson")?;
    ensure!(v.is_done("one", LessonStep::Read) && !v.is_finished(one), "there is a step left");
    ok("mark_lesson_step", cx.api.mark_lesson_step(id, step(LessonStep::Check), true)).await?;
    let v = ok("course", cx.api.course(id)).await?;
    let (one, two) = (v.course.chapter("one").ok_or("one")?, v.course.chapter("two").ok_or("two")?);
    ensure!(v.is_finished(one) && !v.is_finished(two), "one lesson is finished: {:?}", v.done);

    // Newer lessons keep what was done.
    let newer = in_steps(&tok).replace("## Motion", "## How things move");
    ok("updating", cx.api.add_lessons(newer, Some(id))).await?;
    ok("mark_lesson_step", cx.api.mark_lesson_step(id, step(LessonStep::Read), false)).await?;
    let v = ok("course", cx.api.course(id)).await?;
    ensure!(v.done == [step(LessonStep::Watch), step(LessonStep::Check)], "one is no longer done: {:?}", v.done);
    // A lesson with another id is found by its title, and what is done in it with it.
    let moved = in_steps(&tok).replace("## Motion {#one}", "## How things move {#uno}");
    ok("updating", cx.api.add_lessons(moved, Some(id))).await?;
    let v = ok("course", cx.api.course(id)).await?;
    let uno = |step: LessonStep| LessonDone { chapter: "uno".to_owned(), step };
    ensure!(v.done == [uno(LessonStep::Watch), uno(LessonStep::Check)], "they follow the lesson: {:?}", v.done);
    let nowhere = LessonDone { chapter: "three".to_owned(), step: LessonStep::Read };
    fails("marking a lesson that isn't there", cx.api.mark_lesson_step(id, nowhere, true)).await?;
    Ok(())
}
