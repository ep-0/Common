//! Notes that are someone else's words with their source, recognized by rules alone, before any model has seen them.
//!
//! The forms: `"..." — Seneca, Letters 13`, the same with the source on the next line, `"..." (Seneca, Letters)`, and
//! words without quotation marks when the last line is a dash and a source (`— Seneca, *Letters*, 13`) or the line ends
//! with a dash and a source that names the place or sets the work in italics. A passage from a web page names the page
//! and its address: `"..." — Personal Identity, https://...`. Anything less clear is the person's own note: a remark
//! that ends in a reference (`... (Parfit, Reasons and Persons)`) is not a quotation.

use std::ops::Range;

use cb_types::StatedSource;

use crate::capture::{ChipKind, find_tags, parse_capture, quote_regions, read_source, trim_range, word_count};

/// A quotation and where it is from. Nothing in the text is changed; the parts are only pointed at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quotation {
    /// The quoted words in the text, without their quotation marks.
    pub words: Range<usize>,
    /// The note is the quotation and its source, with nothing before or after but tags: not a remark with one in it.
    pub whole: bool,
    pub author: Option<String>,
    pub work: Option<String>,
    /// Page, chapter, letter number...
    pub place: Option<String>,
    /// The address of the web page it is from; `work` is then the title of the page.
    pub address: Option<String>,
}

impl Quotation {
    /// `Seneca, Letters, 13`.
    #[must_use]
    pub fn source(&self) -> Option<String> {
        self.source_with(str::to_owned)
    }

    /// The place in the work, or the address of the web page: what stands last in a source.
    #[must_use]
    pub fn place_or_address(&self) -> Option<String> {
        self.place.clone().or_else(|| self.address.clone())
    }

    /// The source in Markdown, the work in italics: `Seneca, *Letters*, 13`.
    #[must_use]
    pub fn source_markdown(&self) -> Option<String> {
        self.source_with(|work| format!("*{work}*"))
    }

