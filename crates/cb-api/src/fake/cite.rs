//! Footnotes and bibliographies of FakeCore: the shapes of the real ones (cb-docs), in one plain style.

use cb_types::{
    Bibliography, CiteTargetView, DocId, EntryId, InsertFormat, InsertPayload, InsertTarget, Resource, WorkCited,
};

use super::entries::{quote_of, source_of};
use super::state::{FakeEntry, Fx, State, not_found, refused};
use crate::CoreError;

/// A work and the place in it.
#[derive(Clone)]
struct Source {
    author: Option<String>,
    /// Each author on their own, as a note names them.
    authors: Vec<String>,
    title: String,
    year: Option<i32>,
    place: Option<String>,
}

impl Source {
    fn of_entry(e: &FakeEntry) -> Option<Source> {
        let given = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
        let year = cb_text::quotation::year_beside(&source_of(e), e.detail.user_source.as_deref());
        let found = e.detail.attribution.as_ref().and_then(|a| a.found_author.clone());
        let author = found.or_else(|| given(&e.detail.summary.author));
        Some(Source {
            authors: author.iter().cloned().collect(),
            author,
            title: given(&e.work)?,
            year: year.and_then(|y| y.parse().ok()),
            place: given(&e.locator),
        })
    }

    fn of_reading(r: &Resource) -> Source {
        let author = (!r.authors.is_empty()).then(|| r.authors.join(", "));
        Source { author, authors: r.authors.clone(), title: r.title.clone(), year: r.year, place: None }
    }

    fn same_work(&self, other: &Source) -> bool {
        self.title == other.title && self.author == other.author
    }

    /// The note as the real core writes it in its default style (Chicago): a short note names the authors by their family
    /// names and the work by its title up to the subtitle; a page given as "p. 214" is "214"; and a classical reference
    /// ("514a") follows the title without a comma.
    fn note(&self, short: bool) -> String {
        let names: Vec<String> = self.authors.iter().map(|a| if short { family(a) } else { natural(a) }).collect();
        let who = match names.as_slice() {
            [] => String::new(),
            [first, _, _, _, ..] => format!("{first} et al."),
            [one] => one.clone(),
            [a, b] => format!("{a} and {b}"),
            [init @ .., last] => format!("{}, and {last}", init.join(", ")),
        };
        let mut out = if who.is_empty() { who } else { escaped(&who) + ", " };
        out.push_str(&format!("*{}*", escaped(if short { brief(&self.title) } else { self.title.trim() })));
        if let Some(y) = self.year.filter(|_| !short) {
            out.push_str(&format!(" ({y})"));
        }
        if let Some(p) = self.place.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            let classical = classical(p) && (short || self.year.is_none());
            out.push_str(if classical { " " } else { ", " });
            out.push_str(&escaped(&place(p)));
        }
        let ended = out.trim_end_matches(['"', '\'', '\u{201D}', '\u{2019}', ')', ']', '*']).ends_with(['.', '?', '!', '\u{2026}']);
        if ended { out } else { out + "." }
    }

    fn work(&self) -> WorkCited {
        let who = self.author.as_ref().map(|a| format!("{a}. ")).unwrap_or_default();
        let year = self.year.map(|y| format!(" {y}.")).unwrap_or_default();
        let last = self.author.as_deref().and_then(|a| a.split_whitespace().last()).map(str::to_owned);
        WorkCited {
            text: format!("{who}*{}*.{year}", self.title),
            known_by: last.into_iter().chain([self.title.clone()]).collect(),
        }
    }
}

