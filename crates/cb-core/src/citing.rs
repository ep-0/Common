//! Footnotes that say where a quotation or a reading comes from, and the bibliography of an essay. A footnote has the
//! cite key of its work as its label, so the essay itself says what it cites and nothing else has to be kept in step.

use cb_api::CoreError;
use cb_docs::cite::{self, Source};
use cb_types::{Bibliography, BookId, CiteTargetView, DocId, InsertFormat, InsertPayload, InsertTarget, Resource, WorkCited};

use crate::api::{Ce as _, Core, not_found};

const FAILED: &str = "Could not make the citation";

/// What `insert_cited` puts in the essay; `None` when there is nothing to cite, so that it goes in as it is.
pub(crate) async fn payload(
    c: &Core,
    target: InsertTarget,
    format: InsertFormat,
    before: &[String],
) -> Result<Option<InsertPayload>, CoreError> {
    let (source, quote) = match target {
        InsertTarget::Entry(id) => {
            if !matches!(format, InsertFormat::BlockQuote | InsertFormat::InlineQuote | InsertFormat::Footnote) {
                return Ok(None);
            }
            let d = c.store.entries().detail(id).await.ce(FAILED)?.ok_or_else(|| not_found("Entry"))?;
            match Source::of_entry(&d) {
                Some(source) => (source, cite::quote_text(&d)),
                None if format == InsertFormat::Footnote => {
                    return Err(CoreError::new(
                        "This note doesn't say where it comes from",
                        "Write the author and the work after the quotation, like \u{201c}\u{2026}\u{201d} \u{2014} Seneca, Moral Letters.",
                        false,
                    ));
                }
                None => return Ok(None),
            }
        }
        InsertTarget::Resource { entry, resource } => {
            if format != InsertFormat::Footnote {
                return Ok(None);
            }
            let r = c.store.resources().get(resource).await.ce(FAILED)?.ok_or_else(|| not_found("Source"))?;
            let key = c.store.resources().cite_key(entry, resource).await.ce(FAILED)?;
            (Source::of_reading(&key, &r), String::new())
        }
    };
    let (mark, note) = footnote(c, &source, before).await;
    let words = match format {
        InsertFormat::BlockQuote => cite::quote_block(&quote, None),
        InsertFormat::InlineQuote => format!("\u{201c}{quote}\u{201d}"),
        _ => String::new(),
    };
    Ok(Some(InsertPayload {
        target,
        format,
        text: format!("{words}{mark}"),
        cite_key: Some(source.work.key),
        footnote_definition: Some(note),
        warning: None,
    }))
}

/// The mark and the note that cite `s`: short when a footnote before it is on the same work.
async fn footnote(c: &Core, s: &Source, before: &[String]) -> (String, String) {
    let mut short = false;
    for key in before.iter().flat_map(|l| cb_text::cite::label_keys(l)) {
        short = short || source(c, key).await.is_some_and(|b| cite::same_work(&b.work, &s.work));
    }
    let key = &s.work.key;
    (format!("[^{key}]"), format!("[^{key}]: {}", cite::note(s, c.settings().editor.cite_style, short)))
}

/// What a cite key stands for now.
async fn source(c: &Core, key: &str) -> Option<Source> {
    if let Some(json) = c.store.meta().get(reading_key(key)).await.ok().flatten() {
        return Some(Source::of_reading(key, &serde_json::from_str(&json).ok()?));
    }
    match c.store.entries().resolve_cite_key(key.to_owned()).await.ok()?? {
        CiteTargetView::Entry(e) => Source::of_entry(&c.store.entries().detail(e.id).await.ok()??),
        CiteTargetView::Resource { resource, .. } => Some(Source::of_reading(key, &resource)),
    }
}

/// A reading found for a passage is in no note, so what its key stands for is kept here. Its keys have a `_`, which no
/// key of a note has.
fn reading_key(key: &str) -> String {
    format!("reading.{key}")
}

/// The footnote that cites `r`, in Markdown.
pub(crate) async fn reading(c: &Core, r: Resource, before: &[String]) -> Result<String, CoreError> {
    let base = cb_text::cite::base_key(r.authors.first().map(String::as_str), None, None, r.year, &r.title);
    let same = |kept: &Resource| kept.title == r.title && kept.url == r.url && kept.doi == r.doi;
    let mut n = 1;
    let key = loop {
        let key = if n == 1 { format!("{base}_r") } else { format!("{base}_r{n}") };
        match c.store.meta().get(reading_key(&key)).await.ce(FAILED)? {
            None => {
                let json = serde_json::to_string(&r).ce(FAILED)?;
                c.store.meta().set(reading_key(&key), json).await.ce(FAILED)?;
                break key;
            }
            Some(json) if serde_json::from_str(&json).is_ok_and(|kept| same(&kept)) => break key,
            Some(_) => n += 1,
        }
    };
    let (mark, note) = footnote(c, &Source::of_reading(&key, &r), before).await;
    Ok(format!("{mark}\n\n{note}"))
}

