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
    title: String,
    year: Option<i32>,
    place: Option<String>,
}

impl Source {
    fn of_entry(e: &FakeEntry) -> Option<Source> {
        let given = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
        let year = cb_text::quotation::year_beside(&source_of(e), e.detail.user_source.as_deref());
        let found = e.detail.attribution.as_ref().and_then(|a| a.found_author.clone());
        Some(Source {
            author: found.or_else(|| given(&e.detail.summary.author)),
            title: given(&e.work)?,
            year: year.and_then(|y| y.parse().ok()),
            place: given(&e.locator),
        })
    }

    fn of_reading(r: &Resource) -> Source {
        let author = (!r.authors.is_empty()).then(|| r.authors.join(", "));
        Source { author, title: r.title.clone(), year: r.year, place: None }
    }

    fn same_work(&self, other: &Source) -> bool {
        self.title == other.title && self.author == other.author
    }

    fn note(&self, short: bool) -> String {
        let mut out = self.author.as_ref().map(|a| format!("{a}, ")).unwrap_or_default();
        out.push_str(&format!("*{}*", self.title));
        if let Some(y) = self.year.filter(|_| !short) {
            out.push_str(&format!(" ({y})"));
        }
        if let Some(p) = &self.place {
            out.push_str(&format!(", {p}"));
        }
        out + "."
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

    /// A book read beside the essay, cited at a place in it: kept as a reading is, under a key of its own.
    pub(super) fn cite_book(&mut self, book: &cb_types::BookFile, place: &str, before: &[String]) -> String {
        let r = book.as_source();
        let base = cb_text::cite::base_key(r.authors.first().map(String::as_str), None, None, None, &r.title);
        let keys = (1..).map(|n: u32| cb_text::cite::book_key(&base, n));
        let free = |k: &String| self.readings.get(k).is_none_or(|kept| kept.title == r.title && kept.url == r.url);
        let key = keys.into_iter().find(free).unwrap_or_default();
        let source = Source { place: Some(place.to_owned()).filter(|p| !p.trim().is_empty()), ..Source::of_reading(&r) };
        self.readings.insert(key.clone(), r);
        let (mark, note) = self.footnote(&key, &source, before);
        format!("{mark}\n\n{note}")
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
