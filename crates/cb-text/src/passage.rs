//! What was selected in another program, made into a passage for the capture box: the words in curly quotation marks, and
//! below them where they are from. Nothing here asks Windows for anything.

use cb_types::Passage;

/// The longest passage, in characters. What is longer ends with a sentence and "…".
pub const MOST: usize = 5000;
/// The longest title kept.
const MOST_TITLE: usize = 200;

/// What the other program said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selected {
    pub text: String,
    /// The title of the page, when the program gives it by itself.
    pub title: Option<String>,
    /// The title of its window, which usually names the page or the document, and the program.
    pub window: String,
    /// The address of the page, as the program has it.
    pub address: Option<String>,
}

/// The passage for the box. `None` when nothing worth keeping is selected.
#[must_use]
pub fn passage(s: &Selected) -> Option<Passage> {
    let given = s.title.as_deref().map(|t| clean_title(t, false)).filter(|t| !is_no_title(t));
    let work = given.or_else(|| Some(clean_title(&s.window, true)).filter(|t| !is_no_title(t)));
    let address = s.address.as_deref().and_then(cb_types::links::own_address).map(|a| a.url);
    let printed = [s.address.as_deref(), s.title.as_deref(), Some(s.window.as_str())]
        .into_iter()
        .flatten()
        .any(|t| t.to_lowercase().contains(".pdf") || t.contains("Acrobat"));
    let words = words(&s.text, printed)?;
    let parts: Vec<&str> = work.as_deref().into_iter().chain(address.as_deref()).collect();
    let source = (!parts.is_empty()).then(|| format!("\u{2014} {}", parts.join(", ")));
    Some(Passage { quote: format!("\u{201C}{words}\u{201D}"), source, work, address })
}

/// The selected words as they go between quotation marks: in paragraphs, not too long, and without marks that would end
/// the quotation early. `printed` text breaks its lines wherever the page ends.
fn words(text: &str, printed: bool) -> Option<String> {
    let text = paragraphs(&readable(text), printed);
    // A password that is shown as dots, a rule, an icon.
    if text.chars().filter(|c| c.is_alphanumeric()).count() < 3 {
        return None;
    }
    Some(inner_marks(&cut(without_outer_marks(text.trim()))))
}

/// Without what is not text: pictures, soft hyphens, invisible characters, and the marks Word puts at the end of a cell.
fn readable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '\n' | '\r' | '\u{2028}' | '\u{2029}' | '\u{000B}' | '\u{000C}' | '\u{0007}' => out.push('\n'),
            '\u{00AD}' | '\u{FFFC}' | '\u{FEFF}' | '\u{200B}' | '\u{2060}' => {}
            c if c.is_whitespace() => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Lines that belong together on one line, and an empty line between paragraphs. A word divided at the end of a line
/// is one word again.
fn paragraphs(text: &str, printed: bool) -> String {
    let lines: Vec<String> = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
    let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let mut out: Vec<String> = Vec::new();
    let mut before: Option<&str> = None;
    for line in &lines {
        if line.is_empty() {
            before = None;
            continue;
        }
        match (before.filter(|b| goes_on(b, line, printed, longest)), out.last_mut()) {
            (Some(b), Some(last)) => {
                match divided(b, line) {
                    Some(true) => _ = last.pop(),
                    Some(false) => {}
                    None => last.push(' '),
                }
                last.push_str(line);
            }
            _ => out.push(line.clone()),
        }
        before = Some(line);
    }
    out.join("\n\n")
}

/// Whether the sentence that ends the line `before` goes on in `line`.
fn goes_on(before: &str, line: &str, printed: bool, longest: usize) -> bool {
    let end = before.trim_end_matches(['"', '\'', ')', ']', '\u{201D}', '\u{2019}']);
    let ended = end.ends_with(['.', '?', '!', ':', '\u{2026}']);
    let length = before.chars().count();
    if printed {
        // The last line of a paragraph is shorter than the others.
        return !(ended && length * 4 < longest * 3);
    }
    line.starts_with(char::is_lowercase) || (!ended && length >= 40)
}

/// A line that ends in a hyphen: `Some(true)` when the hyphen only divided the word, `Some(false)` when it belongs to it
/// (`self-` and `consciousness`).
fn divided(before: &str, line: &str) -> Option<bool> {
    let word = before.strip_suffix(['-', '\u{2010}'])?;
    if !word.ends_with(char::is_alphabetic) || !line.starts_with(char::is_alphabetic) {
        return None;
    }
    let part = word.rsplit(|c: char| !c.is_alphabetic()).next().unwrap_or_default().to_lowercase();
    let whole = ["self", "non", "quasi", "well", "pseudo", "anti"].contains(&part.as_str());
    Some(line.starts_with(char::is_lowercase) && !whole)
}