/// The key a book was first cited under. A book is known by its address alone, so it keeps this key when it is named
/// after it was cited, and the bibliography lists it once.
fn book_cited_key(id: BookId) -> String {
    format!("cited_book.{id}")
}

/// The footnote that cites a book read beside the essay, at a place in it. The book is kept as a reading is, under a
/// key that ends in `_b`, so the bibliography, the citation style and the export treat it as any other work.
pub(crate) async fn book(c: &Core, id: BookId, place: &str, before: &[String]) -> Result<String, CoreError> {
    let b = c.store.books().one(id).await.ce(FAILED)?;
    let r = b.as_source();
    let key = match c.store.meta().get(book_cited_key(id)).await.ce(FAILED)? {
        Some(key) => key,
        None => {
            let base = cb_text::cite::base_key(r.authors.first().map(String::as_str), None, None, None, &r.title);
            let mut n = 1;
            let key = loop {
                let key = cb_text::cite::book_key(&base, n);
                match c.store.meta().get(reading_key(&key)).await.ce(FAILED)? {
                    Some(json) if serde_json::from_str::<Resource>(&json).is_ok_and(|kept| kept.url == r.url) => break key,
                    Some(_) => n += 1,
                    None => break key,
                }
            };
            // What the key stands for first, then that the book has it: a key is never taken without the work it names.
            keep_book(c, &key, &r).await?;
            c.store.meta().set(book_cited_key(id), key.clone()).await.ce(FAILED)?;
            key
        }
    };
    keep_book(c, &key, &r).await?;
    let mut source = Source::of_reading(&key, &r);
    source.locator = Some(place.trim().to_owned()).filter(|p| !p.is_empty());
    let (mark, note) = footnote(c, &source, before).await;
    Ok(format!("{mark}\n\n{note}"))
}

/// What a book's key stands for: the book under the name it has now.
async fn keep_book(c: &Core, key: &str, r: &Resource) -> Result<(), CoreError> {
    let json = serde_json::to_string(r).ce(FAILED)?;
    c.store.meta().set(reading_key(key), json).await.ce(FAILED)
}

/// A book was named: if it was cited, its key stands for it under its new name.
pub(crate) async fn book_named(c: &Core, id: BookId) -> Result<(), CoreError> {
    let Some(key) = c.store.meta().get(book_cited_key(id)).await.ce(FAILED)? else { return Ok(()) };
    let b = c.store.books().one(id).await.ce(FAILED)?;
    keep_book(c, &key, &b.as_source()).await
}

/// The book a footnote's key stands for, if it is one.
pub(crate) async fn cited_book(c: &Core, key: &str) -> Result<Option<BookId>, CoreError> {
    let kept = c.store.meta().get(reading_key(key)).await.ce(FAILED)?;
    Ok(kept.and_then(|json| serde_json::from_str::<Resource>(&json).ok()).as_ref().and_then(cb_types::book_of))
}

fn written_key(doc: DocId) -> String {
    format!("bibliography.{}", doc.0)
}

/// The works `text` cites, in its footnotes and as `[@key]`. What is given back is remembered, so that an entry for a
/// work that is no longer cited can be told from one that a person wrote.
pub(crate) async fn bibliography(c: &Core, doc: DocId, text: &str) -> Result<Bibliography, CoreError> {
    let labels = cb_text::md::note_labels(text);
    let mut keys: Vec<String> = labels.iter().flat_map(|l| cb_text::cite::label_keys(l)).map(str::to_owned).collect();
    keys.extend(cb_text::md::cite_keys(text).into_iter().map(|(k, _)| k));
    let mut items = Vec::new();
    for key in keys {
        items.extend(source(c, &key).await.map(|s| s.work));
    }
    let works = cite::works(&items, c.settings().editor.cite_style);
    let works: Vec<WorkCited> = works.into_iter().map(|w| WorkCited { text: w.text, known_by: w.known_by }).collect();

    const FAILED: &str = "Could not make the bibliography";
    let kept = c.store.meta().get(written_key(doc)).await.ce(FAILED)?;
    let mut written: Vec<String> = kept.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default();
    let before = written.len();
    for w in &works {
        if !written.contains(&w.text) {
            written.push(w.text.clone());
        }
    }
    if written.len() > before {
        let json = serde_json::to_string(&written).ce(FAILED)?;
        c.store.meta().set(written_key(doc), json).await.ce(FAILED)?;
    }
    Ok(Bibliography { works, written })
}
