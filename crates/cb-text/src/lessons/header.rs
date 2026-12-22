//! The part at the top of a lesson file: `key: value` lines between two lines "---".

use cb_types::Course;

use super::{FORMAT, Line, Problems, checked_id, slug};

const KEYS: [&str; 8] = ["common-lessons", "id", "work", "author", "year", "edition", "link", "lessons-by"];
const MOST_NAME: usize = 200;

/// Fills in what the top of the file says and returns the lines below it, or `None` if this is no lesson file.
pub(super) fn read<'a, 'l>(all: &'a [Line<'l>], course: &mut Course, problems: &mut Problems) -> Option<&'a [Line<'l>]> {
    const NOT_ONE: &str =
        "this doesn't begin like a lesson file. The first lines are \"---\", then \"common-lessons: 1\".";
    let Some(start) = begins(all) else {
        problems.stop(1, NOT_ONE);
        return None;
    };
    let mut rest = &all[start + 1..];
    let end = unwrapped(all, start, problems);
    rest = &rest[..end - start - 1];

    let mut found: Vec<(&'static str, u32, String)> = Vec::new();
    let mut at = 0;
    loop {
        let Some(line) = rest.get(at) else {
            problems.stop(rest.last().map_or(all[start].n, |l| l.n), "the part at the top isn't closed. Add a line \"---\" after it.");
            break;
        };
        if line.is_rule() {
            at += 1;
            break;
        }
        // A remark in the header's own language, or the first heading below a header nobody closed.
        let in_header = |l: Option<&Line<'_>>| l.is_some_and(|l| l.is_rule() || key(l.text).is_some());
        if line.text.starts_with('#') && !in_header(rest.get(at + 1)) {
            problems.stop(line.n, "the part at the top isn't closed. Add a line \"---\" after it.");
            break;
        }
        if let Some((key, value)) = key(line.text)
            && !value.is_empty()
            && !found.iter().any(|(k, ..)| *k == key)
        {
            found.push((key, line.n, value));
        }
        at += 1;
    }
    let get = |key: &str| found.iter().find(|(k, ..)| *k == key).map(|(_, n, v)| (*n, v.clone()));
    let Some((line, format)) = get("common-lessons") else {
        problems.stop(all[start].n, NOT_ONE);
        return None;
    };
    let digits: String = format.chars().take_while(char::is_ascii_digit).collect();
    match digits.parse::<u32>() {
        Ok(n) if n > FORMAT => {
            problems.stop(line, concat!("these lessons need a newer version of ", cb_types::app_name!(), "."));
            return None;
        }
        Ok(FORMAT) => {}
        _ => {
            problems.stop(line, "this line should be \"common-lessons: 1\".");
            return None;
        }
    }
    for (key, what, into) in [("work", "book", &mut course.work), ("author", "author", &mut course.author)] {
        match get(key) {
            Some((line, name)) => {
                problems.length(line, "this name", &name, MOST_NAME);
                *into = name;
            }
            None => problems.missing(&format!("The name of the {what} is missing. Add a line that begins with \"{key}:\".")),
        }
    }
    let plain = |key: &str| get(key).map(|(_, v)| v);
    (course.year, course.edition, course.lessons_by) = (plain("year"), plain("edition"), plain("lessons-by"));
    if let Some((line, link)) = get("link") {
        let link = link.trim_matches(['<', '>']);
        let web = ["https://", "http://"].iter().any(|s| link.len() > s.len() && link.to_ascii_lowercase().starts_with(s));
        if web && !link.contains(|c: char| c.is_whitespace() || c.is_control()) {
            course.link = Some(link.to_owned());
        } else {
            problems.remark(line, "this isn't the address of a web page, so it is left out.");
        }
    }
    course.key = match get("id") {
        Some((line, id)) => checked_id(id.trim_start_matches('#'), line, problems),
        None => slug(&format!("{} {}", course.author, course.work)),
    };
    if course.key.is_empty() {
        course.key = "lessons".into();
    }
    Some(&rest[at.min(rest.len())..])
}

/// The "---" the lessons begin with. An AI may have written something before it, or put everything into a code block.
fn begins(all: &[Line<'_>]) -> Option<usize> {
    let first = all.iter().position(|l| !l.is_blank())?;
    if all[first].is_rule() {
        return Some(first);
    }
    all.iter().enumerate().skip(first).find_map(|(i, l)| {
        let next = all[i + 1..].iter().find(|l| !l.is_blank())?;
        (l.is_rule() && key(next.text).is_some_and(|(k, _)| k == "common-lessons")).then_some(i)
    })
}

/// Where the lessons end, if all of them stand in a code block. Says what is left out around it.
fn unwrapped(all: &[Line<'_>], start: usize, problems: &mut Problems) -> usize {
    let open = all[..start].iter().rposition(|l| !l.is_blank()).and_then(|i| Some((i, all[i].fence()?)));
    let before = all[..open.map_or(start, |(i, _)| i)].iter().find(|l| !l.is_blank());
    if let Some(line) = before {
        problems.remark(line.n, "what stands before the lessons is left out.");
    }
    let Some((_, fence)) = open else { return all.len() };
    let Some(close) = all.iter().rposition(|l| l.closes(fence)).filter(|i| *i > start) else { return all.len() };
    let after = &all[close + 1..];
    if after.iter().any(|l| l.text.trim_start().starts_with("##")) {
        return all.len();
    }
    if let Some(line) = after.iter().find(|l| !l.is_blank()) {
        problems.remark(line.n, "what stands after the lessons is left out.");
    }
    close
}

/// `key: value`, if the key is one of ours.
fn key(line: &str) -> Option<(&'static str, String)> {
    let line = line.trim().trim_start_matches(['*', '-', ' ']);
    let (key, value) = line.split_once([':', '\u{FF1A}'])?;
    let key: String = key.trim_matches(['*', ' ', '"']).to_lowercase().replace(['_', ' '], "-");
    let key = KEYS.into_iter().find(|k| *k == key)?;
    let value = value.trim().trim_start_matches("**").trim();
    let quoted = value.len() >= 2 && ["\"", "'"].iter().any(|q| value.starts_with(q) && value.ends_with(q));
    let value = if quoted { &value[1..value.len() - 1] } else { value };
    // Several spaces or a tab in a name are one space.
    Some((key, value.split_whitespace().collect::<Vec<_>>().join(" ")))
}