/// Markdown's own characters in a name, a title or a place, escaped as the real core escapes them ("scan\\_12").
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '@') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// "Mary Warnock"; "Warnock, Mary" is turned round.
fn natural(name: &str) -> String {
    match name.split_once(',') {
        Some((family, given)) if !family.trim().is_empty() && !given.trim().is_empty() => {
            format!("{} {}", given.trim(), family.trim())
        }
        _ => name.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

/// "Warnock", from "Mary Warnock" or "Warnock, Mary".
fn family(name: &str) -> String {
    match name.split_once(',') {
        Some((family, _)) if !family.trim().is_empty() => family.trim().to_owned(),
        _ => name.split_whitespace().last().unwrap_or_default().to_owned(),
    }
}

/// What a short note calls the work: its title without the subtitle and the article at the front.
fn brief(title: &str) -> &str {
    let t = title.trim();
    let t = match t.split_once(':') {
        Some((head, _)) if !head.trim().is_empty() => head.trim(),
        _ => t,
    };
    ["The ", "A ", "An "].iter().find_map(|a| t.strip_prefix(a)).filter(|r| r.contains(' ')).unwrap_or(t)
}

/// A classical reference, as Stephanus's and Bekker's numbers are ("514a", "1028a10\u{2013}15").
fn classical(given: &str) -> bool {
    let digits = given.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &given[digits..];
    digits > 0
        && rest.starts_with(['a', 'b', 'c', 'd', 'e'])
        && rest.chars().all(|c| c.is_ascii_digit() || matches!(c, 'a'..='e' | '\u{2013}' | '-'))
}

/// The place in a note: a page without "p." before it and a range with an en dash; anything else as it was given.
fn place(given: &str) -> String {
    let labels = ["pages", "page", "pp.", "pp", "p.", "pg.", "p"];
    let page = labels.iter().find_map(|label| {
        let head = given.get(..label.len())?;
        let rest = given[label.len()..].trim_start();
        (head.eq_ignore_ascii_case(label) && rest.starts_with(|c: char| c.is_ascii_digit())).then_some(rest)
    });
    let Some(pages) = page.or_else(|| given.starts_with(|c: char| c.is_ascii_digit()).then_some(given)) else {
        return given.to_owned();
    };
    let chars: Vec<char> = pages.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '-' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let run = chars[i..].iter().take_while(|&&d| d == '-').count();
        let between = out.chars().last().is_some_and(char::is_alphanumeric) && chars.get(i + run).is_some_and(|d| d.is_alphanumeric());
        if between && run <= 2 {
            out.push('\u{2013}');
        } else {
            out.extend(std::iter::repeat_n('-', run));
        }
        i += run;
    }
    out
}

impl State {
    fn source(&self, key: &str) -> Option<Source> {
        if let Some(r) = self.readings.get(key) {
            return Some(Source::of_reading(r));
        }
        match self.resolve_cite_key(key)? {
            CiteTargetView::Entry(e) => Source::of_entry(self.entries.get(&e.id)?),
            CiteTargetView::Resource { resource, .. } => Some(Source::of_reading(&resource)),
        }
    }

    fn footnote(&self, key: &str, s: &Source, before: &[String]) -> (String, String) {
        let keys = before.iter().flat_map(|l| cb_text::cite::label_keys(l));
        let short = keys.filter_map(|k| self.source(k)).any(|b| b.same_work(s));
        (format!("[^{key}]"), format!("[^{key}]: {}", s.note(short)))
    }

    fn cited_entry(&self, id: EntryId, format: InsertFormat) -> Result<Option<(String, Source, String)>, CoreError> {
        let e = self.entries.get(&id).ok_or_else(|| not_found("entry"))?;
        let words = match format {
            InsertFormat::BlockQuote => {
                quote_of(e).lines().map(|l| if l.is_empty() { ">".to_owned() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
            }
            InsertFormat::InlineQuote => format!("\u{201c}{}\u{201d}", quote_of(e)),
            InsertFormat::Footnote => String::new(),
            _ => return Ok(None),
        };
        match Source::of_entry(e) {
            Some(s) => Ok(Some((e.detail.summary.cite_key.clone(), s, words))),
            None if format == InsertFormat::Footnote => Err(refused(
                "This note doesn't say where it comes from",
                "Write the author and the work after the quotation.",
            )),
            None => Ok(None),
        }
    }

    pub(super) fn insert_cited(
        &mut self,
        target: InsertTarget,
        format: InsertFormat,
        before: &[String],
        fx: &mut Fx,
    ) -> Result<InsertPayload, CoreError> {
        let cited = match target {
            InsertTarget::Entry(id) => self.cited_entry(id, format)?,
            InsertTarget::Resource { entry, resource } if format == InsertFormat::Footnote => {
                let key = self.resource_key(entry, resource, fx)?;
                self.source(&key).map(|s| (key, s, String::new()))
            }
            InsertTarget::Resource { .. } => None,
        };
        let Some((key, source, words)) = cited else {
            let style = self.settings.editor.cite_style;
            return self.format_insert(target, format, style, fx);
        };
        let (mark, note) = self.footnote(&key, &source, before);
        Ok(InsertPayload {
            target,
            format,
            text: format!("{words}{mark}"),
            cite_key: Some(key),
            footnote_definition: Some(note),
            warning: None,
        })
    }

    pub(super) fn cite_reading(&mut self, r: Resource, before: &[String]) -> String {
        let base = cb_text::cite::base_key(r.authors.first().map(String::as_str), None, None, r.year, &r.title);
        let keys = (1..).map(|n: u32| if n == 1 { format!("{base}_r") } else { format!("{base}_r{n}") });
        let free = |k: &String| self.readings.get(k).is_none_or(|kept| kept.title == r.title && kept.url == r.url);
        let key = keys.into_iter().find(free).unwrap_or_default();
        let source = Source::of_reading(&r);
        self.readings.insert(key.clone(), r);
        let (mark, note) = self.footnote(&key, &source, before);
        format!("{mark}\n\n{note}")
    }

    /// A book read beside the essay, cited at a place in it: kept as a reading is, under a key of its own. The book is
    /// known by its address alone, so it keeps the key it was first cited under when it is named afterwards.
    pub(super) fn cite_book(&mut self, book: &cb_types::BookFile, place: &str, before: &[String]) -> String {
        let r = book.as_source();
        let cited = self.readings.iter().find(|(_, kept)| kept.url == r.url).map(|(k, _)| k.clone());
        let key = cited.unwrap_or_else(|| {
            let base = cb_text::cite::base_key(r.authors.first().map(String::as_str), None, None, None, &r.title);
            let keys = (1..).map(|n: u32| cb_text::cite::book_key(&base, n));
            keys.into_iter().find(|k| !self.readings.contains_key(k)).unwrap_or_default()
        });
        let source = Source { place: Some(place.to_owned()).filter(|p| !p.trim().is_empty()), ..Source::of_reading(&r) };
        self.readings.insert(key.clone(), r);
        let (mark, note) = self.footnote(&key, &source, before);
        format!("{mark}\n\n{note}")
    }

    /// A book was named: if it was cited, its key stands for it under its new name.
    pub(super) fn book_named(&mut self, id: cb_types::BookId) -> Result<(), CoreError> {
        let r = self.books.one(id)?.as_source();
        for kept in self.readings.values_mut().filter(|kept| kept.url == r.url) {
            *kept = r.clone();
        }
        Ok(())
    }

    pub(super) fn bibliography(&mut self, doc: DocId, text: &str) -> Bibliography {
        let labels = cb_text::md::note_labels(text);
        let mut keys: Vec<String> = labels.iter().flat_map(|l| cb_text::cite::label_keys(l)).map(str::to_owned).collect();
        keys.extend(cb_text::md::cite_keys(text).into_iter().map(|(k, _)| k));
        let mut works: Vec<WorkCited> = Vec::new();
        for s in keys.iter().filter_map(|k| self.source(k)) {
            let w = s.work();
            if !works.contains(&w) {
                works.push(w);
            }
        }
        works.sort_by(|a, b| a.text.cmp(&b.text));
        let written = self.written.entry(doc).or_default();
        for w in &works {
            if !written.contains(&w.text) {
                written.push(w.text.clone());
            }
        }
        Bibliography { works, written: written.clone() }
    }
}