/// Text that is all one quotation already gets no second pair of marks.
fn without_outer_marks(text: &str) -> &str {
    for (open, close) in [('\u{201C}', '\u{201D}'), ('"', '"')] {
        if let Some(inner) = text.strip_prefix(open).and_then(|t| t.strip_suffix(close))
            && !inner.contains([open, close])
        {
            return inner.trim();
        }
    }
    text
}

/// Quotation marks within the passage are single ones, as in print.
fn inner_marks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let before = out.chars().next_back();
        out.push(match c {
            '\u{201C}' => '\u{2018}',
            '\u{201D}' => '\u{2019}',
            '"' if before.is_none_or(|p| p.is_whitespace() || matches!(p, '(' | '[' | '\u{2014}' | '\u{2018}')) => '\u{2018}',
            '"' => '\u{2019}',
            c => c,
        });
    }
    out
}

/// At most [`MOST`] characters, up to the end of a sentence if one ends in the second half.
fn cut(text: &str) -> String {
    let Some((most, _)) = text.char_indices().nth(MOST) else { return text.to_owned() };
    let text = &text[..most];
    let mut stop = None;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(c, '.' | '?' | '!') && chars.peek().is_some_and(|(_, next)| next.is_whitespace() || matches!(next, '\u{201D}' | '"')) {
            stop = Some(i + c.len_utf8());
        }
    }
    let end = stop.filter(|end| *end > text.len() / 2).or_else(|| text.rfind(char::is_whitespace)).unwrap_or(text.len());
    format!("{} \u{2026}", text[..end].trim_end())
}

/// Programs as they name themselves at the end of a window's title.
const PROGRAMS: [&str; 24] = [
    "Microsoft Edge",
    "Google Chrome",
    "Mozilla Firefox",
    "Firefox",
    "Brave",
    "Opera",
    "Vivaldi",
    "Chromium",
    "Word",
    "Microsoft Word",
    "Adobe Acrobat",
    "Acrobat Reader",
    "SumatraPDF",
    "Foxit",
    "PDF-XChange",
    "Okular",
    "Zotero",
    "LibreOffice",
    "Notepad",
    "Outlook",
    "OneNote",
    "Obsidian",
    "Visual Studio Code",
    "E-book viewer",
];
/// What programs say between the title and their name.
const STATES: [&str; 12] = [
    "Personal",
    "Work",
    "Guest",
    "InPrivate",
    "[InPrivate]",
    "Incognito",
    "Compatibility Mode",
    "Read-Only",
    "Protected View",
    "Saved",
    "Private Browsing",
    "AutoRecovered",
];
const ENDINGS: [&str; 9] = [".pdf", ".docx", ".doc", ".rtf", ".odt", ".epub", ".txt", ".html", ".htm"];

/// The title of a page or a document. `window`: from the title of a window, which also names the program.
#[must_use]
pub fn clean_title(title: &str, window: bool) -> String {
    let title: String = title.chars().filter(|c| !matches!(c, '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}')).collect();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut title = title.trim_start_matches('*').trim_start();
    // New messages, not part of the title.
    if let Some((count, rest)) = title.strip_prefix('(').and_then(|t| t.split_once(") "))
        && !count.is_empty()
        && count.chars().all(|c| c.is_ascii_digit() || c == '+')
    {
        title = rest;
    }
    if window {
        if PROGRAMS.contains(&title) {
            return String::new();
        }
        if let Some(rest) = without_last(title, |last| PROGRAMS.iter().any(|p| starts_with(last, p))) {
            title = rest;
            while let Some(rest) = without_last(title, |last| STATES.contains(&last) || starts_with(last, "Profile ")) {
                title = rest;
            }
            title = without_other_pages(title);
        }
    }
    let lower = title.to_ascii_lowercase();
    let mut out = title.to_owned();
    if let Some(ending) = ENDINGS.iter().find(|e| lower.ends_with(**e)) {
        out.truncate(title.len() - ending.len());
        if !out.contains(' ') {
            out = out.replace('_', " ");
        }
    }
    if let Some((most, _)) = out.char_indices().nth(MOST_TITLE) {
        let end = out[..most].rfind(' ').unwrap_or(most);
        out = format!("{}\u{2026}", out[..end].trim_end());
    }
    out.trim().to_owned()
}

