//! Footnotes that say where something comes from, and the bibliography of the works they name.
//!
//! Notes follow the notes-and-bibliography form of Chicago, or MLA or APA; an in-text style counts as Chicago. What is
//! not known is left out with its punctuation: there is no "n.d.", and no "p." before a place that was given as "13".

use cb_types::{AttributionStatus, CiteStyle, EntryDetail, Resource, ResourceKind};

use super::{
    BibItem, Locator, Name, Rendered, Sentences, author_list, doi, in_text_names, link, names,
    quoted_title, series, short_title, sort_key, sortable_title, venue, year_text,
};
use crate::rich::{self, Rich};

/// Where something comes from: a work and the place in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub work: BibItem,
    pub locator: Option<String>,
}

/// One work in a bibliography.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    /// Its entry, in Markdown.
    pub text: String,
    /// The last name of its first author and its title: an entry that has both is about this work.
    pub known_by: Vec<String>,
}

impl Source {
    /// Where a note says it comes from: what the person said about it, then what stands in its text, then what was found
    /// out. `None` without a work; an author alone is no citation.
    #[must_use]
    pub fn of_entry(d: &EntryDetail) -> Option<Source> {
        let said = d.summary.author.clone().filter(|a| !a.trim().is_empty());
        // In its parts first: a title may have a comma in it ("Space, Time and Deity").
        let parts = d.source.work.as_deref().map(one_line).filter(|w| !w.is_empty()).map(|work| {
            let address = |s: &String| rich::is_web_url(s) && !s.contains(' ');
            match d.source.place.clone().map(|p| p.trim().to_owned()) {
                _ if address(&work) => Stated::Link(String::new(), work),
                Some(page) if address(&page) => Stated::Link(work, page),
                place => Stated::Work(d.source.author.clone(), work, place),
            }
        });
        let stated = parts.or_else(|| d.user_source.as_deref().and_then(|s| stated(s, said.as_deref())));
        let in_text = || {
            let original = d.originals.iter().max_by_key(|o| o.version)?;
            let p = cb_text::capture::parse_capture(&original.text);
            Some((p.author, p.work?, p.locator))
        };
        let analysed = || {
            let q = d.analysis.as_ref()?.quote.as_ref()?;
            Some((q.author.clone(), q.work.clone()?, q.locator.clone()))
        };
        let found = || {
            let a = d.attribution.as_ref().filter(|a| a.status == AttributionStatus::Verified)?;
            Some((a.found_author.clone(), a.work.clone()?, None))
        };
        if let Some(Stated::Link(title, url)) = &stated {
            let authors = said.as_deref().map(authors).unwrap_or_default();
            let work = BibItem { authors, title: title.clone(), url: Some(url.clone()), ..BibItem::default() };
            return Some(Source { work: keyed(work, &d.summary.cite_key), locator: None });
        }
        // The year of the reading the note was begun from. A number typed as the place is a page, whatever it looks like.
        let year = stated
            .as_ref()
            .and_then(|_| cb_text::quotation::year_beside(&d.source, d.user_source.as_deref()))
            .and_then(|y| y.parse().ok());
        let stated = stated.and_then(|s| match s {
            Stated::Work(author, work, locator) => Some((author, work, locator)),
            Stated::Link(..) => None,
        });
        let known = |s: &(Option<String>, String, Option<String>)| !s.1.trim().is_empty();
        let (author, work, locator) =
            stated.filter(known).or_else(|| in_text().filter(known)).or_else(|| analysed().filter(known)).or_else(|| found().filter(known))?;
        let author = author.filter(|a| !a.trim().is_empty()).or(said);
        let authors = author.as_deref().map(authors).unwrap_or_default();
        let item = BibItem { authors, title: one_line(&work), year, ..BibItem::default() };
        let locator = locator.map(|l| one_line(&l)).filter(|l| !l.is_empty());
        Some(Source { work: keyed(item, &d.summary.cite_key), locator })
    }

