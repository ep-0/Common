//! What the notes on a chapter begin with: its title, where it is from, and a heading for each thing it is about. The
//! rest is the person's to write.

use cb_types::{Chapter, Course};

use super::tidy::escape;

fn words(text: &str) -> String {
    let mut out = String::new();
    escape(text, &mut out);
    out
}

fn link(title: &str, address: &str) -> String {
    let address = if address.contains(['(', ')', ' ']) { format!("<{address}>") } else { address.to_owned() };
    format!("[{}]({address})", words(title).replace(']', "\\]"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_folder_most_of_them_are_in() {
        let of = |all: &[&'static str]| super::most_of(all).copied();
        assert_eq!(of(&["new", "course", "course"]), Some("course"));
        assert_eq!(of(&["new", "course"]), Some("new"), "a tie goes to the one that was used last");
        assert_eq!(of(&[]), None);
    }
}

/// The one of `all` that is there most often, the first of those where it is a tie: the folder that new notes on a course
/// belong in, among those of the ones there are.
#[must_use]
pub fn most_of<T: PartialEq>(all: &[T]) -> Option<&T> {
    let times = |one: &T| all.iter().filter(|other| *other == one).count();
    let most = all.iter().map(times).max()?;
    all.iter().find(|one| times(one) == most)
}

/// The sheet for the notes on `chapter`. Markdown.
#[must_use]
pub fn sheet(course: &Course, chapter: &Chapter) -> String {
    let name = course.link.as_deref().map_or_else(|| words(&course.title), |address| link(&course.title, address));
    let from = match &chapter.part {
        Some(part) => format!("From {name}, {}", words(part)),
        None => format!("From {name}"),
    };
    let mut parts = vec![format!("# {}", words(&chapter.title)), from];
    let readings: Vec<String> = chapter.documents.iter().map(|d| link(&d.title, &d.address)).collect();
    if !readings.is_empty() {
        parts.push(format!("Reading: {}", readings.join("; ")));
    }
    parts.extend(chapter.note_topics().into_iter().map(|topic| format!("## {}", words(topic))));
    parts.join("\n\n") + "\n"
}