    fn source_with(&self, work: impl Fn(&str) -> String) -> Option<String> {
        let parts = [self.author.clone(), self.work.as_deref().map(work), self.place.clone(), self.address.clone()];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// Dashes that introduce a source. A lone hyphen at the start of a line is a list item.
const DASHES: [&str; 4] = ["\u{2014}", "\u{2013}", "\u{2015}", "--"];
/// Fewer words than this with nothing but a name in brackets after them are a term, not a quotation.
const MIN_WORDS: usize = 4;

/// The quotation `text` is, if it names who said it.
#[must_use]
pub fn read(text: &str) -> Option<Quotation> {
    // First: the title of a page can look like a name.
    if let Some(q) = from_page(text) {
        return Some(q);
    }
    let parsed = parse_capture(text);
    if let (Some(words), Some(author)) = (parsed.quote_span.clone(), parsed.author) {
        let before = text[..words.start].trim_end_matches(is_mark).trim();
        let source_end = parsed
            .chips
            .iter()
            .filter(|c| matches!(c.kind, ChipKind::Author | ChipKind::Work | ChipKind::Locator))
            .map(|c| c.span.end)
            .max();
        let whole = (before.is_empty() || before == ">") && source_end.is_some_and(|end| only_tags(&text[end..]));
        return Some(quotation(words, whole, author, parsed.work, parsed.locator));
    }
    // What was typed below or after the source, tags usually, is not part of it.
    let end = find_tags(text).first().map_or(text.len(), |(span, _)| span.start);
    if !only_tags(&text[end..]) {
        return None;
    }
    let all = trim_range(text, 0..end);
    in_brackets(text, &all).or_else(|| on_last_line(text, &all)).or_else(|| at_line_end(text, &all))
}

/// Words in quotation marks, then a dash, the title of a page and its address, on the same line or the next. What comes
/// after that line is the person's own.
fn from_page(text: &str) -> Option<Quotation> {
    let start = text.len() - text.trim_start().len();
    let open = text[start..].chars().next().filter(|c| matches!(c, '"' | '\u{201C}' | '\u{201E}' | '\u{00AB}'))?;
    let start = start + open.len_utf8();
    let mut dashes: Vec<(usize, usize)> = DASHES.iter().flat_map(|d| text.match_indices(d).map(|(i, d)| (i, d.len()))).collect();
    dashes.sort_unstable();
    dashes.into_iter().find_map(|(at, len)| {
        let quoted = text.get(start..at)?.trim_end();
        let close = quoted.chars().next_back().filter(|c| matches!(c, '"' | '\u{201D}' | '\u{201C}' | '\u{00BB}'))?;
        let words = trim_range(text, start..start + quoted.len() - close.len_utf8());
        let from = at + len;
        let end = text[from..].find('\n').map_or(text.len(), |i| from + i);
        let tags = find_tags(&text[from..end]).first().map_or(end, |(span, _)| from + span.start);
        let (title, address) = split_address(&text[from..tags])?;
        Some(Quotation {
            words,
            whole: only_tags(&text[end..]),
            author: None,
            work: Some(title.trim_matches(['*', '_']).to_owned()).filter(|t| !t.is_empty()),
            place: None,
            address: Some(address.to_owned()),
        })
    })
}

/// The words of a quotation in marks that is set apart: it begins a line, and nothing but its source comes after it
/// there. It names no source that [`read`] knows, or the note has the person's own words around it, which are no part of
/// it. A name or a term that stands like that counts only if there is nothing longer.
#[must_use]
pub fn marked(text: &str) -> Option<Range<usize>> {
    let set_apart = |r: &Range<usize>| {
        let before = text[..r.start].rsplit('\n').next().unwrap_or_default();
        let after = text[r.end..].split('\n').next().unwrap_or_default().trim_start();
        before.trim_matches(|c: char| c == '>' || c.is_whitespace()).is_empty()
            && (only_tags(after) || after.starts_with(['(', '-']) || DASHES.iter().any(|d| after.starts_with(d)))
    };
    let words = |r: Range<usize>| trim_range(text, r.start + first_len(text, &r)..r.end - last_len(text, &r));
    let all: Vec<_> = quote_regions(text).into_iter().filter(set_apart).map(words).filter(|w| !w.is_empty()).collect();
    all.iter().find(|w| word_count(&text[(*w).clone()]) >= MIN_WORDS).or(all.first()).cloned()
}

/// `Personal Identity, https://...` as the title of a page, which can be empty, and its address.
#[must_use]
pub fn split_address(source: &str) -> Option<(&str, &str)> {
    let source = source.trim();
    let address = source.split_whitespace().next_back()?;
    let lower = address.to_ascii_lowercase();
    let host = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))?;
    let title = source[..source.len() - address.len()].trim_end().trim_end_matches(',').trim_end();
    host.starts_with(char::is_alphanumeric).then_some((title, address))
}

/// The parts of a source as a person writes it, `Author, Work, place` or `Author (Work, place)`. Commas within a title in
/// italics (`*Identity, Persons and Time*`) do not divide it.
#[must_use]
pub fn split_source(line: &str) -> Vec<String> {
    let flat = match (line.find(" ("), line.ends_with(')')) {
        (Some(i), true) => format!("{}, {}", &line[..i], &line[i + 2..line.len() - 1]),
        _ => line.to_owned(),
    };
    // A star that is never closed is no italics.
    let italics = flat.matches('*').count() % 2 == 0;
    let mut parts = vec![String::new()];
    let mut inside = false;
    for c in flat.chars() {
        match (c, parts.last_mut()) {
            ('*', _) if italics => inside = !inside,
            (',', _) if !inside => parts.push(String::new()),
            (c, Some(part)) => part.push(c),
            (_, None) => {}
        }
    }
    parts.iter().map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect()
}

/// The year of the work, which stands last in the words of a source, `Derek Parfit, Reasons and Persons, 1984`, when
/// the note was begun from a reading. The `parts` have no room for it: a number there is a place, such as page 1780.
#[must_use]
pub fn year_beside(parts: &StatedSource, words: Option<&str>) -> Option<String> {
    let words = words.filter(|w| parts.in_words().as_deref() != Some(*w))?;
    let mut said = split_source(words);
    let year = said.pop().filter(|y| is_year(y))?;
    // Who and what come first, and what is left may itself be called "1984".
    let beside = if parts.work.is_some() { !said.is_empty() && parts.work.as_ref() != Some(&year) } else { said.len() > 1 };
    beside.then_some(year)
}