/// `title` without the part after its last dash, if that is what `gone` looks for.
fn without_last(title: &str, gone: impl Fn(&str) -> bool) -> Option<&str> {
    let dashes = [" - ", " \u{2014} ", " \u{2013} "];
    let (at, len) = dashes.iter().filter_map(|d| Some((title.rfind(d)?, d.len()))).max()?;
    gone(title[at + len..].trim()).then(|| title[..at].trim_end())
}

fn starts_with(text: &str, start: &str) -> bool {
    text.get(..start.len()).is_some_and(|t| t.eq_ignore_ascii_case(start))
}

/// Edge counts the other tabs: "Personal Identity and 3 more pages".
fn without_other_pages(title: &str) -> &str {
    let Some((rest, count)) = title.rsplit_once(" and ") else { return title };
    let more = count.strip_suffix(" more pages").or_else(|| count.strip_suffix(" more page"));
    if more.is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) { rest } else { title }
}

/// A title that says nothing: a new document, an empty tab, or an address in place of one.
fn is_no_title(title: &str) -> bool {
    let lower = title.to_lowercase();
    let new = lower.strip_prefix("document").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
    new || title.contains("://") || ["", "untitled", "new tab", "about:blank", "unnamed"].contains(&lower.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(window: &str, address: Option<&str>, text: &str) -> Passage {
        let s = Selected { text: text.into(), title: None, window: window.into(), address: address.map(str::to_owned) };
        passage(&s).expect("a passage")
    }

    #[test]
    fn a_passage_is_a_quotation_with_its_page_below_it() {
        let p = from(
            "Personal Identity (Stanford Encyclopedia of Philosophy) and 3 more pages - Personal - Microsoft\u{200B} Edge",
            Some("https://plato.stanford.edu/entries/identity-personal/?utm_source=x"),
            "What does it take for a person to persist? Some say \"nothing\".\r\n",
        );
        assert_eq!(
            p.text(),
            "\u{201C}What does it take for a person to persist? Some say \u{2018}nothing\u{2019}.\u{201D}\n\u{2014} Personal \
             Identity (Stanford Encyclopedia of Philosophy), https://plato.stanford.edu/entries/identity-personal/"
        );
        let q = crate::quotation::read(&p.text()).expect("recognized");
        assert!(q.whole);
        assert_eq!((q.work, q.address), (p.work, p.address));
        // A file on this PC has no address worth keeping.
        let window = "Parfit_1971_Personal_Identity.pdf - Adobe Acrobat Reader (64-bit)";
        let p = from(window, Some("file:///C:/x.pdf"), "We are not what we believe.");
        assert_eq!(p.source.as_deref(), Some("\u{2014} Parfit 1971 Personal Identity"));
        assert_eq!(from("Document1 - Word", None, "Half a thought").source, None);
    }

    #[test]
    fn titles_lose_the_program_and_nothing_else() {
        for (window, title) in [
            ("(2) What is time? - Google Chrome", "What is time?"),
            ("Time \u{2014} Mozilla Firefox Private Browsing", "Time"),
            ("On time.docx - Compatibility Mode - Word", "On time"),
            ("Identity - Persons - Microsoft Edge", "Identity - Persons"),
            ("Cities - Life and Work", "Cities - Life and Work"),
            ("Microsoft Edge", ""),
        ] {
            assert_eq!(clean_title(window, true), title, "{window}");
        }
        assert_eq!(clean_title("Learning to write - Word", false), "Learning to write - Word", "the title of a page");
    }

    #[test]
    fn lines_of_a_printed_page_are_joined_and_paragraphs_stay() {
        let printed = "The question what makes a person the same per-\nson over time is not the question of self-\n\
                       consciousness. It is one that\nParfit asks.\nAnd a second paragraph begins here and goes on\nfor a while.";
        assert_eq!(
            paragraphs(printed, true),
            "The question what makes a person the same person over time is not the question of self-consciousness. It is \
             one that Parfit asks.\n\nAnd a second paragraph begins here and goes on for a while."
        );
        let page = "Introduction\nThere are many views.\nThis is one.";
        assert_eq!(paragraphs(page, false), "Introduction\n\nThere are many views.\n\nThis is one.");
    }

    #[test]
    fn a_long_passage_ends_with_a_sentence_and_dots_are_no_passage() {
        let p = from("Book - SumatraPDF", None, &"This is one sentence of some length. ".repeat(400));
        assert!(p.quote.chars().count() <= MOST + 4);
        assert!(p.quote.ends_with("length. \u{2026}\u{201D}"));
        for nothing in ["", "  \n", "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}", "\u{FFFC}"] {
            assert_eq!(passage(&Selected { text: nothing.into(), ..Selected::default() }), None);
        }
    }
}
