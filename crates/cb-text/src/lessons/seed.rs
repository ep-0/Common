//! What a dialogue about an idea goes by, and what the lesson has to offer at each point of it. All of that is worked out
//! from what was said, so nothing has to be kept in step when a message is changed or a reply written again.

use cb_types::{Course, LessonNow, LessonQuestion, LessonRef, LessonSeed, Turn, TurnRole, TurnStatus};

use super::pair::place_of;
use super::tidy::plain;

/// What the model is told the reader said when the lesson puts a hint or its next question into the dialogue.
pub const HINT_ASKED: &str = "Give me a hint.";
pub const NEXT_ASKED: &str = "Please go on to the next question.";

/// The most characters of a lesson a dialogue goes by, and of each part of it.
const MOST: usize = 2_800;
const ARGUMENT: usize = 450;
const ARGUMENT_STEPS: usize = 5;
const TEXT: usize = 1_200;
const PASSAGES: usize = 350;
const MISREADING: usize = 250;
const AGAINST: usize = 450;

/// The idea as a dialogue about it is given it: without what a good answer has, which would give the answers away.
#[must_use]
pub fn seed(course: &Course, at: &LessonRef) -> Option<LessonSeed> {
    let place = place_of(course, at)?;
    let (chapter, idea) = course.find(at)?;
    let idea = idea?;
    let mut parts: Vec<String> = Vec::new();

    let mut head = format!("{}, {}", course.author, course.work);
    head.push_str(&format!("\nChapter: {}", chapter.title));
    if let Some(place) = &chapter.place {
        head.push_str(&format!(" ({place})"));
    }
    head.push_str(&format!("\nIdea: {}", idea.title));
    parts.push(head);

    let steps = chapter.argument.iter().take(ARGUMENT_STEPS).zip(1..).map(|(step, n)| format!("{n}. {step}"));
    let steps = whole(steps, ARGUMENT);
    if !steps.is_empty() {
        parts.push(format!("The chapter argues:\n{}", steps.join("\n")));
    }
    let text = sentences(&plain(&idea.text, &mut Vec::new()), TEXT);
    if !text.is_empty() {
        parts.push(text);
    }
    let passages = idea.passages.iter().map(|p| match &p.place {
        Some(place) => format!("\u{201C}{}\u{201D} ({place})", p.quote),
        None => format!("\u{201C}{}\u{201D}", p.quote),
    });
    let passages = whole(passages, PASSAGES);
    if !passages.is_empty() {
        parts.push(format!("In the book's own words: {}", passages.join(" ")));
    }
    if let Some(m) = idea.misreadings.first() {
        parts.push(format!("Often misread: {}", sentences(m, MISREADING)));
    }
    if let Some(o) = idea.objections.first() {
        let reply = o.reply.as_deref().map_or("", str::trim);
        let against = sentences(&o.text, if reply.is_empty() { AGAINST } else { AGAINST * 3 / 5 });
        let left = AGAINST.saturating_sub(against.chars().count());
        parts.push(format!("Against it: {against}"));
        if !reply.is_empty() {
            parts.push(format!("What {} could reply: {}", course.author, sentences(reply, left)));
        }
    }
    let mut text = String::new();
    for part in parts {
        if text.chars().count() + part.chars().count() + 2 > MOST {
            break;
        }
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&part);
    }
    let next = chapter.ideas.iter().skip_while(|i| i.id != idea.id).nth(1).map(|i| {
        let at = LessonRef { idea: Some(i.id.clone()), ..at.clone() };
        (at, i.title.clone())
    });
    Some(LessonSeed { place, text, questions: idea.questions.clone(), next })
}

/// As many of `all` as fit into `most` characters, none of them cut. A quotation that is cut is no quotation.
fn whole(all: impl Iterator<Item = String>, most: usize) -> Vec<String> {
    let mut used = 0;
    all.take_while(|x| {
        used += x.chars().count() + 1;
        used <= most + 1
    })
    .collect()
}