    /// A reading. A book is found by its title, so the address of a catalogue page is not part of it.
    #[must_use]
    pub fn of_reading(key: &str, r: &Resource) -> Source {
        let book = r.kind == ResourceKind::Book;
        let venue = r.venue.as_deref().map(one_line).filter(|v| !v.is_empty());
        let work = BibItem {
            authors: r.authors.iter().map(|a| one_line(a)).collect(),
            year: r.year,
            title: one_line(&r.title),
            venue: venue.filter(|_| !book),
            url: (!book && !r.url.trim().is_empty()).then(|| r.url.clone()),
            doi: r.doi.clone(),
            ..BibItem::default()
        };
        Source { work: keyed(work, key), locator: None }
    }
}

fn keyed(work: BibItem, key: &str) -> BibItem {
    BibItem { key: key.to_owned(), ..work }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Fuschia Sirois and Timothy Pychyl` are two people.
fn authors(line: &str) -> Vec<String> {
    let line = line.strip_suffix(" et al.").unwrap_or(line);
    line.split(" and ").map(one_line).filter(|a| !a.is_empty()).collect()
}

enum Stated {
    /// Author, work, place.
    Work(Option<String>, String, Option<String>),
    /// The title of a page, if it is given, and its address.
    Link(String, String),
}

/// What a person wrote as the source of a note: `Author, Work, place`, `Author (Work, place)`, a work alone, or a link,
/// with or without the title of the page before it.
fn stated(source: &str, author: Option<&str>) -> Option<Stated> {
    let line = one_line(source);
    let line = line.trim_start_matches(['\u{2014}', '\u{2013}', '-', '~']).trim();
    if rich::is_web_url(line) && !line.contains(' ') {
        return Some(Stated::Link(String::new(), line.to_owned()));
    }
    if let Some((title, address)) = cb_text::quotation::split_address(line) {
        return Some(Stated::Link(title.trim_matches('*').to_owned(), address.to_owned()));
    }
    let parts = cb_text::quotation::split_source(line);
    match parts.as_slice() {
        [] => None,
        [one] if author.is_some_and(|a| a.trim().eq_ignore_ascii_case(one)) => None,
        [work] => Some(Stated::Work(None, work.clone(), None)),
        [who, work, rest @ ..] => {
            // The year of the work comes last and is no place in it.
            let rest = rest.split_last().filter(|(y, _)| cb_text::quotation::is_year(y)).map_or(rest, |(_, r)| r);
            let place = (!rest.is_empty()).then(|| rest.join(", "));
            Some(Stated::Work(Some(who.clone()), work.clone(), place))
        }
    }
}

/// The words of a quotation, without what the note says around them.
#[must_use]
pub fn quote_text(d: &EntryDetail) -> String {
    let Some(original) = d.originals.iter().max_by_key(|o| o.version) else { return String::new() };
    let analysed = d.analysis.as_ref().filter(|a| a.original_version == original.version).and_then(|a| a.quote.as_ref());
    let quote = analysed.map(|q| q.text.trim()).filter(|q| !q.is_empty() && original.text.contains(q));
    let read = || cb_text::quotation::read(&original.text).map(|q| original.text[q.words].trim().to_owned());
    let marked = || cb_text::quotation::marked(&original.text).map(|words| original.text[words].to_owned());
    let quote = quote.map(str::to_owned).or_else(|| read().filter(|q| !q.is_empty())).or_else(marked);
    quote.unwrap_or_else(|| original.text.trim().to_owned())
}

/// The two are one work: its title, up to the subtitle, and its first author are the same. Editions of different years
/// are different works.
#[must_use]
pub fn same_work(a: &BibItem, b: &BibItem) -> bool {
    if let (Some(x), Some(y)) = (doi(a), doi(b)) {
        return x.eq_ignore_ascii_case(&y);
    }
    let title = |i: &BibItem| sortable_title(short_title(i.title.trim())).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (x, y) = (title(a), title(b));
    if x.is_empty() || y.is_empty() {
        return x == y && a.url == b.url;
    }
    let family = |i: &BibItem| names(i).first().map(|n| n.family.to_lowercase());
    let apart = |x: Option<String>, y: Option<String>| x.is_some() && y.is_some() && x != y;
    x == y && !apart(family(a), family(b)) && !apart(year_text(a), year_text(b))
}

fn form(style: CiteStyle) -> Rendered {
    match style {
        CiteStyle::Mla => Rendered::Mla,
        CiteStyle::Apa => Rendered::Apa,
        CiteStyle::Chicago | CiteStyle::AuthorYear | CiteStyle::Pandoc => Rendered::Chicago,
    }
}

/// The text of a footnote that cites `s`, in Markdown: in full, or `short` when the work was cited before.
#[must_use]
pub fn note(s: &Source, style: CiteStyle, short: bool) -> String {
    let item = &s.work;
    let text = match form(style) {
        _ if item.title.trim().is_empty() => untitled(item, false),
        Rendered::Apa if short => apa_short(s),
        Rendered::Apa => apa(item, s.locator.as_deref()),
        Rendered::Mla => mla_note(s, short),
        Rendered::Chicago | Rendered::AuthorYear => chicago_note(s, short),
    };
    rich::guard_block_start(text.to_markdown())
}

/// The bibliography of `items`, sorted, with every work once, from the item that knows most about it.
#[must_use]
pub fn works(items: &[BibItem], style: CiteStyle) -> Vec<Work> {
    let known = |i: &BibItem| [i.year.is_some(), venue(i).is_some(), doi(i).is_some(), !i.authors.is_empty()].iter().filter(|k| **k).count();
    let mut once: Vec<&BibItem> = Vec::new();
    for item in items {
        match once.iter_mut().find(|o| same_work(o, item)) {
            Some(o) if known(item) > known(o) => *o = item,
            Some(_) => {}
            None => once.push(item),
        }
    }
    once.sort_by_cached_key(|i| sort_key(i));
    let text = |item: &BibItem| match form(style) {
        _ if item.title.trim().is_empty() => untitled(item, true),
        Rendered::Apa => apa(item, None),
        Rendered::Mla => super::mla_entry(item),
        Rendered::Chicago | Rendered::AuthorYear => chicago_work(item),
    };
    once.into_iter()
        .map(|item| Work {
            text: rich::guard_block_start(text(item).to_markdown()),
            known_by: names(item)
                .first()
                .map(|n| n.family.clone())
                .into_iter()
                .chain([short_title(item.title.trim()).to_owned()])
                .filter(|w| !w.is_empty())
                .collect(),
        })
        .collect()
}

/// Only a link is known, and perhaps who wrote it.
fn untitled(item: &BibItem, sorted: bool) -> Rich {
    let names = names(item);
    let mut s = Sentences::default();
    if sorted {
        s.text(&author_list(&names, Rendered::Chicago));
        if let Some(url) = link(item) {
            s.link(&url, true);
        }
        return s.out;
    }
    let mut line = Line::default();
    line.text("", &in_full(&names));
    if let Some(url) = link(item) {
        line.link(&url);
    }
    line.end()
}

/// "Mary Warnock and Anthony Kenny"; more than three names are the first "et al."
fn in_full(names: &[Name]) -> String {
    let all: Vec<String> = names.iter().map(Name::natural).collect();
    if all.len() > 3 { format!("{} et al.", all[0]) } else { series(&all, "and", true) }
}

/// What a short note calls the work: its title without the subtitle and the article at the front.
fn brief(item: &BibItem) -> &str {
    let t = short_title(item.title.trim());
    let rest = ["The ", "A ", "An "].iter().find_map(|a| t.strip_prefix(a)).filter(|r| r.contains(' '));
    rest.unwrap_or(t)
}

/// The place in the work as it was given. Only what was called a page gets `page` before it.
fn place(locator: Option<&str>, page: (&str, &str)) -> Option<Rich> {
    let given = locator?.trim();
    let mut out = Rich::new();
    match Locator::parse(given)? {
        Locator::Pages { text, plural } => {
            let called = !given.starts_with(|c: char| c.is_ascii_digit());
            let before = if plural { page.1 } else { page.0 };
            out.text(if called { before } else { "" }).text(&text);
        }
        Locator::Other(t) => {
            out.text(&t);
        }
    }
    Some(out)
}

/// The pieces of a note with commas between them. A comma or period goes inside a closing quotation mark.
#[derive(Default)]
struct Line {
    out: Rich,
    quoted: bool,
}

impl Line {
    fn add(&mut self, sep: &str, piece: &Rich) {
        if piece.is_empty() {
            return;
        }
        let mut sep = sep;
        if std::mem::take(&mut self.quoted) {
            if let Some(rest) = sep.strip_prefix(',') {
                self.out.text(",");
                sep = rest;
            }
            self.out.text("\u{201D}");
        }
        if !self.out.is_empty() {
            self.out.text(sep);
        }
        self.out.append(piece);
    }

    fn text(&mut self, sep: &str, s: &str) {
        let mut r = Rich::new();
        r.text(s);
        self.add(sep, &r);
    }

    fn italic(&mut self, sep: &str, s: &str) {
        let mut r = Rich::new();
        r.italic(s);
        self.add(sep, &r);
    }

    fn link(&mut self, url: &str) {
        let mut r = Rich::new();
        r.link(url, url);
        self.add(", ", &r);
    }

    /// A title: in quotation marks when it is part of something else, else in italics.
    fn title(&mut self, item: &BibItem, title: &str) {
        if venue(item).is_some() {
            self.text(", ", &format!("\u{201C}{title}"));
            self.quoted = true;
        } else {
            self.italic(", ", title);
        }
    }

    fn end(mut self) -> Rich {
        self.out.terminate();
        if self.quoted {
            self.out.text("\u{201D}");
        }
        self.out
    }
}

/// A classical reference, as Stephanus's and Bekker's numbers are ("514a", "1028a10\u{2013}15"): it follows the title
/// without a comma.
fn classical(locator: Option<&str>) -> bool {
    let given = locator.unwrap_or_default().trim();
    let digits = given.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &given[digits..];
    digits > 0
        && rest.starts_with(['a', 'b', 'c', 'd', 'e'])
        && rest.chars().all(|c| c.is_ascii_digit() || matches!(c, 'a'..='e' | '\u{2013}' | '-'))
}

fn chicago_note(s: &Source, short: bool) -> Rich {
    let item = &s.work;
    let names = names(item);
    let mut line = Line::default();
    let place = place(s.locator.as_deref(), ("", ""));
    let classical = classical(s.locator.as_deref()) && venue(item).is_none();
    if short {
        line.text("", &in_text_names(&names, Rendered::Chicago));
        line.title(item, brief(item));
        line.add(if classical { " " } else { ", " }, &place.unwrap_or_default());
        return line.end();
    }
    line.text("", &in_full(&names));
    line.title(item, item.title.trim());
    line.italic(", ", venue(item).unwrap_or_default());
    let year = year_text(item);
    if let Some(y) = &year {
        line.text(" ", &format!("({y})"));
    }
    let after = match () {
        _ if year.is_some() && venue(item).is_some() => ": ",
        _ if classical && year.is_none() => " ",
        _ => ", ",
    };
    line.add(after, &place.unwrap_or_default());
    if let Some(url) = link(item) {
        line.link(&url);
    }
    line.end()
}

fn mla_note(s: &Source, short: bool) -> Rich {
    let item = &s.work;
    let names = names(item);
    let mut line = Line::default();
    if short {
        line.text("", &in_text_names(&names, Rendered::Mla));
        line.title(item, brief(item));
        let pages = matches!(s.locator.as_deref().and_then(Locator::parse), Some(Locator::Pages { .. }));
        line.add(if pages { " " } else { ", " }, &place(s.locator.as_deref(), ("", "")).unwrap_or_default());
        return line.end();
    }
    let who = if names.len() > 2 { format!("{} et al.", names[0].natural()) } else { in_full(&names) };
    line.text("", &who);
    line.title(item, item.title.trim());
    line.italic(", ", venue(item).unwrap_or_default());
    line.text(", ", &year_text(item).unwrap_or_default());
    line.add(", ", &place(s.locator.as_deref(), ("p. ", "pp. ")).unwrap_or_default());
    if let Some(url) = link(item) {
        line.link(&url);
    }
    line.end()
}

/// The entry of an APA reference list, with the place in the work after its last part.
fn apa(item: &BibItem, locator: Option<&str>) -> Rich {
    let names = names(item);
    let year = year_text(item).map(|y| format!("({y})")).unwrap_or_default();
    let place = place(locator, ("p. ", "pp. "));
    let with_place = |mut piece: Rich| {
        if let Some(p) = &place {
            piece.text(", ").append(p);
        }
        piece
    };
    let mut title = Rich::new();
    if venue(item).is_some() {
        title.text(item.title.trim());
    } else {
        title.italic(item.title.trim());
        title = with_place(title);
    }
    let mut s = Sentences::default();
    if names.is_empty() {
        s.push(title, true);
        s.text(&year);
    } else {
        s.text(&author_list(&names, Rendered::Apa));
        s.text(&year);
        s.push(title, true);
    }
    if let Some(v) = venue(item) {
        let mut r = Rich::new();
        r.italic(v);
        s.push(with_place(r), true);
    }
    if let Some(url) = link(item) {
        s.link(&url, false);
    }
    s.out
}

fn apa_short(s: &Source) -> Rich {
    let item = &s.work;
    let names = names(item);
    let mut line = Line::default();
    line.text("", &in_text_names(&names, Rendered::Apa));
    let year = year_text(item);
    if names.is_empty() || year.is_none() {
        line.title(item, brief(item));
    }
    if let Some(y) = year {
        line.text(" ", &format!("({y})"));
    }
    line.add(", ", &place(s.locator.as_deref(), ("p. ", "pp. ")).unwrap_or_default());
    line.end()
}

/// "Warnock, Mary. *Existentialism*. 1970." The year of an article is in parentheses after what it is in.
fn chicago_work(item: &BibItem) -> Rich {
    let mut s = Sentences::default();
    s.text(&author_list(&names(item), Rendered::Chicago));
    let year = year_text(item);
    match venue(item) {
        Some(v) => {
            s.push(quoted_title(item.title.trim(), "\u{201C}", "\u{201D}", true), true);
            let mut r = Rich::new();
            r.italic(v);
            if let Some(y) = &year {
                r.text(&format!(" ({y})"));
            }
            s.push(r, true);
        }
        None => {
            s.italic(item.title.trim());
            s.text(&year.unwrap_or_default());
        }
    }
    if let Some(url) = link(item) {
        s.link(&url, true);
    }
    s.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Source {
        Source {
            work: BibItem { authors: vec!["Mary Warnock".into()], title: "Existentialism".into(), ..BibItem::default() },
            locator: Some("p. 45".into()),
        }
    }

    fn article() -> Source {
        let work = BibItem {
            authors: vec!["Fuschia Sirois".into(), "Timothy Pychyl".into()],
            year: Some(2013),
            title: "The Priority of Mood: Consequences for Future Self".into(),
            venue: Some("Compass".into()),
            doi: Some("10.1111/spc3.12011".into()),
            ..BibItem::default()
        };
        Source { work, locator: Some("115-27".into()) }
    }

    #[test]
    fn classical_numbers_follow_the_title() {
        let plato = BibItem { authors: vec!["Plato".into()], title: "Republic".into(), ..BibItem::default() };
        let at = |place: &str| Source { work: plato.clone(), locator: Some(place.into()) };
        assert_eq!(note(&at("514a\u{2013}b"), CiteStyle::Chicago, false), "Plato, *Republic* 514a\u{2013}b.");
        assert_eq!(note(&at("1028a10"), CiteStyle::Chicago, true), "Plato, *Republic* 1028a10.");
        assert_eq!(note(&at("p. 214"), CiteStyle::Chicago, false), "Plato, *Republic*, 214.");
        assert_eq!(note(&at("Letter 13"), CiteStyle::Chicago, false), "Plato, *Republic*, Letter 13.");
    }

    #[test]
    fn a_work_is_cited_in_full_and_then_short() {
        let dated = Source { work: BibItem { year: Some(1970), ..book().work }, ..book() };
        let bare = Source { locator: None, ..book() };
        let letters = Source {
            work: BibItem { authors: vec!["Seneca".into()], title: "Moral Letters".into(), ..BibItem::default() },
            locator: Some("Letter 13".into()),
        };
        let nobody = Source { work: BibItem { title: "Beowulf".into(), ..BibItem::default() }, locator: Some("12".into()) };
        let link = "<https://doi.org/10.1111/spc3.12011>";
        let long = "\u{201C}The Priority of Mood: Consequences for Future Self";
        use CiteStyle::{Apa, Chicago, Mla};
        for (source, style, full, short) in [
            (&dated, Chicago, "Mary Warnock, *Existentialism* (1970), 45.".to_owned(), "Warnock, *Existentialism*, 45."),
            (&book(), Chicago, "Mary Warnock, *Existentialism*, 45.".into(), "Warnock, *Existentialism*, 45."),
            (&bare, Chicago, "Mary Warnock, *Existentialism*.".into(), "Warnock, *Existentialism*."),
            (&letters, Chicago, "Seneca, *Moral Letters*, Letter 13.".into(), "Seneca, *Moral Letters*, Letter 13."),
            (&nobody, Chicago, "*Beowulf*, 12.".into(), "*Beowulf*, 12."),
            (
                &article(),
                Chicago,
                format!("Fuschia Sirois and Timothy Pychyl, {long},\u{201D} *Compass* (2013): 115\u{2013}27, {link}."),
                "Sirois and Pychyl, \u{201C}Priority of Mood,\u{201D} 115\u{2013}27.",
            ),
            (&dated, Mla, "Mary Warnock, *Existentialism*, 1970, p. 45.".into(), "Warnock, *Existentialism* 45."),
            (&letters, Mla, "Seneca, *Moral Letters*, Letter 13.".into(), "Seneca, *Moral Letters*, Letter 13."),
            (
                &article(),
                Mla,
                format!("Fuschia Sirois and Timothy Pychyl, {long},\u{201D} *Compass*, 2013, 115\u{2013}27, {link}."),
                "Sirois and Pychyl, \u{201C}Priority of Mood\u{201D} 115\u{2013}27.",
            ),
            (&dated, Apa, "Warnock, M. (1970). *Existentialism*, p. 45.".into(), "Warnock (1970), p. 45."),
            (&book(), Apa, "Warnock, M. *Existentialism*, p. 45.".into(), "Warnock, *Existentialism*, p. 45."),
        ] {
            assert_eq!(note(source, style, false), full, "{style:?}");
            assert_eq!(note(source, style, true), short, "{style:?}");
        }
        let site = Source { work: BibItem { url: Some("https://example.org/x".into()), ..BibItem::default() }, locator: None };
        assert_eq!(note(&site, Chicago, false), "<https://example.org/x>.");
    }

    #[test]
    fn every_work_is_in_the_bibliography_once() {
        let known = BibItem { key: "warnock-existentialism".into(), year: Some(1970), ..book().work };
        let other = BibItem { title: "Memory".into(), ..book().work };
        let items = [article().work, book().work, known, other];
        let texts: Vec<String> = works(&items, CiteStyle::Chicago).into_iter().map(|w| w.text).collect();
        assert_eq!(
            texts,
            [
                "Sirois, Fuschia, and Timothy Pychyl. \u{201C}The Priority of Mood: Consequences for Future Self.\u{201D} *Compass* (2013). <https://doi.org/10.1111/spc3.12011>.",
                "Warnock, Mary. *Existentialism*. 1970.",
                "Warnock, Mary. *Memory*.",
            ]
        );
        assert_eq!(works(&items, CiteStyle::Mla)[1].text, "Warnock, Mary. *Existentialism*. 1970.");
        assert_eq!(works(&items, CiteStyle::Apa)[1].text, "Warnock, M. (1970). *Existentialism*.");
        assert_eq!(works(&items, CiteStyle::Apa)[1].known_by, ["Warnock", "Existentialism"]);
    }

    #[test]
    fn what_a_person_wrote_as_the_source_is_read() {
        let read = |s: &str, author| match stated(s, author) {
            Some(Stated::Work(who, work, place)) => format!("{who:?} {work} {place:?}"),
            Some(Stated::Link(_, url)) => url,
            None => String::new(),
        };
        assert_eq!(read("Seneca, Moral Letters, 13", None), "Some(\"Seneca\") Moral Letters Some(\"13\")");
        assert_eq!(read("Marcus Aurelius (Meditations, Book 4)", None), "Some(\"Marcus Aurelius\") Meditations Some(\"Book 4\")");
        assert_eq!(read("Meditations", Some("Marcus Aurelius")), "None Meditations None");
        assert_eq!(read("Kant", Some("Kant")), "");
        assert_eq!(read("https://example.org/a?b=c", None), "https://example.org/a?b=c");
    }
}
