//! What the core keeps about an essay beside its file: its title as it was typed, and the words its spell check leaves
//! alone. And how an essay begins and ends: its file is made when there is something to write, named after its first
//! line until a person names it, and put in the trash when it is closed without a word in it.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use cb_api::CoreError;
use cb_types::title::{is_untitled, title_for_file};
use cb_types::{CoreEvent, DocId, DocMeta, SaveReason, SavedDoc, UNTITLED};

use crate::api::{Ce as _, Core, open_doc, save_to};
use crate::{shelf, trash, versions};

/// The title of the essay at `path`, when `stored` is the one kept for it (`documents.title`). Essays from before
/// titles were kept have their file name there.
pub(crate) fn title_at(path: &Path, stored: Option<&str>) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    title_for_file(&stem, stored)
}

/// Records that a file or folder is called `to` now, where nothing was before. `named` is what the person just called the
/// essay; otherwise it keeps its title where the new file name allows it.
pub(crate) async fn moved(c: &Core, from: PathBuf, to: PathBuf, named: Option<String>, trashed: bool) {
    if to.is_dir() {
        shelf::folder_moved(c, &from, &to).await;
        c.emit(CoreEvent::FolderMoved { from: from.clone(), to: to.clone(), trashed });
    }
    for other in c.store.docs().in_the_way(from.clone(), to.clone()).await.unwrap_or_default() {
        step_aside(c, other).await;
    }
    record(c, from, to, named, trashed).await;
}

/// The list may still have an essay at `path`, where a new one gets its file now, for that of the old one was deleted
/// outside the app.
pub(crate) async fn make_room(c: &Core, path: &Path) {
    if let Ok(Some(other)) = c.store.docs().by_path(path.to_path_buf()).await {
        step_aside(c, other).await;
    }
}

/// An essay whose file is gone makes room for another one. It stays on the list with its versions, which would otherwise
/// become those of the other. One that nobody ever wrote in, or has open to do so, is let go.
async fn step_aside(c: &Core, other: DocMeta) {
    let blank = other.word_count == 0 && !versions::is_open(c, other.id);
    if blank && holds_nothing(c, other.id, "").await && nothing_set_aside(c, other.id).await {
        return;
    }
    let stem = other.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ending = other.path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 2..10_000 {
        let free = other.path.with_file_name(format!("{stem} {n}{ending}"));
        let there = std::fs::symlink_metadata(&free).is_ok();
        if !there && matches!(c.store.docs().by_path(free.clone()).await, Ok(None)) {
            let trashed = c.library_of(&free).in_trash(&free);
            return record(c, other.path, free, None, trashed).await;
        }
    }
}

/// Writes to the list where a file or folder is now, and tells the UI, the journal and the recovery registry. An essay
/// the list still has there is replaced.
pub(crate) async fn record(c: &Core, from: PathBuf, to: PathBuf, named: Option<String>, trashed: bool) {
    let moves = match c.store.docs().move_path(from, to).await {
        Ok(moves) => moves,
        Err(e) => return tracing::warn!(%e, "could not record a path move"),
    };
    for (doc, from, to) in moves {
        let stored = c.doc_meta(doc).await.ok().map(|m| m.title);
        let title = title_at(&to, named.as_deref().or(stored.as_deref()));
        if stored.as_deref() != Some(title.as_str()) {
            // Not from the file, which may be only in the cloud.
            if let Err(e) = c.store.docs().retitle(doc, title.clone()).await {
                tracing::warn!(%e, "could not record a new title");
            }
        }
        c.recovery.moved(doc, to.clone());
        let _ = c.journal.moved(doc, &to);
        c.emit(CoreEvent::DocMoved { doc, from, to, title, trashed });
    }
}