/// The words for the parts `new`, which take the place of `old` and its `words`. The year goes along while it is the
/// same work.
#[must_use]
pub fn source_in_words(new: &StatedSource, old: &StatedSource, words: Option<&str>) -> Option<String> {
    let said = new.in_words()?;
    let year = year_beside(old, words).filter(|_| match &old.work {
        Some(work) => new.work.as_ref() == Some(work),
        None => words.is_some_and(|w| split_source(w).get(1) == new.work.as_ref()),
    });
    Some(year.map_or(said.clone(), |y| format!("{said}, {y}")))
}

/// `"..." (Seneca, Letters 13)`.
fn in_brackets(text: &str, all: &Range<usize>) -> Option<Quotation> {
    let quote = quote_regions(text).into_iter().find(|r| r.start == all.start)?;
    let rest = trim_range(text, quote.end..all.end);
    let rest = rest.start..rest.start + text[rest].trim_end_matches('.').len();
    let inner = text[rest.clone()].strip_prefix('(')?.strip_suffix(')')?;
    let source = trim_range(text, rest.start + 1..rest.start + 1 + inner.len());
    let (author, work, place) = read_dated(text, source.clone()).or_else(|| read_source(text, source, false))?;
    let words = quote.start + first_len(text, &quote)..quote.end - last_len(text, &quote);
    (work.is_some() || place.is_some() || word_count(&text[words.clone()]) >= MIN_WORDS)
        .then(|| quotation(trim_range(text, words), true, owned(text, author), work.map(|r| owned(text, r)), place.map(|r| owned(text, r))))
}

/// `Parfit 1984, p. 12`: the name and the place.
fn read_dated(text: &str, source: Range<usize>) -> Option<(Range<usize>, Option<Range<usize>>, Option<Range<usize>>)> {
    let dated = &text[source.clone()];
    let (dated, place) = dated.split_once(',').unwrap_or((dated, ""));
    let (name, year) = dated.rsplit_once(' ')?;
    if !is_year(year.trim_end_matches(['a', 'b', 'c'])) {
        return None;
    }
    let (author, ..) = read_source(text, trim_range(text, source.start..source.start + name.len()), false)?;
    let place = trim_range(text, source.end - place.len()..source.end);
    Some((author, None, Some(place).filter(|p| !p.is_empty())))
}

/// Words, and a last line that is a dash and a source.
fn on_last_line(text: &str, all: &Range<usize>) -> Option<Quotation> {
    let line = all.start + text[all.clone()].rfind('\n')? + 1;
    let dashed = |l: &str| DASHES.iter().find(|d| l.trim_start().starts_with(**d)).copied();
    let dash = dashed(&text[line..all.end])?;
    let words = trim_range(text, all.start..line);
    let before = &text[words.clone()];
    // The end of a list, not of a quotation.
    if before.lines().any(|l| dashed(l).is_some()) || before.ends_with(':') || word_count(before) < MIN_WORDS {
        return None;
    }
    let from = line + text[line..].find(dash)? + dash.len();
    let (author, work, place) = read_source(text, trim_range(text, from..all.end), false)?;
    Some(unmarked(text, words, author, work, place))
}

/// Words, a dash and a source on one line, without quotation marks: only when the source could not be anything else.
fn at_line_end(text: &str, all: &Range<usize>) -> Option<Quotation> {
    let dash = DASHES.iter().filter_map(|d| text[all.clone()].rfind(&format!(" {d} ")).map(|i| (all.start + i, d.len()))).max()?;
    let words = trim_range(text, all.start..dash.0);
    let source = trim_range(text, dash.0 + 1 + dash.1..all.end);
    let in_italics = text[source.clone()].contains(['*', '_']);
    let (author, work, place) = read_source(text, source, false)?;
    (word_count(&text[words.clone()]) >= MIN_WORDS && work.is_some() && (place.is_some() || in_italics))
        .then(|| unmarked(text, words, author, work, place))
}

fn unmarked(text: &str, words: Range<usize>, author: Range<usize>, work: Option<Range<usize>>, place: Option<Range<usize>>) -> Quotation {
    let words = match text[words.clone()].strip_prefix('>') {
        Some(_) => trim_range(text, words.start + 1..words.end),
        None => words,
    };
    quotation(words, true, owned(text, author), work.map(|r| owned(text, r)), place.map(|r| owned(text, r)))
}