/// The first sentences of `text` that fit into `most` characters. One that is too long by itself is cut at a word.
fn sentences(text: &str, most: usize) -> String {
    let text = text.trim();
    let Some((cut, _)) = text.char_indices().nth(most) else { return text.to_owned() };
    let head = &text[..cut];
    let mut end = None;
    let mut chars = head.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let closes = |c: char| matches!(c, '"' | '\u{201D}' | '\u{2019}' | ')' | '\'');
        let after = chars.peek().map(|(_, c)| *c);
        if matches!(c, '.' | '?' | '!' | '\n') && after.is_none_or(|a| a.is_whitespace() || closes(a)) {
            end = Some(i + c.len_utf8() + after.filter(|a| closes(*a)).map_or(0, char::len_utf8));
        }
    }
    match end.filter(|e| *e * 3 >= cut) {
        Some(end) => head[..end].trim_end().to_owned(),
        None => {
            let word = head.rfind(char::is_whitespace).unwrap_or(cut);
            format!("{}\u{2026}", head[..word].trim_end_matches([' ', '\n', ',', ';', ':']))
        }
    }
}

fn live(turns: &[Turn]) -> impl DoubleEndedIterator<Item = &Turn> {
    turns.iter().filter(|t| t.status != TurnStatus::Superseded)
}

fn says(t: &Turn, words: &str) -> bool {
    t.role == TurnRole::Assistant && t.content.trim() == words.trim()
}

/// The question that was put last, and the turns after it.
fn current<'s, 't>(seed: &'s LessonSeed, turns: &'t [Turn]) -> Option<(&'s LessonQuestion, Vec<&'t Turn>)> {
    let mut after = Vec::new();
    for t in live(turns).rev() {
        if let Some(q) = seed.questions.iter().find(|q| says(t, &q.text)) {
            return Some((q, after));
        }
        after.push(t);
    }
    None
}

fn spoken(t: &Turn) -> bool {
    t.role == TurnRole::User && !t.content.trim().is_empty()
}

/// The question that was put last, whether or not anything was said to it.
#[must_use]
pub fn last_question<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s LessonQuestion> {
    current(seed, turns).map(|(q, _)| q)
}

/// The question the dialogue is about now, once the reader has said something to it.
#[must_use]
pub fn current_question<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s LessonQuestion> {
    let (q, after) = current(seed, turns)?;
    after.iter().any(|t| spoken(t)).then_some(q)
}

/// The points of a good answer, for a reader who asks for it.
#[must_use]
pub fn answer(q: &LessonQuestion) -> Option<String> {
    match q.covers.as_slice() {
        [] => None,
        [one] => Some(format!("The point of a good answer is this. {one}\n\nWould you dispute it?")),
        all => {
            let points: Vec<String> = all.iter().map(|p| format!("- {p}")).collect();
            Some(format!("A good answer has these points:\n\n{}\n\nIs there one you would dispute?", points.join("\n")))
        }
    }
}

/// What the reader wrote about the question that was put last, oldest first, with `now` at the end; no more than the last
/// `most` characters of it.
#[must_use]
pub fn said_to_it(seed: &LessonSeed, turns: &[Turn], now: &str, most: usize) -> Vec<String> {
    let after = current(seed, turns).map(|(_, after)| after).unwrap_or_default();
    let newest_first = std::iter::once(now.trim()).chain(after.into_iter().filter(|t| spoken(t)).map(|t| t.content.trim()));
    let mut left = most;
    let mut said = Vec::new();
    for text in newest_first.filter(|t| !t.is_empty()) {
        let long = text.chars().count();
        if left == 0 {
            break;
        }
        said.push(if long > left { sentences(text, left) } else { text.to_owned() });
        left = left.saturating_sub(long);
    }
    said.reverse();
    said
}

/// The hint for the question that was put last, as long as nothing was said to it and the hint isn't there yet.
#[must_use]
pub fn hint_to_give<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s str> {
    let (q, after) = current(seed, turns)?;
    let hint = q.hint.as_deref()?;
    (!after.iter().any(|t| spoken(t) || says(t, hint))).then_some(hint)
}

/// The first question of the idea that wasn't put yet.
#[must_use]
pub fn next_question<'s>(seed: &'s LessonSeed, turns: &[Turn]) -> Option<&'s LessonQuestion> {
    seed.questions.iter().find(|q| !live(turns).any(|t| says(t, &q.text)))
}

/// What the lesson offers after these turns.
#[must_use]
pub fn now(seed: &LessonSeed, turns: &[Turn]) -> LessonNow {
    let next_question = next_question(seed, turns).is_some();
    let told = |q: &LessonQuestion| answer(q).is_none_or(|a| live(turns).any(|t| says(t, &a)));
    LessonNow {
        place: seed.place.clone(),
        hint: hint_to_give(seed, turns).is_some(),
        missing: current_question(seed, turns).is_some_and(|q| !told(q)),
        next_question,
        next_idea: if next_question { None } else { seed.next.clone() },
    }
}