/// The essay with the place of its file. One that was moved outside the app is looked for first, so that it is neither
/// written a second time at its old place nor over what changed at the new one. The caller holds `doc_files`.
pub(crate) async fn found(c: &Core, doc: DocId) -> Result<DocMeta, CoreError> {
    let meta = c.doc_meta(doc).await?;
    let gone = std::fs::symlink_metadata(&meta.path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    if gone && shelf::follow(c, doc).await { c.doc_meta(doc).await } else { Ok(meta) }
}

/// Writes `text` to the file `doc` has now.
pub(crate) async fn save(c: &Core, doc: DocId, text: String, reason: SaveReason) -> Result<SavedDoc, CoreError> {
    let meta = found(c, doc).await?;
    let title = title_at(&meta.path, Some(&meta.title));
    save_to(c, doc, &meta.path, title, text, reason).await
}

/// The essay `save_new` made for `draft`, if it did.
fn made_for(c: &Core, draft: DocId) -> Option<DocId> {
    c.new_essays.lock().unwrap_or_else(PoisonError::into_inner).get(&draft).copied()
}

/// Writes `text` to the file made for `draft`, which is made now if there is none.
pub(crate) async fn save_new(c: &Core, draft: DocId, text: String, reason: SaveReason) -> Result<SavedDoc, CoreError> {
    if let Some(doc) = made_for(c, draft) {
        return save(c, doc, text, reason).await;
    }
    let path = create(c, &shelf::place_of(c, draft), UNTITLED)?;
    make_room(c, &path).await;
    let meta = open_doc(c, path, Some(UNTITLED.to_owned())).await?.meta;
    c.new_essays.lock().unwrap_or_else(PoisonError::into_inner).insert(draft, meta.id);
    shelf::placed(c, draft);
    keep_own_title(c, meta.id, &meta.title).await;
    save(c, meta.id, text, reason).await
}

/// A new file in `dir`, or at the top level when that folder takes none: an essay is never refused for its place.
pub(crate) fn create(c: &Core, dir: &Path, name: &str) -> Result<PathBuf, CoreError> {
    let root = c.library.root();
    c.library
        .create(dir, name)
        .or_else(|e| if dir == root { Err(e) } else { c.library.create(root, name) })
        .ce("Could not create the document")
}

fn own_title_key(doc: DocId) -> String {
    format!("title.auto.{}", doc.0)
}

/// Remembers `title` as the one the app gave `doc`; an empty one says that a person named it.
pub(crate) async fn keep_own_title(c: &Core, doc: DocId, title: &str) {
    if let Err(e) = c.store.meta().set(own_title_key(doc), title.to_owned()).await {
        tracing::warn!(%e, "could not remember where a title came from");
    }
}

/// The essay now at `path` has the name a person gave it, and keeps it.
pub(crate) async fn named_by_a_person(c: &Core, path: &Path) {
    if let Ok(Some(meta)) = c.store.docs().by_path(path.to_path_buf()).await {
        keep_own_title(c, meta.id, "").await;
    }
}

/// A file that another program made has the name somebody gave it, also when that is "Untitled": the app never puts it in
/// the trash by itself.
pub(crate) async fn not_ours(c: &Core, doc: DocId) {
    keep_own_title(c, doc, "").await;
}

/// The essay now at `path` still has the title the app gave it.
pub(crate) async fn named_by_the_app(c: &Core, path: &Path) {
    if let Ok(Some(meta)) = c.store.docs().by_path(path.to_path_buf()).await {
        keep_own_title(c, meta.id, &meta.title).await;
    }
}

pub(crate) async fn is_unnamed_at(c: &Core, path: &Path) -> bool {
    match c.store.docs().by_path(path.to_path_buf()).await {
        Ok(Some(meta)) => is_unnamed(c, &meta).await,
        _ => false,
    }
}

/// Whether the title of the essay is still the app's own. Someone who renamed the file outside the app has named it.
async fn is_unnamed(c: &Core, meta: &DocMeta) -> bool {
    if !meta.path.starts_with(c.library.root()) || c.library.in_trash(&meta.path) {
        return false;
    }
    let title = title_at(&meta.path, Some(&meta.title));
    match c.store.meta().get(own_title_key(meta.id)).await {
        Ok(Some(own)) => own == title,
        Ok(None) => is_untitled(&title),
        Err(_) => false,
    }
}

/// Names the essay after its first line, unless a person named it.
pub(crate) async fn name_after_text(c: &Core, doc: DocId, title: &str) -> Result<(), CoreError> {
    let meta = found(c, doc).await?;
    let title = title.trim();
    if title.is_empty() || title == title_at(&meta.path, Some(&meta.title)) || !is_unnamed(c, &meta).await {
        return Ok(());
    }
    // Another program has it open, or had: it finds it where it was.
    if versions::changed_elsewhere(c, doc, &meta.path) {
        return Ok(());
    }
    let to = c.library.retitle(&meta.path, title).ce("Could not name the essay")?;
    moved(c, meta.path, to, Some(title.to_owned()), false).await;
    let title = c.doc_meta(doc).await?.title;
    keep_own_title(c, doc, &title).await;
    Ok(())
}

/// The folder for essays takes no file, so this new essay has none: its text waits for the next start.
fn wait_for_a_file(c: &Core, draft: DocId, title: Option<&str>, text: &str) {
    let name = title.unwrap_or(UNTITLED).replace(['/', '\\'], " ");
    if let Err(e) = c.journal.write(draft, &shelf::place_of(c, draft).join(name), text) {
        tracing::error!(%e, "the text of a new essay could not be put in the recovery journal");
    }
}

/// Gives the texts that wait for a file theirs, and says how many did.
pub(crate) async fn give_files(c: &Core) -> usize {
    let mut given = 0;
    for left in c.journal.pending().unwrap_or_default() {
        // Text of an essay on the list is offered when that is opened.
        if left.journal_text.trim().is_empty() || !matches!(c.store.docs().by_id(left.doc).await, Ok(None)) {
            continue;
        }
        let name = left.path.file_name().and_then(|n| n.to_str()).unwrap_or(UNTITLED);
        let name = name.strip_suffix(".md").unwrap_or(name);
        let dir = left.path.parent().filter(|dir| shelf::takes_essays(c, dir)).unwrap_or(c.library.root());
        match put_in_list(c, dir, name, &left.journal_text).await {
            Ok(()) => {
                given += 1;
                let _ = c.journal.clear(left.doc);
            }
            // It goes on waiting.
            Err(e) => tracing::warn!(%e, "unsaved text of an essay without a file could not be saved"),
        }
    }
    given
}

/// Makes an essay called `name` with `text` in `dir`.
async fn put_in_list(c: &Core, dir: &Path, name: &str, text: &str) -> Result<(), CoreError> {
    let path = create(c, dir, name)?;
    make_room(c, &path).await;
    let meta = open_doc(c, path, Some(name.to_owned())).await?.meta;
    if is_untitled(name) {
        keep_own_title(c, meta.id, &meta.title).await;
    }
    save(c, meta.id, text.to_owned(), SaveReason::BeforeClose).await?;
    versions::closed(c, meta.id).await;
    Ok(())
}

/// Writes what is unsaved, names the essay, and puts one without a word and without a name in the trash folder.
pub(crate) async fn close(
    c: &Core,
    doc: DocId,
    unsaved: Option<String>,
    title: Option<String>,
) -> Result<(), CoreError> {
    let known = match made_for(c, doc) {
        Some(made) => Some(made),
        None => c.doc_meta(doc).await.ok().map(|m| m.id),
    };
    let doc = match (known, unsaved) {
        (Some(doc), Some(text)) => match save(c, doc, text.clone(), SaveReason::BeforeClose).await {
            Ok(saved) => saved.meta.id,
            Err(e) => {
                versions::closed_unsaved(c, doc, text, &e).await;
                return Err(e);
            }
        },
        (Some(doc), None) => doc,
        (None, Some(text)) if !text.trim().is_empty() => {
            match save_new(c, doc, text.clone(), SaveReason::BeforeClose).await {
                Ok(saved) => saved.meta.id,
                Err(e) => {
                    match made_for(c, doc) {
                        Some(made) => versions::closed_unsaved(c, made, text, &e).await,
                        None => wait_for_a_file(c, doc, title.as_deref(), &text),
                    }
                    return Err(e);
                }
            }
        }
        (None, _) => {
            shelf::placed(c, doc);
            return Ok(());
        }
    };
    if let Some(title) = title
        && let Err(e) = name_after_text(c, doc, &title).await
    {
        // Its words are in the file, whatever that is called.
        tracing::warn!(%e, "an essay kept the name it had");
    }
    let meta = c.doc_meta(doc).await?;
    versions::closed(c, doc).await;
    if is_unnamed(c, &meta).await && was_never_written_in(c, &meta).await && nothing_set_aside(c, doc).await {
        trash::throw_away(c, meta.path).await?;
    }
    Ok(())
}

/// Whether the file is there and blank, and nothing else is kept of the essay. The file decides, not the window. The notes
/// on a chapter are blank as long as they are only what they were begun with.
async fn was_never_written_in(c: &Core, meta: &DocMeta) -> bool {
    let begun = crate::lessons::begun_with(c, meta.id).await.unwrap_or_default();
    let blank = c.library.read(&meta.path).is_ok_and(|r| !r.lossy && says_nothing(&r.text, &begun));
    blank && holds_nothing(c, meta.id, &begun).await
}

/// Whether there is no word in `text`, or only those that notes were `begun` with.
fn says_nothing(text: &str, begun: &str) -> bool {
    let (text, begun) = (text.replace('\r', ""), begun.replace('\r', ""));
    text.trim().is_empty() || text.trim() == begun.trim()
}

/// Whether no version of it has a word of the person's in it, no text from before a crash waits for it, nothing was put
/// aside with it or stands beside it, and no note was left for next time.
async fn holds_nothing(c: &Core, doc: DocId, begun: &str) -> bool {
    let docs = c.store.docs();
    let Ok(versions) = docs.snapshots(doc).await else { return false };
    for version in versions.iter().filter(|v| v.words > 0) {
        let text = docs.snapshot_text(doc, version.id).await.ok().flatten();
        if !text.is_some_and(|text| says_nothing(&text, begun)) {
            return false;
        }
    }
    c.journal.read(doc).is_ok_and(|left| left.is_none_or(|text| says_nothing(&text, begun)))
        && docs.cuttings(doc).await.is_ok_and(|aside| aside.is_empty())
        && docs.beside(doc).await.is_ok_and(|beside| beside.is_empty())
        && docs.where_stopped(doc).await.is_ok_and(|note| note.is_none())
}

/// Whether the person gathered no notes for it yet. The ones of the chapter it was begun from came by themselves.
async fn nothing_set_aside(c: &Core, doc: DocId) -> bool {
    let Ok(folio) = c.store.collections().folio(doc).await else { return false };
    if folio.notes.is_empty() {
        return true;
    }
    let by_itself = crate::lessons::set_aside_for(c, doc).await;
    folio.notes.iter().all(|n| by_itself.contains(&n.entry.id))
}

fn ignored_key(doc: DocId) -> String {
    format!("spell.ignored.{}", doc.0)
}

/// The words the spell check leaves alone in `doc`.
pub(crate) async fn ignored_words(c: &Core, doc: DocId) -> Result<Vec<String>, CoreError> {
    let kept = c.store.meta().get(ignored_key(doc)).await.ce("Couldn't read the ignored words")?;
    Ok(kept.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
}

pub(crate) async fn ignore_word(c: &Core, doc: DocId, word: String) -> Result<(), CoreError> {
    // Two words ignored at the same moment are both kept.
    let _one = c.doc_files.lock().await;
    let mut words = ignored_words(c, doc).await?;
    if words.contains(&word) {
        return Ok(());
    }
    words.push(word);
    let json = serde_json::to_string(&words).ce("Couldn't keep the ignored word")?;
    c.store.meta().set(ignored_key(doc), json).await.ce("Couldn't keep the ignored word")
}
