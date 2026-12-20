//! An essay's title and the name of its file. The title is what the person typed ("What is time?"); the file name is made
//! from it, without what Windows forbids ("What is time.md").

/// The title of an essay nobody has named.
pub const UNTITLED: &str = "Untitled";

/// Longest file name (without its extension) made from a title, in characters.
pub const MAX_STEM_CHARS: usize = 100;

/// Characters Windows does not allow in a file name.
#[must_use]
pub fn is_forbidden_in_names(c: char) -> bool {
    matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()
}

/// Device names Windows reserves (with or without an extension).
#[must_use]
pub fn is_device_name(stem: &str) -> bool {
    let base = stem
        .split('.')
        .next()
        .unwrap_or(stem)
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((base.starts_with("COM") || base.starts_with("LPT"))
        && base.chars().count() == 4
        && base
            .chars()
            .nth(3)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '\u{b9}' | '\u{b2}' | '\u{b3}')))
}

/// The file name, without its extension, that `title` makes: characters Windows forbids are replaced or dropped, runs of
/// whitespace collapsed, trailing dots and spaces trimmed, at most [`MAX_STEM_CHARS`] characters, device names suffixed
/// with `_`, and [`UNTITLED`] when nothing is left.
#[must_use]
pub fn file_stem_for(title: &str) -> String {
    let mut cleaned = String::with_capacity(title.len());
    for c in title.chars() {
        match c {
            ':' | '/' | '\\' | '|' => cleaned.push('-'),
            '"' => cleaned.push('\''),
            c if is_forbidden_in_names(c) => cleaned.push(' '),
            c => cleaned.push(c),
        }
    }
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = collapsed.chars().take(MAX_STEM_CHARS).collect();
    let mut stem = cut.trim_end_matches(['.', ' ']).trim_start().to_owned();
    if stem.is_empty() {
        stem = UNTITLED.to_owned();
    }
    if is_device_name(&stem) {
        stem.push('_');
    }
    stem
}

/// The title to show for a file named `stem`, when `stored` is the title kept for it. Someone who renames the file
/// outside the app has named the essay: unless the file name is what the stored title makes of it (or that with a
/// number, where the name was taken), the file name wins.
#[must_use]
pub fn title_for_file(stem: &str, stored: Option<&str>) -> String {
    match stored.map(str::trim).filter(|t| !t.is_empty()) {
        Some(title) if makes(title, stem) => title.to_owned(),
        _ => stem.to_owned(),
    }
}

/// Longest title made from the first line of an essay, in characters.
const MAX_LINE_CHARS: usize = 60;

/// The title an essay takes from its first line when nobody has named it: the line itself, or its first sentence, or
/// as many words of it as make a title. `None` when there is no word in it.
#[must_use]
pub fn title_from_line(line: &str) -> Option<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let all = words.join(" ");
    let mut title = if all.chars().count() <= MAX_LINE_CHARS {
        all
    } else {
        // "St. Anselm ..." does not end at "St.": a sentence that makes a title has a few words in it.
        let end = words.iter().enumerate().skip(2).find(|(_, w)| w.ends_with(['.', '?', '!'])).map(|(i, _)| i + 1);
        let sentence = words[..end.unwrap_or(words.len())].join(" ");
        if sentence.chars().count() <= MAX_LINE_CHARS { sentence } else { whole_words(&words) }
    };
    title.truncate(title.trim_end_matches(['.', ',', ';', ':', '-', '\u{2013}', '\u{2014}', ' ']).len());
    title.chars().any(char::is_alphanumeric).then_some(title)
}

/// The words that fit in [`MAX_LINE_CHARS`]; the beginning of the first one when even that does not.
fn whole_words(words: &[&str]) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && out.chars().count() + 1 + w.chars().count() > MAX_LINE_CHARS {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(w.chars().take(MAX_LINE_CHARS));
    }
    out
}

/// Whether nobody has named an essay with this title: "Untitled", or "Untitled 2" where that name was taken.
#[must_use]
pub fn is_untitled(title: &str) -> bool {
    title.trim().strip_prefix(UNTITLED).is_some_and(|rest| {
        rest.is_empty() || rest.strip_prefix(' ').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    })
}

/// Whether `title` makes the file name `stem`.
fn makes(title: &str, stem: &str) -> bool {
    let wanted = file_stem_for(title);
    match stem.strip_prefix(wanted.as_str()) {
        Some("") => true,
        // A numbered "Untitled 2" keeps its number: it is all that tells two of them apart.
        Some(rest) if title != UNTITLED => {
            rest.strip_prefix(' ').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_line_makes_a_title() {
        let title = |line: &str| title_from_line(line);
        assert_eq!(title("  On   being ").as_deref(), Some("On being"));
        assert_eq!(title("Haecceity is thisness.").as_deref(), Some("Haecceity is thisness"));
        assert_eq!(title("What is time?").as_deref(), Some("What is time?"));
        let long = "St. Anselm thought of God. Nobody has since been able to say what exactly was wrong with that.";
        assert_eq!(title(long).as_deref(), Some("St. Anselm thought of God"));
        let endless = "The trouble with every account of persistence through time that I have read so far is that it";
        assert_eq!(title(endless).as_deref(), Some("The trouble with every account of persistence through time"));
        assert_eq!(title("***"), None);
        assert_eq!(title(""), None);
    }

    #[test]
    fn untitled_essays_are_told_from_named_ones() {
        assert!(is_untitled("Untitled") && is_untitled("Untitled 12"));
        assert!(!is_untitled("Untitled thoughts") && !is_untitled("Untitled 2b") && !is_untitled("On time"));
    }

    #[test]
    fn file_names_hold_what_windows_allows() {
        for (title, stem) in [
            ("What is time?", "What is time"),
            ("Being: a question", "Being- a question"),
            ("\"Das Nichts nichtet\"", "'Das Nichts nichtet'"),
            ("  Two   spaces  ", "Two spaces"),
            ("And so on...", "And so on"),
            ("???", "Untitled"),
            ("Con", "Con_"),
            ("Über das Sein", "Über das Sein"),
        ] {
            assert_eq!(file_stem_for(title), stem, "{title}");
        }
        assert_eq!(file_stem_for(&"long ".repeat(50)).chars().count(), 99);
    }

    #[test]
    fn the_title_is_kept_until_the_file_is_renamed_outside() {
        assert_eq!(title_for_file("What is time", Some("What is time?")), "What is time?");
        assert_eq!(title_for_file("What is time 2", Some("What is time?")), "What is time?");
        assert_eq!(title_for_file("On time", Some("What is time?")), "On time");
        assert_eq!(title_for_file("What is time now", Some("What is time?")), "What is time now");
        assert_eq!(title_for_file("On time", None), "On time");
        assert_eq!(title_for_file("On time", Some("  ")), "On time");
        assert_eq!(title_for_file("Untitled 2", Some("Untitled")), "Untitled 2");
    }
}