/// Whether nothing is left of `rest` but tags and punctuation.
fn only_tags(rest: &str) -> bool {
    rest.split_whitespace().all(|w| w.starts_with('#') || !w.contains(char::is_alphanumeric))
}

fn owned(text: &str, r: Range<usize>) -> String {
    text[r].to_owned()
}

fn is_mark(c: char) -> bool {
    matches!(c, '"' | '\u{201C}' | '\u{201E}' | '\u{00AB}' | '\u{2018}') || c.is_whitespace()
}

fn first_len(text: &str, r: &Range<usize>) -> usize {
    text[r.clone()].chars().next().map_or(0, char::len_utf8)
}

fn last_len(text: &str, r: &Range<usize>) -> usize {
    text[r.clone()].chars().next_back().map_or(0, char::len_utf8)
}

/// A year of publication, which is neither part of a name nor a place in a book.
#[must_use]
pub fn is_year(s: &str) -> bool {
    s.len() == 4 && s.parse::<u16>().is_ok_and(|y| (1500..2100).contains(&y))
}

fn quotation(words: Range<usize>, whole: bool, author: String, work: Option<String>, place: Option<String>) -> Quotation {
    let plain = |s: String| s.trim_matches(|c: char| is_mark(c) || matches!(c, '*' | '_' | '\u{201D}' | '\u{2019}')).to_owned();
    let some = |s: Option<String>| s.map(plain).filter(|s| !s.is_empty() && !is_year(s));
    let author = Some(plain(author)).filter(|a| !a.is_empty());
    Quotation { words, whole, author, work: some(work), place: some(place), address: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passage_is_told_from_the_thoughts_around_it() {
        let passage = "\u{201C}A hole is there,\n\nand it is nothing.\u{201D}";
        for note in [
            format!("{passage}\n\nMy own thought."),
            format!("{passage}\n\u{2014} On time\n\nIs it \u{201C}there\u{201D}?"),
            format!("\u{201C}Nothing\u{201D}\nis a word I wonder about.\n\n{passage}\nMine."),
            format!("> {passage} (On time)\n\nMine."),
            format!("{passage} - On time #holes\nMine."),
        ] {
            let words = marked(&note).map(|w| note[w].to_owned());
            assert_eq!(words.as_deref(), Some("A hole is there,\n\nand it is nothing."), "{note}");
        }
        for note in ["A hole is nothing.\n\nMy own thought.", "\u{201C}Nothing\u{201D} is a word.", "He said \u{201C}no\u{201D}"] {
            assert_eq!(marked(note), None, "{note}");
        }
    }

    fn source(text: &str) -> Option<(String, String)> {
        read(text).map(|q| (text[q.words.clone()].to_owned(), q.source().unwrap_or_default()))
    }

    #[test]
    fn quotations_with_their_source() {
        let words = "We suffer more often in imagination than in reality.";
        for (text, from) in [
            (format!("\u{201C}{words}\u{201D} \u{2014} Seneca, Letters"), "Seneca, Letters"),
            (format!("\"{words}\" \u{2014} Seneca, *Letters*, p. 12"), "Seneca, Letters, p. 12"),
            (format!("\"{words}\" (Seneca, Letters 13)"), "Seneca, Letters, 13"),
            (format!("\"{words}\" (Seneca 1917, 13)."), "Seneca, 13"),
            (format!("\"{words}\"\n\u{2014} Seneca #stoicism"), "Seneca"),
            (format!("{words}\n\u{2014} Seneca, Letters"), "Seneca, Letters"),
            (format!("> {words}\n-- Seneca, _Letters_, 13"), "Seneca, Letters, 13"),
            (format!("{words} \u{2014} Seneca, *Letters*"), "Seneca, Letters"),
        ] {
            assert_eq!(source(&text), Some((words.to_owned(), from.to_owned())), "{text}");
            assert!(read(&text).is_some_and(|q| q.whole), "{text}");
        }
        // Their own words around it must not be taken for part of the quotation.
        for text in [
            format!("\"{words}\" \u{2014} Seneca\nI think this holds for grief too."),
            format!("I keep coming back to \"{words}\" \u{2014} Seneca"),
        ] {
            assert!(read(&text).is_none_or(|q| !q.whole), "{text}");
        }
    }

    #[test]
    fn a_passage_from_a_web_page_has_the_page_as_its_source() {
        let page = "https://plato.stanford.edu/entries/identity-personal/";
        let words = "What does it take for a person to persist?";
        for text in [
            format!("\u{201C}{words}\u{201D}\n\u{2014} Personal Identity, {page}"),
            format!("\u{201C}{words}\u{201D} \u{2014} Personal Identity, {page} #identity"),
        ] {
            let q = read(&text).expect("a quotation");
            assert_eq!((&text[q.words.clone()], q.whole), (words, true), "{text}");
            assert_eq!((q.author.as_deref(), q.work.as_deref(), q.address.as_deref()), (None, Some("Personal Identity"), Some(page)));
            assert_eq!(q.source(), Some(format!("Personal Identity, {page}")));
        }
        // A dash in the passage, commas in the title, and a thought of one's own below.
        let text = format!("\u{201C}The self \u{2014} if there is one\u{201D}\n\u{2014} Mind, Body, World, {page}\n\nIs there?");
        let q = read(&text).expect("a quotation");
        assert_eq!((q.work.as_deref(), q.whole), (Some("Mind, Body, World"), false));
        assert_eq!(&text[q.words], "The self \u{2014} if there is one");
        // Their own words with a link are not a quotation.
        assert_eq!(read(&format!("Worth reading this week \u{2014} Personal Identity, {page}")), None);
    }

    #[test]
    fn a_title_in_italics_keeps_its_commas() {
        assert_eq!(split_source("Parfit (Reasons and Persons, 12)"), ["Parfit", "Reasons and Persons", "12"]);
        let shoemaker = ["David Shoemaker", "Identity, Persons and Time", "2007"];
        assert_eq!(split_source("David Shoemaker, *Identity, Persons and Time*, 2007"), shoemaker);
        assert_eq!(split_source("2 * 3, 4"), ["2 * 3", "4"]);
    }

    #[test]
    fn the_year_of_a_reading_stays_with_its_work_and_is_no_place() {
        let parts = |work: &str, place: Option<&str>| StatedSource {
            author: Some("George Orwell".into()),
            work: Some(work.into()),
            place: place.map(str::to_owned),
        };
        let begun = parts("1984", None);
        let words = Some("George Orwell, 1984, 1949");
        assert_eq!(year_beside(&begun, words).as_deref(), Some("1949"));
        assert_eq!(year_beside(&begun, Some("George Orwell, 1984")), None, "that is its title");
        assert_eq!(year_beside(&parts("Essays", Some("1780")), Some("George Orwell, Essays, 1780")), None, "typed as the place");
        assert_eq!(year_beside(&parts("Essays, 1920", None), Some("George Orwell, *Essays, 1920*")), None);

        let placed = parts("1984", Some("1780"));
        let now = source_in_words(&placed, &begun, words);
        assert_eq!(now.as_deref(), Some("George Orwell, 1984, 1780, 1949"));
        assert_eq!(year_beside(&placed, now.as_deref()).as_deref(), Some("1949"));
        assert_eq!(source_in_words(&parts("Essays", None), &placed, now.as_deref()).as_deref(), Some("George Orwell, Essays"));
        // From before the parts were kept.
        let none = StatedSource::default();
        assert_eq!(source_in_words(&placed, &none, words), now);
        assert_eq!(source_in_words(&none, &begun, words), None);
    }

    #[test]
    fn the_persons_own_words_are_not_quotations() {
        for text in [
            "Identity is not what matters in survival (Parfit, Reasons and Persons)",
            "\"Being\" (Heidegger) is hard to translate",
            "\"Dasein\" (Heidegger)",
            "The stoics I like best \u{2014} Seneca, Epictetus",
            "Things to buy today, please:\n\u{2014} Milk",
            "What I would keep:\n\u{2014} Identity\n\u{2014} Memory",
            "I went on thinking about it for days\n\u{2014} and then I stopped",
            "maybe I'm not the same person \u{2014} nearly every cell has been replaced",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
