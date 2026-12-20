//! Finding a chapter or an idea again when the lessons for a book were replaced by newer ones. What has the same id is
//! the same, else what has the same title; nothing is guessed beyond that, because the person's work hangs on it.

use cb_types::{Chapter, Course, LessonPlace, LessonRef};

/// A title without case and punctuation.
fn bare(title: &str) -> String {
    let words = title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    words.map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

fn find<'a, T>(all: &'a [T], of: impl Fn(&T) -> (&str, &str), id: &str, title: &str) -> Option<&'a T> {
    let title = bare(title);
    all.iter().find(|x| of(x).0 == id).or_else(|| all.iter().find(|x| !title.is_empty() && bare(of(x).1) == title))
}

fn chapter<'a>(course: &'a Course, id: &str, title: &str) -> Option<&'a Chapter> {
    find(&course.chapters, |c| (&c.id, &c.title), id, title)
}

/// Whether both are for the same book. Whoever writes newer lessons may have given them another id.
#[must_use]
pub fn same_book(a: &Course, b: &Course) -> bool {
    a.key == b.key || (bare(&a.work) == bare(&b.work) && bare(&a.author) == bare(&b.author))
}

/// The names of a chapter and an idea, to find them by later.
#[must_use]
pub fn place_of(course: &Course, at: &LessonRef) -> Option<LessonPlace> {
    let (chapter, idea) = course.find(at)?;
    Some(LessonPlace {
        at: at.clone(),
        course_title: course.title.clone(),
        chapter_title: chapter.title.clone(),
        idea_title: idea.map(|i| i.title.clone()),
    })
}

/// Where `place` is in `course` now, or `None` if it is no longer there.
#[must_use]
pub fn follow(course: &Course, place: &LessonPlace) -> Option<LessonRef> {
    let chapter = chapter(course, &place.at.chapter, &place.chapter_title)?;
    let idea = match &place.at.idea {
        None => None,
        Some(id) => {
            let title = place.idea_title.as_deref().unwrap_or("");
            Some(find(&chapter.ideas, |i| (&i.id, &i.title), id, title)?.id.clone())
        }
    };
    Some(LessonRef { course: place.at.course, chapter: chapter.id.clone(), idea })
}

/// `place` with the ids and names it has in `course` now. Of an idea that is gone the chapter is still found; what is
/// gone altogether keeps the names it had.
#[must_use]
pub fn now_at(course: &Course, place: &LessonPlace) -> LessonPlace {
    if let Some(now) = follow(course, place).and_then(|at| place_of(course, &at)) {
        return now;
    }
    let mut now = place.clone();
    if let Some(chapter) = chapter(course, &place.at.chapter, &place.chapter_title) {
        now.at.chapter.clone_from(&chapter.id);
        now.chapter_title.clone_from(&chapter.title);
    }
    now
}

/// How many chapters of `old` are different in `new`, how many are new, and how many are gone.
#[must_use]
pub fn compare(old: &Course, new: &Course) -> (u32, u32, u32) {
    let (mut changed, mut gone, mut kept) = (0, 0, Vec::new());
    for was in &old.chapters {
        match chapter(new, &was.id, &was.title).filter(|c| !kept.contains(&&c.id)) {
            Some(is) => {
                changed += u32::from(was != is);
                kept.push(&is.id);
            }
            None => gone += 1,
        }
    }
    let added = new.chapters.iter().filter(|c| !kept.contains(&&c.id)).count();
    (changed, u32::try_from(added).unwrap_or(u32::MAX), gone)
}
